//! A quiet GitHub release check on a worker thread.
//!
//! Polling and dropping this object never wait for network I/O. Only the
//! purpose-specific `CLAWDPET_GITHUB_TOKEN` environment variable is consulted;
//! no Git credentials, browser sessions or other GitHub tokens are read.

use std::cmp::Ordering;
use std::ffi::c_void;
use std::ptr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH, WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES,
    WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
    WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_OPTION_CONNECT_RETRIES,
    WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE,
    WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_OPTION_SECURE_PROTOCOLS,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_FLAG_NUMBER64,
    WINHTTP_QUERY_STATUS_CODE,
};

use crate::update::{self, Release, MAX_RELEASE_BYTES};

const STARTUP_DELAY: Duration = Duration::from_secs(30);
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const RETRY_INTERVAL: Duration = Duration::from_secs(60 * 60);
const REQUEST_BUDGET: Duration = Duration::from_secs(30);
const OPERATION_TIMEOUT_MS: u128 = 5_000;
const MAX_HEADERS_BYTES: u32 = 64 * 1024;
const MAX_TOKEN_BYTES: usize = 512;
const TOKEN_ENV: &str = "CLAWDPET_GITHUB_TOKEN";

/// Cached newer-release information; network failures leave the cache alone.
/// No error text, token, response body or network object reaches the UI.
pub struct UpdateChecker {
    updates: Receiver<Option<Release>>,
    stopping: Sender<()>,
    newer: Option<Release>,
}

impl UpdateChecker {
    /// Start one worker. Its first request is delayed to keep startup quiet.
    /// Failure to create a worker simply leaves update information unavailable.
    pub fn new() -> Self {
        let (sender, updates) = mpsc::channel();
        let (stopping, stop) = mpsc::channel();
        // Dropping the JoinHandle deliberately detaches the worker. In
        // particular, Drop must never join a thread waiting for an HTTP reply.
        let _ = thread::Builder::new()
            .name("clawdpet-updates".into())
            .spawn(move || observe(sender, stop));
        Self {
            updates,
            stopping,
            newer: None,
        }
    }

    /// Drain already available messages without blocking. True if the cached
    /// newer-release indication changed since the last poll.
    pub fn poll(&mut self) -> bool {
        let mut latest = None;
        while let Ok(release) = self.updates.try_recv() {
            latest = Some(release);
        }
        let Some(release) = latest else {
            return false;
        };
        let changed = self.newer != release;
        self.newer = release;
        changed
    }

    pub fn newer(&self) -> Option<&Release> {
        self.newer.as_ref()
    }
}

impl Default for UpdateChecker {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for UpdateChecker {
    fn drop(&mut self) {
        // The worker wakes immediately when idle. An in-flight request has its
        // own deadline and owns all its handles, so no join is necessary here.
        let _ = self.stopping.send(());
    }
}

fn observe(updates: Sender<Option<Release>>, stop: Receiver<()>) {
    let mut pause = STARTUP_DELAY;
    while matches!(stop.recv_timeout(pause), Err(RecvTimeoutError::Timeout)) {
        let result = check_release();
        if !matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            return;
        }
        pause = match result {
            Ok(release) => {
                if updates.send(release).is_err() {
                    return;
                }
                CHECK_INTERVAL
            }
            Err(()) => RETRY_INTERVAL,
        };
    }
}

fn check_release() -> Result<Option<Release>, ()> {
    let token = match std::env::var(TOKEN_ENV) {
        Ok(token) if !token.is_empty() => Some(token),
        Ok(_) | Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(_)) => return Err(()),
    };
    let body = fetch_release(token.as_deref())?;
    let release = update::parse_release_response(&body).ok_or(())?;
    let ordering =
        update::compare_versions(&release.version, env!("CARGO_PKG_VERSION")).ok_or(())?;
    Ok((ordering == Ordering::Greater).then_some(release))
}

// No Debug implementation: the wide buffer can contain the optional token.
struct Headers(Vec<u16>);

impl Headers {
    fn new(token: Option<&str>) -> Result<Self, ()> {
        let mut headers = String::from(
            "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n",
        );
        if let Some(token) = token {
            // GitHub tokens use ASCII letters, digits and underscores. Allow
            // dots/hyphens as well, but reject whitespace, NUL and header injection.
            if token.is_empty()
                || token.len() > MAX_TOKEN_BYTES
                || !token
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            {
                return Err(());
            }
            headers.push_str("Authorization: Bearer ");
            headers.push_str(token);
            headers.push_str("\r\n");
        }
        Ok(Self(headers.encode_utf16().collect()))
    }
}

impl Drop for Headers {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, ()> {
        if raw.is_null() {
            Err(())
        } else {
            Ok(Self(raw))
        }
    }

    fn option(&self, option: u32, value: u32) -> Result<(), ()> {
        unsafe {
            WinHttpSetOption(
                Some(self.0.cast_const()),
                option,
                Some(&value.to_ne_bytes()),
            )
        }
        .map_err(|_| ())
    }

    fn timeouts(&self, deadline: Instant) -> Result<(), ()> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(());
        }
        let millis = remaining.as_millis().clamp(1, OPERATION_TIMEOUT_MS) as i32;
        unsafe { WinHttpSetTimeouts(self.0, millis, millis, millis, millis) }.map_err(|_| ())?;
        self.option(WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, millis as u32)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

struct HttpRequest {
    // Close the request before its parent handles.
    request: Handle,
    _connection: Handle,
    _session: Handle,
}

fn open_request(deadline: Instant) -> Result<HttpRequest, ()> {
    let user_agent = wide(concat!("clawdpet-update/", env!("CARGO_PKG_VERSION")));
    let session = Handle::new(unsafe {
        WinHttpOpen(
            PCWSTR(user_agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    })?;
    session.timeouts(deadline)?;
    session.option(
        WINHTTP_OPTION_SECURE_PROTOCOLS,
        WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
    )?;
    session.option(WINHTTP_OPTION_CONNECT_RETRIES, 1)?;
    session.option(WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE, MAX_HEADERS_BYTES)?;
    let host = wide(update::API_HOST);
    let connection = Handle::new(unsafe {
        WinHttpConnect(
            session.0,
            PCWSTR(host.as_ptr()),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        )
    })?;
    let path = wide(update::API_PATH);
    let request = Handle::new(unsafe {
        WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    })?;
    request.option(
        WINHTTP_OPTION_DISABLE_FEATURE,
        WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION,
    )?;
    request.option(
        WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
    )?;
    request.option(
        WINHTTP_OPTION_AUTOLOGON_POLICY,
        WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
    )?;
    Ok(HttpRequest {
        request,
        _connection: connection,
        _session: session,
    })
}

fn fetch_release(token: Option<&str>) -> Result<Vec<u8>, ()> {
    // Build/validate headers before opening anything. This is the only place
    // authorization is ever used, always against the one fixed HTTPS host.
    let headers = Headers::new(token)?;
    let deadline = Instant::now() + REQUEST_BUDGET;
    let http = open_request(deadline)?;
    let request = &http.request;
    request.timeouts(deadline)?;
    unsafe { WinHttpSendRequest(request.0, Some(&headers.0), None, 0, 0, 0) }.map_err(|_| ())?;
    request.timeouts(deadline)?;
    unsafe { WinHttpReceiveResponse(request.0, ptr::null_mut()) }.map_err(|_| ())?;
    if number_header(request, WINHTTP_QUERY_STATUS_CODE)? != 200 {
        // This includes private-repository 404s, expired credentials, rate
        // limits and all redirects. There is no fallback to another URL.
        return Err(());
    }
    let length = content_length(request);
    if length.is_some_and(|length| length > MAX_RELEASE_BYTES as u64) {
        return Err(());
    }
    let mut body = Vec::with_capacity(8192);
    let mut chunk = [0u8; 8192];
    loop {
        request.timeouts(deadline)?;
        let mut read = 0;
        unsafe {
            WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut read,
            )
        }
        .map_err(|_| ())?;
        if read == 0 {
            break;
        }
        let chunk = chunk.get(..read as usize).ok_or(())?;
        append_chunk(&mut body, chunk)?;
    }
    if Instant::now() >= deadline || length.is_some_and(|length| length != body.len() as u64) {
        return Err(());
    }
    Ok(body)
}

fn append_chunk(body: &mut Vec<u8>, chunk: &[u8]) -> Result<(), ()> {
    if body.len().checked_add(chunk.len()).ok_or(())? > MAX_RELEASE_BYTES {
        return Err(());
    }
    body.extend_from_slice(chunk);
    Ok(())
}

fn number_header(request: &Handle, header: u32) -> Result<u32, ()> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            header | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut value as *mut u32).cast()),
            &mut size,
            ptr::null_mut(),
        )
    }
    .map_err(|_| ())?;
    Ok(value)
}

fn content_length(request: &Handle) -> Option<u64> {
    let mut length = 0u64;
    let mut size = size_of::<u64>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
            PCWSTR::null(),
            Some((&mut length as *mut u64).cast()),
            &mut size,
            ptr::null_mut(),
        )
    }
    .ok()?;
    Some(length)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_request_options_are_valid_without_sending_network_traffic() {
        assert!(open_request(Instant::now() + REQUEST_BUDGET).is_ok());
        assert!(open_request(Instant::now() - Duration::from_secs(1)).is_err());
    }

    #[test]
    fn headers_are_anonymous_by_default_and_secrets_never_enter_the_url() {
        let headers = Headers::new(None).unwrap();
        let text = String::from_utf16(&headers.0).unwrap();
        assert_eq!(
            text,
            "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n"
        );
        assert!(!text.contains("Authorization"));
        let token = "test_only_explicit.github-token_123";
        let private = Headers::new(Some(token)).unwrap();
        let text = String::from_utf16(&private.0).unwrap();
        assert!(text.ends_with(&format!("Authorization: Bearer {token}\r\n")));
        assert!(!update::API_HOST.contains(token));
        assert!(!update::API_PATH.contains(token));
        assert!(!update::RELEASE_URL.contains(token));
        assert_eq!(
            update::API_PATH,
            "/repos/SkynnaSukuna/Claude-Pet-rust/releases/tags/latest-build"
        );
    }

    #[test]
    fn token_cannot_inject_headers_or_make_an_unbounded_request() {
        for token in [
            "",
            "two words",
            "x\r\nHost: evil.example",
            "x\nAuthorization: other",
            "x\0hidden",
            "non_ascii_ä",
        ] {
            assert!(Headers::new(Some(token)).is_err());
        }
        assert!(Headers::new(Some(&"x".repeat(MAX_TOKEN_BYTES + 1))).is_err());
        assert!(Headers::new(Some(&"x".repeat(MAX_TOKEN_BYTES))).is_ok());
    }

    #[test]
    fn chunked_answers_cannot_exceed_the_same_bound_as_content_length() {
        let mut body = vec![b' '; MAX_RELEASE_BYTES - 1];
        assert!(append_chunk(&mut body, b"x").is_ok());
        assert!(append_chunk(&mut body, b"y").is_err());
        assert_eq!(body.len(), MAX_RELEASE_BYTES);
        assert_eq!(body.last(), Some(&b'x'));
        assert!(append_chunk(&mut Vec::new(), &vec![0; MAX_RELEASE_BYTES + 1]).is_err());
    }

    #[test]
    fn poll_only_reads_ready_results_and_preserves_cache_on_disconnection() {
        let (sender, updates) = mpsc::channel();
        let (stopping, _stop) = mpsc::channel();
        let mut checker = UpdateChecker {
            updates,
            stopping,
            newer: None,
        };
        assert!(!checker.poll());
        let release = Release {
            version: "0.2.10".into(),
            page_url: update::RELEASE_URL,
            download_url: "https://github.com/SkynnaSukuna/Claude-Pet-rust/releases/download/latest-build/clawdpet-0.2.10-windows-x64.zip".into(),
        };
        sender.send(Some(release.clone())).unwrap();
        assert!(checker.poll());
        assert_eq!(checker.newer(), Some(&release));
        sender.send(Some(release.clone())).unwrap();
        assert!(!checker.poll());
        sender.send(None).unwrap();
        assert!(checker.poll());
        assert!(checker.newer().is_none());
        sender.send(Some(release.clone())).unwrap();
        checker.poll();
        drop(sender);
        assert!(!checker.poll());
        assert_eq!(checker.newer(), Some(&release));
    }
}

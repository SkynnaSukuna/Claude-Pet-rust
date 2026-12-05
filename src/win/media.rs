//! The system's list of playing media and the titles of the open windows,
//! read about once a second on a thread of their own.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::core::{Error, Result, BOOL};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Media::MediaPlaybackType;
use windows::Win32::Foundation::{E_ABORT, HWND, LPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};

use crate::judge::MediaSession;
use crate::music::MediaSource;

/// How often the list is read.
const EVERY: Duration = Duration::from_millis(1000);
/// How long to wait before asking again after Windows refused.
const RETRY: Duration = Duration::from_secs(5);
/// How long one answer from Windows is waited for.
const PATIENCE: Duration = Duration::from_secs(3);
const MAX_SESSIONS: u32 = 32;
const MAX_WINDOWS: usize = 400;
const MAX_TITLE: usize = 512;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Orders {
    stop: bool,
    watch: bool,
}

#[derive(Default)]
struct Seen {
    sessions: Vec<MediaSession>,
    titles: Vec<String>,
}

struct Shared {
    orders: Mutex<Orders>,
    wake: Condvar,
    seen: Mutex<Seen>,
    /// Goes up each time `seen` changes.
    version: AtomicU32,
    failed: AtomicBool,
    error: Mutex<String>,
}

impl Shared {
    /// Sleep for `pause`, or without end while switched off. False when it is time to end.
    fn rest(&self, pause: Duration) -> bool {
        let until = Instant::now() + pause;
        let mut orders = lock(&self.orders);
        loop {
            if orders.stop {
                return false;
            }
            if orders.watch {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return true;
                }
                orders = match self.wake.wait_timeout(orders, left) {
                    Ok((orders, _)) => orders,
                    Err(poisoned) => poisoned.into_inner().0,
                };
            } else {
                orders = self
                    .wake
                    .wait(orders)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
    }

    fn stopping(&self) -> bool {
        lock(&self.orders).stop
    }

    fn fail(&self, text: String) {
        let mut error = lock(&self.error);
        if *error != text {
            *error = text;
        }
        self.failed.store(true, Ordering::Relaxed);
    }

    /// Put what was just read where the watcher finds it; the old lists come back for reuse.
    fn publish(&self, sessions: &mut Vec<MediaSession>, titles: &mut Vec<String>) {
        let mut seen = lock(&self.seen);
        if seen.sessions != *sessions || seen.titles != *titles {
            std::mem::swap(&mut seen.sessions, sessions);
            std::mem::swap(&mut seen.titles, titles);
            self.version.fetch_add(1, Ordering::Release);
        }
    }
}

/// Wait for the answer of a WinRT call that finishes later. The crate's own
/// `get()` waits without end, which would keep the pet from quitting if an
/// app never answered; this gives up after `PATIENCE` or when asked to stop.
macro_rules! finish {
    ($operation:expr, $shared:expr) => {
        match $operation {
            Err(error) => Err(error),
            Ok(operation) => {
                let asked = Instant::now();
                loop {
                    match operation.Status() {
                        // 0 is "started"; every other state is an end.
                        Ok(status) if status.0 == 0 => {}
                        Ok(_) => break operation.GetResults(),
                        Err(error) => break Err(error),
                    }
                    if asked.elapsed() > PATIENCE || $shared.stopping() {
                        let _ = operation.Cancel();
                        break Err(Error::new(E_ABORT, "no answer in time"));
                    }
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }
    };
}

fn text(value: Result<windows::core::HSTRING>) -> String {
    value
        .map(|value| value.to_string_lossy())
        .unwrap_or_default()
}

fn read_session(shared: &Shared, session: &Session) -> MediaSession {
    let mut seen = MediaSession {
        app: text(session.SourceAppUserModelId()),
        ..MediaSession::default()
    };
    if let Ok(info) = session.GetPlaybackInfo() {
        seen.playing = info
            .PlaybackStatus()
            .is_ok_and(|status| status == PlaybackStatus::Playing);
        let kind = match info.PlaybackType().and_then(|kind| kind.Value()) {
            Ok(MediaPlaybackType::Music) => "music",
            Ok(MediaPlaybackType::Video) => "video",
            Ok(MediaPlaybackType::Image) => "image",
            Ok(_) => "unknown",
            // The app did not say.
            Err(_) => "",
        };
        seen.kind.push_str(kind);
    }
    if let Ok(properties) = finish!(session.TryGetMediaPropertiesAsync(), shared) {
        seen.title = text(properties.Title());
        seen.artist = text(properties.Artist());
        seen.album = text(properties.AlbumTitle());
    }
    seen
}

fn read_sessions(
    shared: &Shared,
    manager: &mut Option<Manager>,
    sessions: &mut Vec<MediaSession>,
) -> Result<()> {
    let manager = match manager {
        Some(manager) => manager,
        None => manager.insert(finish!(Manager::RequestAsync(), shared)?),
    };
    let list = manager.GetSessions()?;
    for index in 0..list.Size()?.min(MAX_SESSIONS) {
        if let Ok(session) = list.GetAt(index) {
            sessions.push(read_session(shared, &session));
        }
    }
    Ok(())
}

struct Windows<'a> {
    own_process: u32,
    titles: &'a mut Vec<String>,
}

unsafe extern "system" fn each_window(window: HWND, param: LPARAM) -> BOOL {
    // `param` is the `Windows` that `read_titles` keeps alive during the whole EnumWindows call.
    let windows = unsafe { &mut *(param.0 as *mut Windows) };
    if unsafe { IsWindowVisible(window) }.as_bool() {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        // Asking the pet's own window for its title would wait for the main
        // thread, which may itself be waiting for this thread to end. Other
        // programs' titles are answered by Windows without asking them.
        if process != windows.own_process {
            let mut title = [0u16; MAX_TITLE];
            let length = unsafe { GetWindowTextW(window, &mut title) };
            if length > 0 {
                windows.titles.push(String::from_utf16_lossy(
                    &title[..(length as usize).min(MAX_TITLE)],
                ));
            }
        }
    }
    BOOL::from(windows.titles.len() < MAX_WINDOWS)
}

/// Titles of all visible windows, to find the tab a track plays in.
fn read_titles(titles: &mut Vec<String>) {
    let mut windows = Windows {
        own_process: unsafe { GetCurrentProcessId() },
        titles,
    };
    // An error here only means the callback stopped the walk early.
    let _ = unsafe {
        EnumWindows(
            Some(each_window),
            LPARAM(&mut windows as *mut Windows as isize),
        )
    };
}

fn run(shared: &Shared) {
    // WinRT needs COM set up on the thread; "multithreaded" lets the thread
    // get its answers without running a message loop.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut manager: Option<Manager> = None;
    let mut sessions = Vec::new();
    let mut titles = Vec::new();
    let mut pause = Duration::ZERO;
    while shared.rest(pause) {
        sessions.clear();
        titles.clear();
        let outcome = read_sessions(shared, &mut manager, &mut sessions);
        if shared.stopping() {
            break;
        }
        match outcome {
            Ok(()) => {
                if shared.failed.swap(false, Ordering::Relaxed) {
                    lock(&shared.error).clear();
                }
                pause = EVERY;
            }
            Err(error) => {
                manager = None;
                sessions.clear();
                shared.fail(format!(
                    "Windows did not give the list of playing media: {} (0x{:08X})",
                    error.message(),
                    error.code().0
                ));
                pause = RETRY;
            }
        }
        read_titles(&mut titles);
        shared.publish(&mut sessions, &mut titles);
    }
    // Everything from COM has to be let go before COM itself.
    drop(manager);
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
}

/// Keeps the latest list of what the system says is playing.
pub struct MediaList {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// The `version` of what was last handed to the watcher.
    read: u32,
}

impl MediaList {
    pub fn new() -> MediaList {
        MediaList {
            shared: Arc::new(Shared {
                orders: Mutex::new(Orders {
                    stop: false,
                    watch: true,
                }),
                wake: Condvar::new(),
                seen: Mutex::new(Seen::default()),
                version: AtomicU32::new(0),
                failed: AtomicBool::new(false),
                error: Mutex::new(String::new()),
            }),
            thread: None,
            read: 0,
        }
    }
}

impl Default for MediaList {
    fn default() -> MediaList {
        MediaList::new()
    }
}

impl MediaSource for MediaList {
    fn start(&mut self) {
        if self.thread.is_some() {
            return;
        }
        *lock(&self.shared.orders) = Orders {
            stop: false,
            watch: true,
        };
        let shared = self.shared.clone();
        match thread::Builder::new()
            .name(String::from("clawdpet-media"))
            .spawn(move || run(&shared))
        {
            Ok(thread) => self.thread = Some(thread),
            Err(error) => self
                .shared
                .fail(format!("could not start the thread that reads it: {error}")),
        }
    }

    fn stop(&mut self) {
        lock(&self.shared.orders).stop = true;
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    fn watch(&mut self, on: bool) {
        lock(&self.shared.orders).watch = on;
        self.shared.wake.notify_all();
    }

    fn available(&self) -> bool {
        !self.shared.failed.load(Ordering::Relaxed)
    }

    fn error(&self) -> String {
        lock(&self.shared.error).clone()
    }

    fn read(&mut self, sessions: &mut Vec<MediaSession>, titles: &mut Vec<String>) -> bool {
        if self.shared.version.load(Ordering::Acquire) == self.read {
            return false;
        }
        // The thread holds this lock only to swap the lists in; if it does
        // right now, the next poll gets them.
        let Ok(seen) = self.shared.seen.try_lock() else {
            return false;
        };
        self.read = self.shared.version.load(Ordering::Acquire);
        sessions.clone_from(&seen.sessions);
        titles.clone_from(&seen.titles);
        true
    }
}

impl Drop for MediaList {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs on a real Windows only: the thread reads something, or says why not, and ends when asked.
    #[test]
    fn the_thread_reads_the_list_and_ends_promptly() {
        let mut media = MediaList::new();
        media.start();
        media.start();
        thread::sleep(Duration::from_millis(1500));
        let (mut sessions, mut titles) = (Vec::new(), Vec::new());
        let changed = media.read(&mut sessions, &mut titles);
        assert!(!media.read(&mut sessions, &mut titles));
        assert_eq!(
            media.available(),
            media.error().is_empty(),
            "{}",
            media.error()
        );
        println!(
            "changed {changed}, error {:?}, {} sessions, {} windows",
            media.error(),
            sessions.len(),
            titles.len()
        );
        for session in &sessions {
            println!("  {session:?}");
        }
        media.watch(false);
        thread::sleep(Duration::from_millis(100));
        media.watch(true);
        let asked = Instant::now();
        media.stop();
        assert!(asked.elapsed() < PATIENCE + Duration::from_secs(1));
        media.stop();
    }
}

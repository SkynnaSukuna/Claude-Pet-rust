//! Detect whether any model turn is open in the running DeepSeek Harness.
//!
//! The helper runs inside DSH's Electron/Node executable so it can decode the
//! concatenated Zstandard frames used by the installed session-log backend.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

use std::os::windows::process::CommandExt;

const DSH_EXE_NAME: &str = "DeepSeek Harness.exe";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const WINDOWS_EPOCH_TICKS: u64 = 116_444_736_000_000_000;
const NODE_HELPER: &str = include_str!("dsh-monitor.js");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DshProcess {
    pid: u32,
    started_at_ms: u64,
}

struct Helper {
    process: DshProcess,
    child: Child,
    updates: Receiver<bool>,
}

/// Receives the latest activity state from a background DSH log observer.
pub struct DshWatcher {
    updates: Receiver<bool>,
    active: bool,
    stop: Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl DshWatcher {
    pub fn new() -> DshWatcher {
        let (sender, updates) = mpsc::channel();
        let (stop, stopping) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("clawdpet-dsh".to_string())
            .spawn(move || observe(sender, stopping))
            .ok();
        DshWatcher {
            updates,
            active: false,
            stop,
            worker,
        }
    }

    /// The value remains true through a long model or tool call with no log writes.
    pub fn working(&mut self) -> bool {
        loop {
            match self.updates.try_recv() {
                Ok(active) => self.active = active,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.active = false;
                    break;
                }
            }
        }
        self.active
    }
}

impl Default for DshWatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DshWatcher {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn observe(sender: Sender<bool>, stopping: Receiver<()>) {
    let mut helper: Option<Helper> = None;
    loop {
        match stopping.try_recv() {
            Ok(()) | Err(TryRecvError::Disconnected) => break,
            Err(TryRecvError::Empty) => {}
        }
        let running = dsh_process();
        if helper.as_ref().map(|helper| helper.process) != running {
            stop_helper(&mut helper);
            if sender.send(false).is_err() {
                break;
            }
            if let (Some(process), Some(root)) = (running, session_root()) {
                helper = spawn_helper(process, root);
            }
        }

        if helper.is_none() {
            match stopping.recv_timeout(Duration::from_secs(1)) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            continue;
        }
        let update = helper
            .as_ref()
            .unwrap()
            .updates
            .recv_timeout(Duration::from_millis(500));
        match update {
            Ok(active) => {
                if sender.send(active).is_err() {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let exited = helper
                    .as_mut()
                    .is_some_and(|helper| helper.child.try_wait().ok().flatten().is_some());
                if exited {
                    stop_helper(&mut helper);
                    if sender.send(false).is_err() {
                        break;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                stop_helper(&mut helper);
                if sender.send(false).is_err() {
                    break;
                }
            }
        }
    }
    stop_helper(&mut helper);
}

fn stop_helper(helper: &mut Option<Helper>) {
    if let Some(mut helper) = helper.take() {
        let _ = helper.child.kill();
        let _ = helper.child.wait();
    }
}

fn spawn_helper(process: DshProcess, root: PathBuf) -> Option<Helper> {
    let runtime = dsh_runtime()?;
    if !root.is_dir() {
        return None;
    }
    let mut child = Command::new(runtime)
        .args(["-e", NODE_HELPER, "--"])
        .arg(root)
        .arg(process.started_at_ms.saturating_sub(5000).to_string())
        .env("ELECTRON_RUN_AS_NODE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let (sender, updates) = mpsc::channel();
    let _ = thread::Builder::new()
        .name("clawdpet-dsh-log".to_string())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if sender.send(line.trim() == "1").is_err() {
                            break;
                        }
                    }
                }
            }
        });
    Some(Helper {
        process,
        child,
        updates,
    })
}

fn dsh_runtime() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("DSH_NODE_EXECUTABLE").map(PathBuf::from) {
        if path.is_file() {
            return Some(path);
        }
    }

    let mut candidates = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(local)
                .join("Programs")
                .join("DeepSeek Harness")
                .join(DSH_EXE_NAME),
        );
    }
    for key in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(folder) = std::env::var_os(key) {
            candidates.push(
                PathBuf::from(folder)
                    .join("DeepSeek Harness")
                    .join(DSH_EXE_NAME),
            );
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn session_root() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("DSH_HOME") {
        let home = PathBuf::from(home);
        return Some(if home.file_name() == Some(OsStr::new("sessions")) {
            home
        } else {
            home.join("sessions")
        });
    }
    if let Some(profile) = std::env::var_os("DSH_PROFILE_DIR") {
        if let Some(home) = PathBuf::from(profile)
            .parent()
            .and_then(|profiles| profiles.parent())
        {
            return Some(home.join("sessions"));
        }
    }
    std::env::var_os("USERPROFILE").map(|user| PathBuf::from(user).join(".dsh").join("sessions"))
}

fn dsh_process() -> Option<DshProcess> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    let mut entries = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe {
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&unit| unit == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                if name.eq_ignore_ascii_case(DSH_EXE_NAME) {
                    entries.push((entry.th32ProcessID, entry.th32ParentProcessID));
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }

    let own_pid = unsafe { GetCurrentProcessId() };
    let dsh_pids: HashSet<u32> = entries.iter().map(|(pid, _)| *pid).collect();
    entries
        .into_iter()
        .filter(|(_, parent)| !dsh_pids.contains(parent) && *parent != own_pid)
        .filter_map(|(pid, _)| {
            process_start(pid).map(|started_at_ms| DshProcess { pid, started_at_ms })
        })
        .max_by_key(|process| process.started_at_ms)
}

fn process_start(pid: u32) -> Option<u64> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let result =
        unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) };
    unsafe {
        let _ = CloseHandle(process);
    }
    result.ok()?;
    let ticks = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
    Some(ticks.saturating_sub(WINDOWS_EPOCH_TICKS) / 10_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disconnected_observer_clears_a_previous_active_turn() {
        let (sender, updates) = mpsc::channel();
        let (stop, _stopping) = mpsc::channel();
        let mut watcher = DshWatcher {
            updates,
            active: false,
            stop,
            worker: None,
        };
        sender.send(true).unwrap();
        assert!(watcher.working());
        assert!(watcher.working());
        drop(sender);
        assert!(!watcher.working());
    }
}

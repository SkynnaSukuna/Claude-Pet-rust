//! What the pet senses of the computer around it, and a few errands the menu
//! runs: start with Windows, open the music report.

use std::ffi::c_void;
use std::fs;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::process::Command;

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, FILETIME, HWND, LPARAM, POINT, RECT,
};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, HDC, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId, GetSystemTimes};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, ShellExecuteW, QUERY_USER_NOTIFICATION_STATE, QUNS_BUSY,
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetClassNameW, GetCursorPos, GetDesktopWindow, GetForegroundWindow,
    GetShellWindow, GetSystemMetrics, GetWindowLongW, GetWindowRect, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed, SystemParametersInfoW,
    WindowFromPoint, GA_ROOT, GA_ROOTOWNER, GWL_EXSTYLE, SM_CXSCREEN, SM_CYSCREEN, SPI_GETWORKAREA,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

use super::dsh::DshWatcher;
use crate::brain::{Ledge, Senses};

use crate::shell::{
    cpu_load, window_ledges, window_ledges_with_owners, CpuTimes, Pane, Rect, Typing, MAX_LEDGES,
};

/// True if another clawdpet already runs for this user.
pub fn already_running() -> bool {
    // The handle is never closed: holding it until the process ends is what
    // keeps the name taken.
    unsafe {
        match CreateMutexW(None, false, w!("clawdpet-one-instance")) {
            Ok(_) => GetLastError() == ERROR_ALREADY_EXISTS,
            Err(_) => false,
        }
    }
}

pub fn open_releases() {
    let url: Vec<u16> = crate::update::RELEASE_URL
        .encode_utf16()
        .chain([0])
        .collect();
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(url.as_ptr()),
            None,
            None,
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}

pub fn cursor() -> Option<POINT> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point).ok().map(|_| point) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Monitor {
    /// Full screen bounds in virtual-desktop coordinates.
    pub bounds: Rect,
    /// Screen bounds with the taskbar and dock areas removed.
    pub work_area: Rect,
}

/// Every connected display and its usable desktop area, in virtual-desktop
/// coordinates. Enumeration order is the order Windows reports the displays.
pub fn monitors() -> Vec<Monitor> {
    let mut monitors = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(add_monitor),
            LPARAM(&mut monitors as *mut Vec<Monitor> as isize),
        );
    }
    monitors
}

unsafe extern "system" fn add_monitor(
    handle: HMONITOR,
    _dc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let monitors = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(handle, &mut info) }.as_bool() {
        monitors.push(Monitor {
            bounds: Rect {
                left: info.rcMonitor.left,
                top: info.rcMonitor.top,
                right: info.rcMonitor.right,
                bottom: info.rcMonitor.bottom,
            },
            work_area: Rect {
                left: info.rcWork.left,
                top: info.rcWork.top,
                right: info.rcWork.right,
                bottom: info.rcWork.bottom,
            },
        });
    }
    BOOL(1)
}

/// The monitor nearest this virtual-desktop point and its work area.
pub fn monitor_at(point: POINT) -> Option<Monitor> {
    unsafe {
        let handle = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        if handle.is_invalid() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(handle, &mut info)
            .as_bool()
            .then_some(Monitor {
                bounds: Rect {
                    left: info.rcMonitor.left,
                    top: info.rcMonitor.top,
                    right: info.rcMonitor.right,
                    bottom: info.rcMonitor.bottom,
                },
                work_area: Rect {
                    left: info.rcWork.left,
                    top: info.rcWork.top,
                    right: info.rcWork.right,
                    bottom: info.rcWork.bottom,
                },
            })
    }
}

/// The primary screen without the taskbar.
pub fn work_area() -> Rect {
    let mut rect = RECT::default();
    let found = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rect as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if found.is_ok() && rect.right > rect.left && rect.bottom > rect.top {
        return Rect {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        };
    }
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    Rect {
        left: 0,
        top: 0,
        right: width.max(640),
        bottom: height.max(480),
    }
}

/// Dots per inch of the monitor nearest this virtual-desktop point: 96 at 100% zoom.
pub fn dpi_at(point: POINT) -> u32 {
    let (mut x, mut y) = (0u32, 0u32);
    unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        match GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) {
            Ok(()) if x > 0 => x,
            _ => 96,
        }
    }
}

/// A full-screen app, game or presentation is in front of this monitor.
pub fn screen_is_busy(monitor: Rect) -> bool {
    unsafe {
        SHQueryUserNotificationState()
            .is_ok_and(|state| notification_hides_pet(state, GetForegroundWindow(), monitor))
    }
}

fn notification_hides_pet(
    state: QUERY_USER_NOTIFICATION_STATE,
    foreground: HWND,
    monitor: Rect,
) -> bool {
    if state == QUNS_PRESENTATION_MODE {
        return true;
    }
    if state != QUNS_BUSY && state != QUNS_RUNNING_D3D_FULL_SCREEN {
        return false;
    }
    if foreground.is_invalid() || desktop_or_wallpaper_window(foreground) {
        return false;
    }
    let mut rect = RECT::default();
    // "Busy" can be reported for an ordinary window too. Hide only when
    // an application actually covers this monitor, not just its centre.
    unsafe { GetWindowRect(foreground, &mut rect) }.is_ok() && covers_monitor(rect, monitor)
}

/// Clicking the wallpaper can make Explorer the foreground window while the
/// shell still reports "busy". Its screen-sized desktop is not a fullscreen
/// app. Wallpaper renderers hosted under WorkerW have the same exemption.
fn desktop_or_wallpaper_window(window: HWND) -> bool {
    unsafe {
        let desktop = GetDesktopWindow();
        let shell = GetShellWindow();
        for candidate in [
            window,
            GetAncestor(window, GA_ROOT),
            GetAncestor(window, GA_ROOTOWNER),
        ] {
            if candidate.is_invalid() {
                continue;
            }
            if candidate == desktop || candidate == shell {
                return true;
            }
            let mut class = [0u16; 256];
            let count = GetClassNameW(candidate, &mut class).max(0) as usize;
            if matches!(
                String::from_utf16_lossy(&class[..count]).as_str(),
                "Progman"
                    | "WorkerW"
                    | "SHELLDLL_DefView"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
            ) {
                return true;
            }
        }
        false
    }
}

/// A desktop background or its icons, excluding taskbars and application windows.
pub fn desktop_at(point: POINT) -> bool {
    desktop_input_window(unsafe { WindowFromPoint(point) })
}

fn desktop_input_window(window: HWND) -> bool {
    if window.is_invalid() {
        return false;
    }
    unsafe {
        let desktop = GetDesktopWindow();
        let shell = GetShellWindow();
        for candidate in [
            window,
            GetAncestor(window, GA_ROOT),
            GetAncestor(window, GA_ROOTOWNER),
        ] {
            if candidate.is_invalid() {
                continue;
            }
            if candidate == desktop || candidate == shell {
                return true;
            }
            let mut class = [0u16; 256];
            let count = GetClassNameW(candidate, &mut class).max(0) as usize;
            if matches!(
                String::from_utf16_lossy(&class[..count]).as_str(),
                "Progman" | "WorkerW" | "SHELLDLL_DefView"
            ) {
                return true;
            }
        }
    }
    false
}

fn covers_monitor(window: RECT, monitor: Rect) -> bool {
    window.left <= monitor.left
        && window.top <= monitor.top
        && window.right >= monitor.right
        && window.bottom >= monitor.bottom
}

#[cfg(test)]
mod fullscreen_tests {
    use super::*;
    use windows::Win32::Foundation::{LRESULT, WPARAM};

    unsafe extern "system" fn test_window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, message, wparam, lparam)
        }
    }

    const PRIMARY: Rect = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    const LEFT: Rect = Rect {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1080,
    };

    struct TestWindow(HWND);

    impl TestWindow {
        fn new(class_name: PCWSTR, parent: Option<HWND>) -> Self {
            use windows::Win32::System::LibraryLoader::GetModuleHandleW;
            use windows::Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, RegisterClassExW, WINDOW_EX_STYLE, WNDCLASSEXW, WS_CHILD, WS_POPUP,
            };
            unsafe {
                let instance = GetModuleHandleW(None).unwrap().into();
                let class = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(test_window_proc),
                    hInstance: instance,
                    lpszClassName: class_name,
                    ..Default::default()
                };
                RegisterClassExW(&class);
                let style = if parent.is_some() { WS_CHILD } else { WS_POPUP };
                // Never show or activate test windows on the user's desktop.
                Self(
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        class_name,
                        w!("fullscreen regression test"),
                        style,
                        0,
                        0,
                        PRIMARY.right,
                        PRIMARY.bottom,
                        parent,
                        None,
                        Some(instance),
                        None,
                    )
                    .unwrap(),
                )
            }
        }
    }

    impl Drop for TestWindow {
        fn drop(&mut self) {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0);
            }
        }
    }

    #[test]
    fn desktop_clicks_and_hosted_wallpapers_do_not_hide_the_pet() {
        for class in [w!("Progman"), w!("WorkerW"), w!("SHELLDLL_DefView")] {
            let desktop = TestWindow::new(class, None);
            let wallpaper = TestWindow::new(w!("clawdpet-test-wallpaper"), Some(desktop.0));
            let mut rect = RECT::default();
            unsafe { GetWindowRect(desktop.0, &mut rect) }.unwrap();
            assert!(
                covers_monitor(rect, PRIMARY),
                "fixture must cover the monitor"
            );
            for state in [QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN] {
                for _ in 0..20 {
                    assert!(!notification_hides_pet(state, desktop.0, PRIMARY));
                    assert!(!notification_hides_pet(state, wallpaper.0, PRIMARY));
                }
            }
        }
        for desktop in [unsafe { GetDesktopWindow() }, unsafe { GetShellWindow() }] {
            assert!(!notification_hides_pet(QUNS_BUSY, desktop, PRIMARY));
        }
    }

    #[test]
    fn snowball_clicks_accept_desktop_icons_but_reject_taskbars_and_apps() {
        for class in [w!("Progman"), w!("WorkerW"), w!("SHELLDLL_DefView")] {
            let desktop = TestWindow::new(class, None);
            let icons = TestWindow::new(w!("clawdpet-test-icons"), Some(desktop.0));
            assert!(desktop_input_window(desktop.0));
            assert!(desktop_input_window(icons.0));
        }
        for class in [
            w!("Shell_TrayWnd"),
            w!("Shell_SecondaryTrayWnd"),
            w!("clawdpet-test-app"),
        ] {
            let app = TestWindow::new(class, None);
            assert!(!desktop_input_window(app.0));
        }
        assert!(!desktop_input_window(HWND::default()));
    }

    #[test]
    fn real_fullscreen_apps_and_explicit_presentations_still_hide_the_pet() {
        use windows::Win32::UI::Shell::QUNS_ACCEPTS_NOTIFICATIONS;
        let game = TestWindow::new(w!("clawdpet-test-fullscreen-game"), None);
        for state in [QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN] {
            assert!(notification_hides_pet(state, game.0, PRIMARY));
            assert!(!notification_hides_pet(state, game.0, LEFT));
            assert!(!notification_hides_pet(state, HWND::default(), PRIMARY));
        }
        assert!(!notification_hides_pet(
            QUNS_ACCEPTS_NOTIFICATIONS,
            game.0,
            PRIMARY
        ));
        assert!(notification_hides_pet(
            QUNS_PRESENTATION_MODE,
            game.0,
            PRIMARY
        ));
        assert!(notification_hides_pet(
            QUNS_PRESENTATION_MODE,
            unsafe { GetDesktopWindow() },
            PRIMARY
        ));
    }

    #[test]
    fn an_ordinary_busy_window_does_not_hide_the_pet() {
        let window = RECT {
            left: 459,
            top: 334,
            right: 1709,
            bottom: 1052,
        };
        assert!(!covers_monitor(window, PRIMARY));
        let maximised_work_area = RECT {
            left: 0,
            top: 28,
            right: 1920,
            bottom: 1080,
        };
        assert!(!covers_monitor(maximised_work_area, PRIMARY));
    }

    #[test]
    fn fullscreen_hides_only_the_monitor_it_covers() {
        let window = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert!(covers_monitor(window, PRIMARY));
        assert!(!covers_monitor(window, LEFT));
        let left_window = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        assert!(covers_monitor(left_window, LEFT));
        assert!(!covers_monitor(left_window, PRIMARY));
    }

    #[test]
    fn a_fullscreen_window_can_cover_multiple_displays() {
        let window = RECT {
            left: -1920,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert!(covers_monitor(window, PRIMARY));
        assert!(covers_monitor(window, LEFT));
    }
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_NAME: PCWSTR = w!("clawdpet");

/// True if Windows starts the pet when the user signs in.
pub fn autostart() -> bool {
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        ) == ERROR_SUCCESS
    }
}

pub fn set_autostart(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME);
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        // Quoted, so a path with spaces stays one piece.
        let quote = u16::from(b'"');
        let mut command: Vec<u16> = vec![quote];
        command.extend(exe.as_os_str().encode_wide());
        command.extend([quote, 0]);
        let bytes = (command.len() * size_of::<u16>()) as u32;
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_NAME,
            REG_SZ.0,
            Some(command.as_ptr() as *const c_void),
            bytes,
        );
    }
}

/// Write the text to a file in the temp folder and show it in Notepad.
pub fn open_report(text: &str) {
    let path = std::env::temp_dir().join("clawdpet-music-report.txt");
    // The mark at the start tells Notepad the file is UTF-8, so track titles
    // in any alphabet read right.
    let mut bytes = Vec::with_capacity(text.len() + 3);
    bytes.extend_from_slice(b"\xEF\xBB\xBF");
    bytes.extend_from_slice(text.replace("\r\n", "\n").replace('\n', "\r\n").as_bytes());
    if fs::write(&path, bytes).is_ok() {
        let _ = Command::new("notepad.exe").arg(&path).spawn();
    }
}

fn ticks(time: FILETIME) -> u64 {
    u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
}

fn cpu_times() -> Option<CpuTimes> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
    Some(CpuTimes {
        idle: ticks(idle),
        kernel: ticks(kernel),
        user: ticks(user),
    })
}

/// The slow senses are read now and then and remembered in between.
pub struct System {
    typing: Typing,
    senses: Senses,
    cpu: Option<CpuTimes>,
    next_second: f64,
    next_battery: f64,
    process: u32,
    dsh: DshWatcher,
}

impl System {
    pub fn new() -> System {
        System {
            typing: Typing::new(),
            senses: Senses::default(),
            cpu: None,
            next_second: 0.0,
            next_battery: 0.0,
            process: unsafe { GetCurrentProcessId() },
            dsh: DshWatcher::new(),
        }
    }

    /// `now` is seconds on a steady clock.
    pub fn senses(&mut self, now: f64) -> Senses {
        let at = cursor();
        self.senses.cursor = at.map(|point| (point.x as f32, point.y as f32));
        self.senses.dsh_working = self.dsh.working();

        // Only when the last input happened, never what it was.
        let mut input = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if unsafe { GetLastInputInfo(&mut input) }.as_bool() {
            let idle = unsafe { GetTickCount() }.wrapping_sub(input.dwTime);
            self.senses.idle_seconds = idle as f32 / 1000.0;
            let at = at.map_or((0, 0), |point| (point.x, point.y));
            self.senses.typing = self.typing.update(now, input.dwTime, at);
        } else {
            self.senses.idle_seconds = 0.0;
            self.senses.typing = false;
        }

        if now >= self.next_second {
            self.next_second = now + 1.0;
            let times = cpu_times();
            if let (Some(before), Some(after)) = (self.cpu, times) {
                if let Some(load) = cpu_load(before, after) {
                    self.senses.cpu_load = load;
                }
            }
            self.cpu = times;

            let time = unsafe { GetLocalTime() };
            self.senses.hour = time.wHour as u8;
            self.senses.minute = time.wMinute as u8;
            self.senses.month = time.wMonth as u8;
            self.senses.day = time.wDay as u8;
        }

        if now >= self.next_battery {
            self.next_battery = now + 30.0;
            let mut power = SYSTEM_POWER_STATUS::default();
            if unsafe { GetSystemPowerStatus(&mut power) }.is_ok() {
                // 255 in either field means Windows doesn't know.
                let critical = power.BatteryFlag != 255 && power.BatteryFlag & 4 != 0;
                self.senses.on_battery = power.ACLineStatus == 0;
                self.senses.battery_low =
                    self.senses.on_battery && (power.BatteryLifePercent <= 20 || critical);
            }
        }
        self.senses
    }

    /// The window tops the pet could stand on right now. Returns how many
    /// were written to `out`.
    pub fn ledges(
        &self,
        area: Rect,
        min_width: i32,
        headroom: i32,
        out: &mut [Ledge; MAX_LEDGES],
    ) -> usize {
        let panes = Panes::read(self.process);
        window_ledges(&panes.list[..panes.count], area, min_width, headroom, out)
    }
}

impl Default for System {
    fn default() -> System {
        System::new()
    }
}

/// A visible top-level application window and its drawn bounds.
#[derive(Clone, Copy, Debug)]
pub struct WindowSurface {
    pub hwnd: HWND,
    pub rect: Rect,
}

/// An exposed, standable segment of a window top and the full host bounds.
#[derive(Clone, Copy, Debug)]
pub struct WindowLedge {
    pub hwnd: HWND,
    pub rect: Rect,
    pub ledge: Ledge,
}

/// Maximum vertical distance for placing an object on a window top.
pub const WINDOW_LEDGE_SNAP_DISTANCE: i32 = 24;

/// The nearest exposed window top within `WINDOW_LEDGE_SNAP_DISTANCE` pixels
/// of `point.y`, with `point.x` in the half-open segment `[left, right)`.
/// Only edges on a monitor's work area with the requested width and headroom
/// qualify; equal distances prefer the window in front.
pub fn window_ledge_at(point: POINT, min_width: i32, headroom: i32) -> Option<WindowLedge> {
    select_window_ledge(&window_ledge_surfaces(min_width, headroom), point, None)
}

/// Revalidate an attached object on `hwnd`, using the same exposed segments as
/// `window_ledge_at`. Only `point.x` matters: the host may have moved vertically.
pub fn window_ledge_for(
    hwnd: HWND,
    point: POINT,
    min_width: i32,
    headroom: i32,
) -> Option<WindowLedge> {
    select_window_ledge(
        &window_ledge_surfaces(min_width, headroom),
        point,
        Some(hwnd),
    )
}

/// All exposed window tops on the connected monitors, front to back. Shares
/// the pet's ordinary-window filters and 48-window limit, and emits at most
/// `MAX_LEDGES` segments per work area. One window enumeration serves the whole
/// result so all attached objects can be checked against the same snapshot.
pub fn window_ledge_surfaces(min_width: i32, headroom: i32) -> Vec<WindowLedge> {
    let panes = Panes::read(unsafe { GetCurrentProcessId() });
    let mut areas: Vec<Rect> = monitors()
        .into_iter()
        .map(|monitor| monitor.work_area)
        .collect();
    if areas.is_empty() {
        areas.push(work_area());
    }
    collect_window_ledge_surfaces(&panes, &areas, min_width, headroom)
}

fn collect_window_ledge_surfaces(
    panes: &Panes,
    areas: &[Rect],
    min_width: i32,
    headroom: i32,
) -> Vec<WindowLedge> {
    let mut surfaces = Vec::new();
    for &area in areas {
        window_ledges_with_owners(
            &panes.list[..panes.count],
            area,
            min_width,
            headroom,
            |index, ledge| {
                surfaces.push((
                    index,
                    WindowLedge {
                        hwnd: panes.handles[index],
                        rect: panes.list[index].rect,
                        ledge,
                    },
                ));
            },
        );
    }
    // The monitor enumeration order must not override window z-order.
    surfaces.sort_by_key(|&(owner, _)| owner);
    surfaces.into_iter().map(|(_, surface)| surface).collect()
}

fn select_window_ledge(
    surfaces: &[WindowLedge],
    point: POINT,
    hwnd: Option<HWND>,
) -> Option<WindowLedge> {
    let mut best: Option<(i64, WindowLedge)> = None;
    for &surface in surfaces {
        if hwnd.is_some_and(|hwnd| hwnd != surface.hwnd)
            || (point.x as f32) < surface.ledge.left
            || (point.x as f32) >= surface.ledge.right
        {
            continue;
        }
        let distance = (i64::from(point.y) - i64::from(surface.rect.top)).abs();
        if hwnd.is_none() && distance > i64::from(WINDOW_LEDGE_SNAP_DISTANCE) {
            continue;
        }
        if best.as_ref().is_none_or(|&(dy, _)| distance < dy) {
            best = Some((distance, surface));
        }
    }
    best.map(|(_, surface)| surface)
}

#[cfg(test)]
mod window_ledge_tests {
    use super::*;

    const AREA: Rect = Rect {
        left: 0,
        top: 0,
        right: 1000,
        bottom: 800,
    };

    fn pane(left: i32, top: i32, right: i32, bottom: i32) -> Pane {
        Pane {
            rect: Rect {
                left,
                top,
                right,
                bottom,
            },
            standable: true,
        }
    }

    fn panes(list: &[Pane]) -> Panes {
        let mut panes = Panes {
            list: [Pane::default(); MAX_PANES],
            handles: [HWND::default(); MAX_PANES],
            count: list.len(),
            process: 0,
        };
        panes.list[..list.len()].copy_from_slice(list);
        for (index, handle) in panes.handles[..list.len()].iter_mut().enumerate() {
            *handle = HWND((index + 1) as *mut c_void);
        }
        panes
    }

    fn find_window_ledge(
        panes: &Panes,
        areas: &[Rect],
        point: POINT,
        min_width: i32,
        headroom: i32,
        hwnd: Option<HWND>,
    ) -> Option<WindowLedge> {
        select_window_ledge(
            &collect_window_ledge_surfaces(panes, areas, min_width, headroom),
            point,
            hwnd,
        )
    }

    #[test]
    fn point_queries_choose_the_nearest_y_then_z_order_with_an_inclusive_snap_limit() {
        let panes = panes(&[pane(0, 200, 500, 210), pane(0, 240, 500, 500)]);
        let at = |x, y| find_window_ledge(&panes, &[AREA], POINT { x, y }, 100, 60, None);
        assert_eq!(at(100, 224).unwrap().hwnd, panes.handles[1]);
        assert_eq!(at(100, 220).unwrap().hwnd, panes.handles[0]);
        assert_eq!(at(100, 176).unwrap().hwnd, panes.handles[0]);
        assert!(at(100, 175).is_none());
        assert!(at(500, 200).is_none());
        assert!(at(100, i32::MIN).is_none());
    }

    #[test]
    fn attached_objects_ignore_old_y_but_require_their_own_exposed_segment() {
        let panes = panes(&[pane(100, 100, 200, 400), pane(0, 200, 300, 500)]);
        let host = panes.handles[1];
        let point = POINT { x: 50, y: i32::MAX };
        let found = find_window_ledge(&panes, &[AREA], point, 100, 60, Some(host)).unwrap();
        assert_eq!(found.hwnd, host);
        assert_eq!(found.rect, panes.list[1].rect);
        assert_eq!(
            found.ledge,
            Ledge {
                left: 0.0,
                right: 100.0,
                y: 200.0
            }
        );
        assert!(find_window_ledge(
            &panes,
            &[AREA],
            POINT { x: 150, y: 200 },
            100,
            60,
            Some(host)
        )
        .is_none());
        assert!(
            find_window_ledge(&panes, &[AREA], POINT { x: 150, y: 200 }, 100, 60, None).is_none()
        );
        assert!(find_window_ledge(&panes, &[AREA], point, 101, 60, Some(host)).is_none());
        assert!(find_window_ledge(&panes, &[AREA], point, 100, 201, Some(host)).is_none());
        assert!(
            find_window_ledge(&panes, &[AREA], point, 100, 60, Some(HWND::default())).is_none()
        );
    }

    #[test]
    fn maximised_hosts_are_rejected_and_still_occlude_other_hosts() {
        let panes = panes(&[
            Pane {
                rect: AREA,
                standable: false,
            },
            pane(0, 200, 500, 500),
        ]);
        let point = POINT { x: 100, y: 200 };
        assert!(find_window_ledge(&panes, &[AREA], point, 100, 60, None).is_none());
        for &host in &panes.handles[..panes.count] {
            assert!(find_window_ledge(&panes, &[AREA], point, 100, 60, Some(host)).is_none());
        }
    }

    #[test]
    fn monitor_work_areas_do_not_depend_on_pointer_y_or_monitor_enumeration_order() {
        let areas = [
            AREA,
            Rect {
                top: 800,
                bottom: 1600,
                ..AREA
            },
        ];
        let panes = panes(&[pane(0, 810, 500, 1000), pane(0, 790, 500, 800)]);
        let point = POINT { x: 100, y: 800 };
        // The first area emits the back window first; z-order still breaks the tie.
        assert_eq!(
            find_window_ledge(&panes, &areas, point, 100, 0, None)
                .unwrap()
                .hwnd,
            panes.handles[0]
        );
        // The front window lacks headroom on the lower display. The exposed top
        // on the upper display remains available even with the pointer below it.
        assert_eq!(
            find_window_ledge(&panes, &areas, point, 100, 20, None)
                .unwrap()
                .hwnd,
            panes.handles[1]
        );
        let old_point = POINT {
            x: 100,
            y: i32::MIN,
        };
        assert!(
            find_window_ledge(&panes, &areas, old_point, 100, 20, Some(panes.handles[0])).is_none()
        );
        assert_eq!(
            find_window_ledge(&panes, &areas, old_point, 100, 10, Some(panes.handles[0]))
                .unwrap()
                .hwnd,
            panes.handles[0]
        );
    }
}

struct WindowSurfaces {
    process: u32,
    entries: Vec<WindowSurface>,
}

unsafe extern "system" fn add_window_surface(hwnd: HWND, data: LPARAM) -> BOOL {
    let surfaces = unsafe { &mut *(data.0 as *mut WindowSurfaces) };
    if let Some(pane) = unsafe { ordinary_window(hwnd, surfaces.process) } {
        surfaces.entries.push(WindowSurface {
            hwnd,
            rect: pane.rect,
        });
    }
    BOOL(1)
}

/// Visible ordinary windows, enumerated front to back; Clawdpet's own layers
/// and noninteractive shell/tool windows are excluded.
pub fn window_surfaces() -> Vec<WindowSurface> {
    let mut surfaces = WindowSurfaces {
        process: unsafe { GetCurrentProcessId() },
        entries: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(add_window_surface),
            LPARAM(&mut surfaces as *mut WindowSurfaces as isize),
        );
    }
    surfaces.entries
}

pub fn window_rect(hwnd: HWND) -> Option<Rect> {
    unsafe { ordinary_window(hwnd, GetCurrentProcessId()) }.map(|pane| pane.rect)
}

pub fn window_is_alive(hwnd: HWND) -> bool {
    unsafe { IsWindow(Some(hwnd)).as_bool() }
}

/// Return the topmost ordinary application window under a virtual-desktop point.
pub fn window_at(point: POINT) -> Option<WindowSurface> {
    window_surfaces().into_iter().find(|window| {
        point.x >= window.rect.left
            && point.x < window.rect.right
            && point.y >= window.rect.top
            && point.y < window.rect.bottom
    })
}

/// Windows further back than this many are almost always fully covered.
const MAX_PANES: usize = 48;

struct Panes {
    list: [Pane; MAX_PANES],
    handles: [HWND; MAX_PANES],
    count: usize,
    process: u32,
}

impl Panes {
    fn read(process: u32) -> Panes {
        let mut panes = Panes {
            list: [Pane::default(); MAX_PANES],
            handles: [HWND::default(); MAX_PANES],
            count: 0,
            process,
        };
        // An error here only means the list was cut short, by us or by Windows.
        let _ = unsafe { EnumWindows(Some(add_pane), LPARAM(&mut panes as *mut Panes as isize)) };
        panes
    }
}

/// Called by Windows for every top-level window, front to back.
unsafe extern "system" fn add_pane(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let panes = unsafe { &mut *(lparam.0 as *mut Panes) };
    if panes.count < MAX_PANES {
        if let Some(pane) = unsafe { ordinary_window(hwnd, panes.process) } {
            panes.list[panes.count] = pane;
            panes.handles[panes.count] = hwnd;
            panes.count += 1;
        }
    }
    BOOL::from(panes.count < MAX_PANES)
}

/// A window the user sees as a window: shown, with a title, not ours.
unsafe fn ordinary_window(hwnd: HWND, own_process: u32) -> Option<Pane> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        // Tool windows, and the see-through overlays some programs stretch
        // over the whole screen.
        let not_ordinary = WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0;
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & not_ordinary != 0 {
            return None;
        }
        if GetWindowTextLengthW(hwnd) == 0 {
            return None;
        }
        let mut process = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut process));
        if process == own_process {
            return None;
        }
        // Windows on other virtual desktops and suspended store apps count as
        // visible but are "cloaked": nothing of them is on the screen.
        let mut cloaked = 0u32;
        let asked = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            size_of::<u32>() as u32,
        );
        if asked.is_ok() && cloaked != 0 {
            return None;
        }
        // The plain window rectangle includes an invisible border for
        // resizing; this one is what is drawn.
        let mut rect = RECT::default();
        let drawn = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut c_void,
            size_of::<RECT>() as u32,
        );
        if drawn.is_err() && GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
        Some(Pane {
            rect: Rect {
                left: rect.left,
                top: rect.top,
                right: rect.right,
                bottom: rect.bottom,
            },
            standable: !IsZoomed(hwnd).as_bool(),
        })
    }
}

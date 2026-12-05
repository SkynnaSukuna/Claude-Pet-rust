//! The pet's windows, the mouse, and the loop that keeps it all going.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use std::slice;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_CONTROL, VK_LBUTTON, VK_LCONTROL,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetWindowLongW,
    IsWindowVisible, LoadCursorW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
    SetTimer, SetWindowPos, ShowWindow, UpdateLayeredWindow, GWL_EXSTYLE, HCURSOR, HMENU,
    HWND_TOPMOST, IDC_HAND, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WINDOW_EX_STYLE, WM_CAPTURECHANGED, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP, WM_SETTINGCHANGE,
    WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use super::settings;
use super::system::{self, System};
use super::tray::{self, Command, MenuState, Tray, TRAY_MESSAGE};
use super::update::UpdateChecker;
use super::weather::WeatherOverlay;
use crate::brain::{Bounds, Brain, Ledge};
use crate::christmas::{
    ChristmasAction, Decoration, DecorationId, LandingSurface, Scene as ChristmasScene,
    Screen as ChristmasMonitor, ThrowGesture,
};
use crate::music::MusicWatcher;
use crate::santa::{FlightFrame, SantaFlight};
use crate::shell::{self, Options, Rect, Settings, Size, MAX_LEDGES};
use crate::sprites::{
    self, Canvas, PropCanvas, PropKind, View, CANVAS_H, CANVAS_W, HEIGHT, MAX_PROPS, PAD_TOP,
    PAD_X, PROP_SIZE, WIDTH,
};

const PET_CLASS: PCWSTR = w!("clawdpet");
const PROP_CLASS: PCWSTR = w!("clawdpet-prop");

const TIMER: usize = 1;
// Windows fires timers on its own 15.6 ms clock and rounds a period up to
// whole steps of it: 15 gives 64 ticks a second where 16 would give 32, and
// 90 gives about 10 while staying under the 0.1 s the brain is fed at most.
const LIVELY_MS: u32 = 15;
const CALM_MS: u32 = 90;
const HIDDEN_MS: u32 = 500;
/// Seconds between looks at the windows and the screen around the pet.
const LOOK_EVERY: f64 = 0.5;
/// A press that moves less than this is a click, not a drag.
const CLICK_SLOP: i32 = 4;
// Not in the parts of the `windows` crate this program uses.
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_NCHITTEST: u32 = 0x0084;
const HTCLIENT: isize = 1;
const HTTRANSPARENT: isize = -1;
const WM_MOUSEACTIVATE: u32 = 0x0021;
const MA_NOACTIVATE: isize = 3;
/// The bits of a mouse message's `wparam` that say a button is down.
const MK_BUTTONS: usize = 0x0001 | 0x0002 | 0x0010;

const NO_LEDGE: Ledge = Ledge {
    left: 0.0,
    right: 0.0,
    y: 0.0,
};

/// A 32-bit picture Windows can show, and its pixels: rows from the top, each
/// pixel 0xAARRGGBB with the colour already multiplied by the alpha. The
/// pixels live as long as the bitmap.
pub(crate) fn dib(dc: Option<HDC>, width: i32, height: i32) -> Option<(HBITMAP, *mut u32)> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: the first row is the top one.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = null_mut();
    let bitmap = unsafe { CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    if bits.is_null() {
        unsafe {
            let _ = DeleteObject(bitmap.into());
        }
        return None;
    }
    Some((bitmap, bits as *mut u32))
}

/// One see-through window and the picture it shows. Windows lets clicks fall
/// through the pixels that are fully transparent.
struct Layer {
    hwnd: HWND,
    dc: HDC,
    bitmap: HBITMAP,
    /// What the drawing context held before our bitmap; put back before the
    /// bitmap is deleted.
    spare: HGDIOBJ,
    bits: *mut u32,
    width: i32,
    height: i32,
    x: i32,
    y: i32,
}

impl Layer {
    fn new(class: PCWSTR, extra: WINDOW_EX_STYLE, instance: HINSTANCE) -> Option<Layer> {
        let style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | extra;
        unsafe {
            let hwnd = CreateWindowExW(
                style,
                class,
                w!("clawdpet"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )
            .ok()?;
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                let _ = DestroyWindow(hwnd);
                return None;
            }
            Some(Layer {
                hwnd,
                dc,
                bitmap: HBITMAP::default(),
                spare: HGDIOBJ::default(),
                bits: null_mut(),
                width: 0,
                height: 0,
                x: 0,
                y: 0,
            })
        }
    }

    /// Replace the picture with an empty one of this size.
    fn resize(&mut self, width: i32, height: i32) {
        self.free_picture();
        if let Some((bitmap, bits)) = dib(Some(self.dc), width, height) {
            self.spare = unsafe { SelectObject(self.dc, bitmap.into()) };
            self.bitmap = bitmap;
            self.bits = bits;
            self.width = width;
            self.height = height;
        }
    }

    fn free_picture(&mut self) {
        if !self.bits.is_null() {
            unsafe {
                SelectObject(self.dc, self.spare);
                let _ = DeleteObject(self.bitmap.into());
            }
            self.bits = null_mut();
            self.width = 0;
            self.height = 0;
        }
    }

    /// Empty if the picture could not be made.
    fn pixels(&mut self) -> &mut [u32] {
        if self.bits.is_null() {
            return &mut [];
        }
        unsafe { slice::from_raw_parts_mut(self.bits, self.width as usize * self.height as usize) }
    }

    /// Put the picture on the screen with its top-left corner at `x`, `y`.
    fn present(&mut self, x: i32, y: i32) {
        if self.bits.is_null() {
            return;
        }
        let position = POINT { x, y };
        let size = SIZE {
            cx: self.width,
            cy: self.height,
        };
        let origin = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            let _ = UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&position),
                Some(&size),
                Some(self.dc),
                Some(&origin),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
        self.x = x;
        self.y = y;
    }

    fn hits_pixel(&self, point: POINT) -> bool {
        if self.bits.is_null() || !unsafe { IsWindowVisible(self.hwnd) }.as_bool() {
            return false;
        }
        let x = i64::from(point.x) - i64::from(self.x);
        let y = i64::from(point.y) - i64::from(self.y);
        if x < 0 || y < 0 || x >= i64::from(self.width) || y >= i64::from(self.height) {
            return false;
        }
        let index = y as usize * self.width as usize + x as usize;
        unsafe { self.bits.add(index).read() >> 24 != 0 }
    }

    fn move_to(&mut self, x: i32, y: i32) {
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        self.x = x;
        self.y = y;
    }

    fn show(&mut self, on: bool) {
        // Explorer can change tool-window visibility when the desktop gains focus.
        // Read the actual state so the next frame restores an externally hidden pet.
        if on != unsafe { IsWindowVisible(self.hwnd) }.as_bool() {
            unsafe {
                let _ = ShowWindow(self.hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
    }

    /// Something (a full-screen app closing, a shell restart) can take the
    /// always-on-top mark away; put it back.
    fn keep_on_top(&self) {
        unsafe {
            if GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0 {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            }
        }
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        self.free_picture();
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// What one reusable prop layer currently shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Drawing {
    Prop(PropKind, u8),
    ChristmasObject(
        PropKind,
        u8,
        sprites::TreeDecor,
        sprites::PresentStyle,
        u8,
        u8,
    ),
}

/// A prop window, used either for a regular toy or one global decoration.
struct PropWindow {
    layer: Layer,
    drawn: Option<Drawing>,
}

#[derive(Clone, Copy)]
struct WindowAnchor {
    hwnd: HWND,
    /// Contact was made at these desktop bounds. Any host movement sheds it.
    rect: Rect,
}

#[derive(Clone, Copy)]
struct UnsteadyHost {
    hwnd: HWND,
    rect: Option<Rect>,
    changed_at: f64,
}

const HOST_SETTLE_TIME: f64 = 0.35;

fn host_key(hwnd: HWND) -> usize {
    hwnd.0 as usize
}

impl WindowAnchor {
    fn detach_if_changed(
        self,
        scene: &mut ChristmasScene,
        id: DecorationId,
        rect: Option<Rect>,
    ) -> bool {
        if rect == Some(self.rect) {
            return false;
        }
        scene.detach_from_window(id, host_key(self.hwnd));
        true
    }
}

impl UnsteadyHost {
    /// Invisible/minimized hosts remain ineligible; repeated movement restarts
    /// the quiet interval rather than letting a falling object stick to them.
    fn update(&mut self, rect: Option<Rect>, now: f64) -> bool {
        if rect.is_none() || rect != self.rect {
            self.rect = rect;
            self.changed_at = now;
        }
        now - self.changed_at < HOST_SETTLE_TIME
    }
}

/// A left button held down on the pet.
struct Press {
    at: POINT,
    /// From the corner of the pet's box to the mouse.
    dx: f32,
    dy: f32,
    dragging: bool,
    petting: bool,
}

/// What the window procedure does after the pet has seen a message.
enum Reply {
    /// Let Windows handle it as usual.
    Default,
    Done,
    /// Open the menu, which can only be done once the pet's state is let go.
    Menu,
}

struct App {
    hwnd: HWND,
    brain: Brain,
    watcher: MusicWatcher,
    system: System,
    tray: Tray,
    /// The message Windows sends when the taskbar has restarted.
    taskbar_created: u32,

    pet: Layer,
    canvas: Canvas,
    drawn: Option<View>,
    /// Windows that render the regular toys.
    props: Vec<PropWindow>,
    /// A single shared scene containing all desktop decorations.
    christmas_scene: ChristmasScene,
    /// Exactly one independently draggable window per global decoration ID.
    christmas_props: HashMap<DecorationId, PropWindow>,
    /// Optional live app-window hosts keyed by stable decoration ID.
    window_anchors: HashMap<DecorationId, WindowAnchor>,
    unsteady_hosts: HashMap<usize, UnsteadyHost>,
    prop_canvas: PropCanvas,
    decoration_throw: Option<ThrowGesture>,
    weather: WeatherOverlay,
    updates: UpdateChecker,
    next_update_notice: f64,
    seasonal_cursor: Option<(f32, f32)>,
    seasonal_throw: Option<ThrowGesture>,
    seasonal_left_down: bool,
    santa: SantaFlight,
    santa_frame: FlightFrame,
    santa_layer: Option<Layer>,

    size: Size,
    /// From `--scale`; the Size menu clears it.
    forced_scale: Option<i32>,
    scale: i32,
    monitor: Rect,
    area: Rect,
    last_position: (f32, f32),
    ledges: [Ledge; MAX_LEDGES],
    ledge_count: usize,

    clock: Instant,
    last_tick: f64,
    next_look: f64,
    timer_ms: u32,
    /// A full-screen app is in front and the pet stays out of its way.
    hidden: bool,
    party: bool,
    beats: Vec<f32>,

    press: Option<Press>,
    hover: Option<POINT>,
    watching_leave: bool,
    menu_open: bool,
    /// The app the open menu's "Always dance to" line is about.
    menu_app: String,
}

fn bounds(area: Rect) -> Bounds {
    Bounds {
        left: area.left as f32,
        right: area.right as f32,
        top: area.top as f32,
        floor: area.bottom as f32,
    }
}

/// Find an edge crossing that should follow the pet onto an adjacent display.
/// A wall-climbing pose deliberately stays on its current vertical boundary:
/// horizontal monitor adjacency is not a reason to move the pet to another screen.
fn monitor_crossing_point(
    monitor: Rect,
    area: Rect,
    current: (f32, f32),
    previous: (f32, f32),
    width: f32,
    height: f32,
    climbing_wall: bool,
) -> Option<POINT> {
    let (x, y) = current;
    let (old_x, old_y) = previous;
    let centre_x = (x + width * 0.5).round() as i32;
    let centre_y = (y + height * 0.5).round() as i32;
    if !climbing_wall && x < old_x && x <= area.left as f32 {
        Some(POINT {
            x: monitor.left.saturating_sub(1),
            y: centre_y,
        })
    } else if !climbing_wall && x > old_x && x + width >= area.right as f32 {
        Some(POINT {
            x: monitor.right.saturating_add(1),
            y: centre_y,
        })
    } else if y < old_y && y <= area.top as f32 {
        Some(POINT {
            x: centre_x,
            y: monitor.top.saturating_sub(1),
        })
    } else if y > old_y && y + height >= area.bottom as f32 {
        Some(POINT {
            x: centre_x,
            y: monitor.bottom.saturating_add(1),
        })
    } else {
        None
    }
}

fn paint_christmas_object(window: &mut PropWindow, object: Decoration) {
    let (width, height) = sprites::christmas_prop_size(object.kind).unwrap();
    let scale = object.scale;
    let width_px = width as i32 * scale;
    let height_px = height as i32 * scale;
    if (window.layer.width, window.layer.height) != (width_px, height_px) {
        window.layer.resize(width_px, height_px);
        window.drawn = None;
    }
    let opacity = object.present_opacity();
    let drawing = Drawing::ChristmasObject(
        object.kind,
        object.frame,
        object.tree,
        object.present_style,
        opacity,
        object.snowman_melt_stage(),
    );
    let (x, y) = (object.x.round() as i32, object.y.round() as i32);
    if window.drawn != Some(drawing) {
        let stride = window.layer.width as usize;
        let pixels = window.layer.pixels();
        pixels.fill(0);
        if object.kind == PropKind::ChristmasPresents {
            let mut canvas = sprites::ChristmasPresentCanvas::new();
            sprites::compose_christmas_present_styled(
                object.frame,
                object.present_style,
                &mut canvas,
            );
            paint_scene_cells(pixels, stride, scale as usize, &canvas.cells, width, height);
        } else {
            let mut canvas = sprites::ChristmasCanvas::new();
            if object.kind == PropKind::ChristmasTree {
                sprites::compose_christmas_tree(object.frame, object.tree, &mut canvas);
            } else if object.kind == PropKind::Snowman {
                sprites::compose_melting_snowman(
                    object.frame,
                    object.snowman_melt_stage(),
                    &mut canvas,
                );
            } else {
                sprites::compose_christmas_prop(object.kind, object.frame, &mut canvas);
            }
            paint_scene_cells(pixels, stride, scale as usize, &canvas.cells, width, height);
        }
        if opacity < 255 {
            for pixel in pixels.iter_mut() {
                let alpha = u32::from(opacity);
                let scale = |channel: u32| channel * alpha / 255;
                let color = *pixel;
                *pixel = (scale((color >> 24) & 0xff) << 24)
                    | (scale((color >> 16) & 0xff) << 16)
                    | (scale((color >> 8) & 0xff) << 8)
                    | scale(color & 0xff);
            }
        }
        window.layer.present(x, y);
        window.drawn = Some(drawing);
    } else if (x, y) != (window.layer.x, window.layer.y) {
        window.layer.move_to(x, y);
    }
}
fn paint_scene_cells<const W: usize, const H: usize>(
    pixels: &mut [u32],
    stride: usize,
    scale: usize,
    cells: &[[u8; W]; H],
    width: usize,
    height: usize,
) {
    let Some(required) = height
        .checked_mul(scale)
        .and_then(|rows| rows.checked_mul(stride))
    else {
        return;
    };
    if scale == 0
        || stride == 0
        || width.checked_mul(scale).is_none_or(|width| width > stride)
        || pixels.len() < required
    {
        return;
    }
    for (row, cells) in cells.iter().take(height).enumerate() {
        for (col, &cell) in cells.iter().take(width).enumerate() {
            if cell == 0 {
                continue;
            }
            let color = shell::pixel(sprites::rgba(cell));
            let x = col * scale;
            let y = row * scale;
            for copy_y in 0..scale {
                let start = (y + copy_y) * stride + x;
                pixels[start..start + scale].fill(color);
            }
        }
    }
}

fn seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1, |time| time.as_nanos() as u64)
}

impl App {
    fn new(options: Options) -> Option<App> {
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
        unsafe {
            let mut class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(pet_proc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: PET_CLASS,
                ..Default::default()
            };
            if RegisterClassExW(&class) == 0 {
                return None;
            }
            class.lpfnWndProc = Some(prop_proc);
            class.hCursor = HCURSOR::default();
            class.lpszClassName = PROP_CLASS;
            // If this fails the prop windows fail too, and props go unseen.
            RegisterClassExW(&class);
        }

        let saved = settings::load();
        let cursor = system::cursor().unwrap_or_default();
        let monitor = system::monitor_at(cursor).unwrap_or_else(|| {
            let area = system::work_area();
            system::Monitor {
                bounds: area,
                work_area: area,
            }
        });
        let scale = options.scale.unwrap_or_else(|| {
            shell::scale_for(
                saved.size,
                system::dpi_at(POINT {
                    x: monitor.bounds.left + (monitor.bounds.right - monitor.bounds.left) / 2,
                    y: monitor.bounds.top + (monitor.bounds.bottom - monitor.bounds.top) / 2,
                }),
            )
        });
        let area = monitor.work_area;
        let pet = Layer::new(PET_CLASS, WINDOW_EX_STYLE(0), instance)?;
        let hwnd = pet.hwnd;

        let mut brain = Brain::new(bounds(area), scale as f32, seed());
        brain.set_hat(saved.hat);
        brain.set_christmas(
            saved.season == crate::seasons::Season::Winter
                || (saved.christmas && saved.season == crate::seasons::Season::Off),
        );
        let initial_position = brain.position();
        let mut watcher = MusicWatcher::system();
        watcher.set_mode(saved.mode);
        for app in &saved.always {
            watcher.set_always(app, true);
        }
        watcher.start();

        let mut props = Vec::new();
        for _ in 0..MAX_PROPS {
            let layer = Layer::new(PROP_CLASS, WS_EX_TRANSPARENT, instance)?;
            props.push(PropWindow { layer, drawn: None });
        }
        let mut christmas_monitors = system::monitors();
        if christmas_monitors.is_empty() {
            christmas_monitors.push(monitor);
        }
        let mut remaining = saved.winter_counts;
        let mut winter_kinds = Vec::new();
        for &kind in &sprites::CHRISTMAS_SET {
            if let Some(index) = shell::winter_kind_index(kind) {
                if remaining[index] > 0 {
                    winter_kinds.push(kind);
                    remaining[index] -= 1;
                }
            }
        }
        for (kind, count) in shell::WINTER_KINDS.into_iter().zip(remaining) {
            winter_kinds.extend(std::iter::repeat_n(kind, count as usize));
        }
        let mut christmas_scene = ChristmasScene::new_with_kinds(
            christmas_monitors
                .into_iter()
                .map(|monitor| ChristmasMonitor {
                    bounds: monitor.bounds,
                    work_area: monitor.work_area,
                    busy: system::screen_is_busy(monitor.bounds),
                })
                .collect(),
            scale,
            seed(),
            &winter_kinds,
        );
        christmas_scene.set_tree_palette(saved.tree_palette);
        let mut weather = WeatherOverlay::new();
        weather.set_season(
            if saved.christmas && saved.season == crate::seasons::Season::Off {
                crate::seasons::Season::Winter
            } else {
                saved.season
            },
        );
        weather.restore_rewards(saved.gift_rewards);

        let mut app = App {
            hwnd,
            brain,
            watcher,
            system: System::new(),
            tray: Tray::new(hwnd, saved.hat || saved.christmas),
            taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            pet,
            canvas: Canvas::new(),
            drawn: None,
            props,
            christmas_props: HashMap::new(),
            window_anchors: HashMap::new(),
            unsteady_hosts: HashMap::new(),
            christmas_scene,
            prop_canvas: PropCanvas {
                cells: [[0; PROP_SIZE]; PROP_SIZE],
            },
            decoration_throw: None,
            weather,
            updates: UpdateChecker::new(),
            next_update_notice: 0.0,
            seasonal_cursor: None,
            seasonal_throw: None,
            seasonal_left_down: false,
            santa: SantaFlight::new(seed()),
            santa_frame: FlightFrame::default(),
            santa_layer: None,
            size: saved.size,
            forced_scale: options.scale,
            scale,
            monitor: monitor.bounds,
            area,
            last_position: initial_position,
            ledges: [NO_LEDGE; MAX_LEDGES],
            ledge_count: 0,
            clock: Instant::now(),
            last_tick: 0.0,
            next_look: 0.0,
            timer_ms: 0,
            hidden: false,
            party: options.party,
            beats: Vec::new(),
            press: None,
            hover: None,
            watching_leave: false,
            menu_open: false,
            menu_app: String::new(),
        };
        app.size_pictures();
        app.refresh_christmas_screens(true);
        Some(app)
    }

    /// Make the pictures fit the current scale.
    fn size_pictures(&mut self) {
        let scale = self.scale;
        self.pet
            .resize(CANVAS_W as i32 * scale, CANVAS_H as i32 * scale);
        self.drawn = None;
        for prop in &mut self.props {
            prop.layer
                .resize(PROP_SIZE as i32 * scale, PROP_SIZE as i32 * scale);
            prop.drawn = None;
        }
    }

    fn ensure_christmas_windows(&mut self) {
        let active: HashSet<_> = self
            .christmas_scene
            .objects()
            .iter()
            .map(|object| object.id)
            .collect();
        self.christmas_props.retain(|id, window| {
            if active.contains(id) {
                true
            } else {
                window.layer.show(false);
                false
            }
        });
        self.window_anchors.retain(|id, _| active.contains(id));
        let Ok(instance) = (unsafe { GetModuleHandleW(None) }) else {
            return;
        };
        for object in self.christmas_scene.objects() {
            if self.christmas_props.contains_key(&object.id) {
                continue;
            }
            if let Some(layer) = Layer::new(PROP_CLASS, WINDOW_EX_STYLE(0), instance.into()) {
                self.christmas_props
                    .insert(object.id, PropWindow { layer, drawn: None });
            }
        }
    }

    fn update_window_anchors(&mut self, supports: &[system::WindowLedge]) {
        let now = self.clock.elapsed().as_secs_f64();
        self.unsteady_hosts.retain(|_, host| {
            system::window_is_alive(host.hwnd) && host.update(system::window_rect(host.hwnd), now)
        });
        let anchors = self.window_anchors.clone();
        for (id, anchor) in anchors {
            let Some(object) = self
                .christmas_scene
                .objects()
                .iter()
                .find(|object| object.id == id)
                .copied()
            else {
                self.window_anchors.remove(&id);
                continue;
            };
            if !self.christmas_scene.is_attached(id) {
                self.window_anchors.remove(&id);
                continue;
            }
            let rect = system::window_rect(anchor.hwnd);
            let key = host_key(anchor.hwnd);
            if anchor.detach_if_changed(&mut self.christmas_scene, id, rect) {
                if system::window_is_alive(anchor.hwnd) {
                    self.unsteady_hosts.insert(
                        key,
                        UnsteadyHost {
                            hwnd: anchor.hwnd,
                            rect,
                            changed_at: now,
                        },
                    );
                }
                self.window_anchors.remove(&id);
                continue;
            }
            let (width, height) = sprites::christmas_prop_size(object.kind).unwrap_or((1, 1));
            let width = width as f32 * object.scale as f32;
            let height = height as f32 * object.scale as f32;
            // Keep the physical desktop coordinate, including a sleigh's slide.
            // Merely losing the exposed edge drops the object; it never hides it.
            let support = supports.iter().find(|support| {
                support.hwnd == anchor.hwnd
                    && support.rect == anchor.rect
                    && object.x >= support.ledge.left - 0.01
                    && object.x + width <= support.ledge.right + 0.01
                    && (object.y + height - support.ledge.y).abs() < 0.5
            });
            if let Some(support) = support {
                self.christmas_scene.set_attached_surface(
                    id,
                    LandingSurface {
                        key,
                        left: support.ledge.left,
                        right: support.ledge.right,
                        y: support.ledge.y,
                    },
                );
            } else {
                self.christmas_scene.detach_from_window(id, key);
                self.window_anchors.remove(&id);
            }
        }
    }

    /// Refresh display geometry without creating or deleting decorations.
    fn refresh_christmas_screens(&mut self, randomize: bool) {
        if self.christmas_scene.dragging().is_some() {
            self.christmas_scene.end_drag();
            self.decoration_throw = None;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        let mut monitors = system::monitors();
        if monitors.is_empty() {
            monitors.push(system::Monitor {
                bounds: self.monitor,
                work_area: self.area,
            });
        }
        let screens = monitors
            .into_iter()
            .map(|monitor| ChristmasMonitor {
                bounds: monitor.bounds,
                work_area: monitor.work_area,
                busy: system::screen_is_busy(monitor.bounds),
            })
            .collect();
        self.christmas_scene.refresh_screens(screens, self.scale);
        if randomize {
            self.christmas_scene.randomize(seed());
        }
        self.ensure_christmas_windows();
        for window in self.christmas_props.values_mut() {
            window.drawn = None;
        }
        self.sync_brain_christmas_screen();
        if !self.brain.christmas() {
            for window in self.christmas_props.values_mut() {
                window.layer.show(false);
            }
        }
    }

    /// Give the behaviour model only the settled objects on its current display.
    fn sync_brain_christmas_screen(&mut self) {
        let targets = if self.brain.christmas() {
            self.christmas_scene.targets(self.monitor)
        } else {
            Vec::new()
        };
        self.brain.set_christmas_targets(&targets);
    }

    fn sync_snow_support(&mut self) {
        self.brain
            .set_snow_profile(self.weather.snow_profile(self.area));
        self.christmas_scene
            .follow_snow(&self.weather.snow_profiles());
        self.sync_brain_christmas_screen();
    }

    fn update_christmas_gravity(&mut self, dt: f32) {
        if self.brain.christmas() {
            let supports = system::window_ledge_surfaces(
                WIDTH as i32 * self.scale,
                HEIGHT as i32 * self.scale,
            );
            self.update_window_anchors(&supports);
            let surfaces: Vec<_> = supports
                .iter()
                .filter(|support| !self.unsteady_hosts.contains_key(&host_key(support.hwnd)))
                .map(|support| LandingSurface {
                    key: host_key(support.hwnd),
                    left: support.ledge.left,
                    right: support.ledge.right,
                    y: support.ledge.y,
                })
                .collect();
            let before = self.christmas_scene.objects().len();
            let snow = self.weather.snow_profiles();
            for landing in self.christmas_scene.tick_with_snow(dt, &surfaces, &snow) {
                let Some(host) = supports
                    .iter()
                    .find(|support| host_key(support.hwnd) == landing.surface)
                else {
                    continue;
                };
                self.window_anchors.insert(
                    landing.id,
                    WindowAnchor {
                        hwnd: host.hwnd,
                        rect: host.rect,
                    },
                );
            }
            if before != self.christmas_scene.objects().len() {
                if self.decoration_throw.is_some() && self.christmas_scene.dragging().is_none() {
                    self.decoration_throw = None;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                self.save();
            }
            self.sync_brain_christmas_screen();
        }
    }

    fn wanted_scale(&self) -> i32 {
        if let Some(scale) = self.forced_scale {
            return scale;
        }
        let centre = POINT {
            x: self.monitor.left + (self.monitor.right - self.monitor.left) / 2,
            y: self.monitor.top + (self.monitor.bottom - self.monitor.top) / 2,
        };
        shell::scale_for(self.size, system::dpi_at(centre))
    }

    /// The brain measures everything in screen pixels, so a pet of another
    /// size is a new pet: it keeps its hat and starts over.
    fn rescale(&mut self, scale: i32) {
        self.drop_press();
        self.scale = scale;
        self.size_pictures();
        let hat = self.brain.hat();
        let christmas = self.brain.christmas();
        self.brain = Brain::new(bounds(self.area), scale as f32, seed());
        self.brain.set_hat(hat);
        self.brain.set_christmas(christmas);
        self.last_position = self.brain.position();
        self.ledge_count = 0;
        self.next_look = 0.0;
        self.refresh_christmas_screens(false);
    }

    fn update_monitor(&mut self, monitor: system::Monitor) {
        if monitor.bounds == self.monitor && monitor.work_area == self.area {
            return;
        }
        self.monitor = monitor.bounds;
        self.area = monitor.work_area;
        self.brain.set_ledges(&[]);
        self.brain.set_bounds(bounds(self.area));
        self.sync_brain_christmas_screen();
        self.last_position = self.brain.position();
        self.ledge_count = 0;
        self.next_look = 0.0;
    }

    /// Follow the display under the pet after a topology or work-area change.
    fn screen_changed(&mut self) {
        let (x, y) = self.brain.position();
        let point = POINT {
            x: (x + WIDTH as f32 * self.scale as f32 * 0.5).round() as i32,
            y: (y + HEIGHT as f32 * self.scale as f32 * 0.5).round() as i32,
        };
        let monitor = system::monitor_at(point).unwrap_or_else(|| {
            let area = system::work_area();
            system::Monitor {
                bounds: area,
                work_area: area,
            }
        });
        self.update_monitor(monitor);
        let scale = self.wanted_scale();
        if scale != self.scale {
            self.rescale(scale);
        }
        self.refresh_christmas_screens(false);
    }

    /// Walk or climb from one physical display to an adjacent one.
    fn follow_monitor_edge(&mut self) {
        let (x, y) = self.brain.position();
        let (old_x, old_y) = self.last_position;
        let (width, height) = (
            WIDTH as f32 * self.scale as f32,
            HEIGHT as f32 * self.scale as f32,
        );
        let point = monitor_crossing_point(
            self.monitor,
            self.area,
            (x, y),
            (old_x, old_y),
            width,
            height,
            self.brain.climbing_wall(),
        );
        if let Some(point) = point {
            if let Some(monitor) = system::monitor_at(point) {
                self.update_monitor(monitor);
                let scale = self.wanted_scale();
                if scale != self.scale {
                    self.rescale(scale);
                }
            }
        }
        self.last_position = self.brain.position();
    }

    fn tick(&mut self) {
        let now = self.clock.elapsed().as_secs_f64();
        let elapsed = (now - self.last_tick).max(0.0) as f32;
        let dt = elapsed.min(0.1);
        let scene_dt = elapsed.min(0.5);
        self.last_tick = now;
        if self.press.as_ref().is_some_and(|press| press.petting)
            && unsafe {
                GetAsyncKeyState(i32::from(VK_CONTROL.0)) >= 0
                    || GetAsyncKeyState(i32::from(VK_LBUTTON.0)) >= 0
            }
        {
            self.lifted();
        }
        if now >= self.next_look {
            self.next_look = now + LOOK_EVERY;
            self.look_around();
        }

        let senses = self.system.senses(now);
        self.beats.clear();
        let heard = self.watcher.poll(now, &mut self.beats);
        self.brain.set_music(self.party || heard.playing);
        if heard.playing {
            self.brain.set_energy(heard.energy);
            if heard.new_song {
                self.brain.new_song();
            }
        }
        for &strength in &self.beats {
            self.brain.beat(strength);
        }
        self.sync_snow_support();
        self.brain.tick(dt, &senses);
        while let Some(event) = self.brain.take_christmas_event() {
            let reward = if event.action == ChristmasAction::OpenPresent {
                self.christmas_scene
                    .objects()
                    .iter()
                    .find(|object| {
                        object.id == event.id
                            && object.kind == PropKind::ChristmasPresents
                            && !object.is_opened()
                    })
                    .map(|object| {
                        let width = sprites::christmas_prop_size(object.kind).unwrap().0 as f32
                            * object.scale as f32;
                        (object.x + width * 0.5, object.y + 1.0)
                    })
            } else {
                None
            };
            self.christmas_scene.apply_event(event);
            if let Some((x, y)) = reward {
                self.weather.open_gift(x, y);
                self.save();
            }
            if event.action == ChristmasAction::Move {
                self.window_anchors.remove(&event.id);
            }
        }
        self.follow_monitor_edge();
        self.update_christmas_gravity(elapsed);

        self.update_seasonal_effects(scene_dt);
        if self.updates.poll() {
            self.next_update_notice = 0.0;
        }
        if !self.hidden
            && !self.menu_open
            && self.updates.newer().is_some()
            && now >= self.next_update_notice
            && self.brain.notify_update()
        {
            self.next_update_notice = now + 3600.0;
        }
        self.show();
        self.retime();
    }

    fn update_seasonal_effects(&mut self, dt: f32) {
        let down = unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) < 0 };
        let left_pressed = down && !self.seasonal_left_down;
        let left_released = !down && self.seasonal_left_down;
        self.seasonal_left_down = down;
        let ctrl_down = unsafe { GetAsyncKeyState(i32::from(VK_CONTROL.0)) < 0 };
        let left_ctrl_down = unsafe { GetAsyncKeyState(i32::from(VK_LCONTROL.0)) < 0 };
        let now = self.clock.elapsed().as_secs_f64();
        let cursor = system::cursor();
        let pointer = cursor.map(|point| {
            let (x, y) = (point.x as f32, point.y as f32);
            let (dx, dy) = self
                .seasonal_cursor
                .map_or((0.0, 0.0), |(old_x, old_y)| (x - old_x, y - old_y));
            self.seasonal_cursor = Some((x, y));
            let gesture = self
                .seasonal_throw
                .get_or_insert_with(|| ThrowGesture::new((x, y), now));
            gesture.sample((x, y), now);
            let throw_velocity = Some(gesture.velocity(now));
            let blocked = self.pet.hits_pixel(point)
                || self.press.is_some()
                || self.decoration_throw.is_some()
                || self.menu_open;
            crate::seasonal::Pointer {
                x,
                y,
                dx,
                dy,
                down,
                left_pressed: left_pressed && !blocked,
                left_released,
                ctrl_down,
                throw_velocity,
                ctrl_click: left_pressed && left_ctrl_down && !blocked && system::desktop_at(point),
            }
        });
        if cursor.is_none() {
            self.seasonal_cursor = None;
            self.seasonal_throw = None;
        }
        let pet = if self.hidden || self.menu_open {
            None
        } else {
            Some(self.brain.seasonal_pet())
        };
        let snow_loads = self.christmas_scene.take_snow_loads();
        let request = self.weather.tick_with_loads(
            dt,
            self.christmas_scene.screens(),
            pointer,
            pet,
            &snow_loads,
        );
        self.sync_snow_support();
        self.weather.place_below(self.pet.hwnd);
        self.brain.request_seasonal(request);
        let available: Vec<_> = self
            .christmas_scene
            .screens()
            .iter()
            .filter(|screen| !screen.busy)
            .map(|screen| screen.work_area)
            .collect();
        let enabled = self.brain.christmas() && !available.is_empty();
        for gift in self.santa.tick(dt, &available, enabled) {
            self.christmas_scene
                .drop_present((gift.x, gift.y), (gift.vx, gift.vy));
        }
        self.show_santa();
    }

    fn show_santa(&mut self) {
        if !self.santa.frame_into(&mut self.santa_frame) {
            if let Some(layer) = &mut self.santa_layer {
                layer.show(false);
            }
            return;
        }
        let frame = &self.santa_frame;
        if self.santa_layer.is_none() {
            if let Ok(instance) = unsafe { GetModuleHandleW(None) } {
                self.santa_layer = Layer::new(PROP_CLASS, WS_EX_TRANSPARENT, instance.into());
            }
        }
        let Some(layer) = &mut self.santa_layer else {
            return;
        };
        if (layer.width, layer.height) != (frame.width as i32, frame.height as i32) {
            layer.resize(frame.width as i32, frame.height as i32);
        }
        if layer.pixels().len() == frame.pixels.len() {
            layer.pixels().copy_from_slice(&frame.pixels);
            layer.present(frame.x, frame.y);
            layer.show(true);
        }
    }

    /// The slow look at the world: is a full-screen app in front, and which
    /// window tops can be stood on.
    fn look_around(&mut self) {
        let screens: Vec<_> = self
            .christmas_scene
            .screens()
            .iter()
            .map(|screen| screen.bounds)
            .collect();
        for screen in screens {
            self.christmas_scene
                .set_busy(screen, system::screen_is_busy(screen));
        }
        self.sync_brain_christmas_screen();
        let busy = system::screen_is_busy(self.monitor);
        if busy != self.hidden {
            self.hidden = busy;
            if busy {
                self.drop_press();
                self.brain.cancel_pat();
                self.pet.show(false);
            }
        }
        if self.hidden {
            return;
        }
        self.pet.keep_on_top();
        for prop in &self.props {
            prop.layer.keep_on_top();
        }
        for prop in self.christmas_props.values() {
            prop.layer.keep_on_top();
        }

        let mut fresh = [NO_LEDGE; MAX_LEDGES];
        let (width, height) = (WIDTH as i32 * self.scale, HEIGHT as i32 * self.scale);
        let count = self.system.ledges(self.area, width, height, &mut fresh);
        if fresh[..count] != self.ledges[..self.ledge_count] {
            self.ledges = fresh;
            self.ledge_count = count;
            self.brain.set_ledges(&self.ledges[..count]);
        }
    }

    /// Bring the windows in line with the brain, touching only what changed.
    fn show(&mut self) {
        self.show_christmas_objects();
        if self.hidden {
            self.pet.show(false);
            for window in &mut self.props {
                window.layer.show(false);
            }
            return;
        }
        let scale = self.scale;
        let (x, y) = self.brain.position();
        let x = x.round() as i32 - PAD_X as i32 * scale;
        let y = y.round() as i32 - PAD_TOP as i32 * scale;
        if self.drawn.as_ref() != Some(self.brain.view()) {
            sprites::compose(self.brain.view(), &mut self.canvas);
            shell::paint_pet(
                &self.canvas,
                self.brain.view(),
                scale as usize,
                self.pet.pixels(),
            );
            self.pet.present(x, y);
            self.drawn = Some(self.brain.view().clone());
        } else if (x, y) != (self.pet.x, self.pet.y) {
            self.pet.move_to(x, y);
        }
        self.pet.show(true);

        let mut window_index = 0;
        for prop in self
            .brain
            .props()
            .iter()
            .filter(|prop| !prop.kind.is_christmas())
        {
            let Some(window) = self.props.get_mut(window_index) else {
                break;
            };
            window_index += 1;
            let prop_width = PROP_SIZE as i32 * scale;
            if (window.layer.width, window.layer.height) != (prop_width, prop_width) {
                window.layer.resize(prop_width, prop_width);
                window.drawn = None;
            }
            let (x, y) = (prop.x.round() as i32, prop.y.round() as i32);
            if window.drawn != Some(Drawing::Prop(prop.kind, prop.frame)) {
                sprites::compose_prop(prop, &mut self.prop_canvas);
                shell::paint(
                    &self.prop_canvas.cells,
                    scale as usize,
                    window.layer.pixels(),
                );
                window.layer.present(x, y);
                window.drawn = Some(Drawing::Prop(prop.kind, prop.frame));
            } else if (x, y) != (window.layer.x, window.layer.y) {
                window.layer.move_to(x, y);
            }
            window.layer.show(true);
        }
        for window in self.props.iter_mut().skip(window_index) {
            window.layer.show(false);
        }
    }

    fn show_christmas_objects(&mut self) {
        if !self.brain.christmas() {
            for window in self.christmas_props.values_mut() {
                window.layer.show(false);
            }
            return;
        }
        self.ensure_christmas_windows();
        let objects = self.christmas_scene.objects().to_vec();
        let screens = self.christmas_scene.screens();
        let dragged = self.christmas_scene.dragging();
        for object in objects {
            let Some(window) = self.christmas_props.get_mut(&object.id) else {
                continue;
            };
            paint_christmas_object(window, object);
            let busy = screens.get(object.screen).is_none_or(|screen| screen.busy);
            window.layer.show(!busy || dragged == Some(object.id));
        }
    }

    fn decoration_window(&self, hwnd: HWND) -> Option<DecorationId> {
        self.christmas_props
            .iter()
            .find_map(|(&id, window)| (window.layer.hwnd == hwnd).then_some(id))
    }

    fn begin_decoration_drag(&mut self, hwnd: HWND) -> bool {
        if !self.brain.christmas() {
            return false;
        }
        let Some(id) = self.decoration_window(hwnd) else {
            return false;
        };
        let Some(cursor) = system::cursor() else {
            return false;
        };
        let started = self
            .christmas_scene
            .begin_drag(id, (cursor.x as f32, cursor.y as f32));
        if started {
            self.decoration_throw = Some(ThrowGesture::new(
                (cursor.x as f32, cursor.y as f32),
                self.clock.elapsed().as_secs_f64(),
            ));
            self.window_anchors.remove(&id);
            self.sync_brain_christmas_screen();
        }
        started
    }

    fn try_attach_decoration(&mut self, cursor: POINT) -> bool {
        let Some(id) = self.christmas_scene.dragging() else {
            return false;
        };
        if !self.christmas_scene.can_attach_to_window(id) {
            return false;
        }
        let Some(object) = self
            .christmas_scene
            .objects()
            .iter()
            .find(|object| object.id == id)
            .copied()
        else {
            return false;
        };
        let (width, height) = sprites::christmas_prop_size(object.kind).unwrap_or((1, 1));
        let width = width as f32 * object.scale as f32;
        let height = height as f32 * object.scale as f32;
        let contact = POINT {
            x: (object.x + width * 0.5).round() as i32,
            y: (object.y + height).round() as i32,
        };
        let min_width = (WIDTH as i32 * self.scale).max(width as i32);
        let headroom = (HEIGHT as i32 * self.scale).max(height as i32);
        let Some((host, point)) = system::window_ledge_at(contact, min_width, headroom)
            .map(|host| (host, contact))
            .or_else(|| {
                system::window_ledge_at(cursor, min_width, headroom).map(|host| (host, cursor))
            })
        else {
            return false;
        };
        let key = host_key(host.hwnd);
        if self.unsteady_hosts.contains_key(&key) {
            return false;
        }
        let x = (point.x as f32 - width * 0.5).clamp(host.ledge.left, host.ledge.right - width);
        let y = host.ledge.y - height;
        let center = POINT {
            x: (x + width * 0.5).round() as i32,
            y: host.ledge.y.round() as i32,
        };
        let Some(monitor) = system::monitor_at(center) else {
            return false;
        };
        let Some(screen) = self
            .christmas_scene
            .screens()
            .iter()
            .position(|screen| screen.bounds == monitor.bounds)
        else {
            return false;
        };
        if !self.christmas_scene.set_attached(id, true) {
            return false;
        }
        self.christmas_scene.set_attached_position(id, screen, x, y);
        self.christmas_scene.set_attached_surface(
            id,
            LandingSurface {
                key,
                left: host.ledge.left,
                right: host.ledge.right,
                y: host.ledge.y,
            },
        );
        self.window_anchors.insert(
            id,
            WindowAnchor {
                hwnd: host.hwnd,
                rect: host.rect,
            },
        );
        true
    }

    fn drag_decoration_to_cursor(&mut self) {
        let Some(cursor) = system::cursor() else {
            return;
        };
        if self.christmas_scene.dragging().is_none() {
            return;
        }
        let point = (cursor.x as f32, cursor.y as f32);
        if let Some(gesture) = &mut self.decoration_throw {
            gesture.sample(point, self.clock.elapsed().as_secs_f64());
        }
        self.christmas_scene.drag_to(point);
        self.sync_brain_christmas_screen();
        self.show_christmas_objects();
    }

    fn end_decoration_drag(&mut self) {
        if self.christmas_scene.dragging().is_none() {
            return;
        }
        let now = self.clock.elapsed().as_secs_f64();
        let cursor = system::cursor();
        if let Some(cursor) = cursor {
            self.christmas_scene
                .drag_to((cursor.x as f32, cursor.y as f32));
            if let Some(gesture) = &mut self.decoration_throw {
                gesture.sample((cursor.x as f32, cursor.y as f32), now);
            }
        }
        let velocity = self
            .decoration_throw
            .take()
            .map_or((0.0, 0.0), |gesture| gesture.velocity(now));
        // A deliberate throw must keep its momentum; slow placement still snaps gently.
        let attached = velocity.0.hypot(velocity.1) < 220.0
            && cursor.is_some_and(|cursor| self.try_attach_decoration(cursor));
        if !attached {
            self.christmas_scene.throw_drag(velocity);
        }
        self.sync_brain_christmas_screen();
        self.show_christmas_objects();
        self.retime();
    }

    fn christmas_is_falling(&self) -> bool {
        self.brain.christmas() && self.christmas_scene.visible_motion()
    }

    /// Tick fast for visible decorations even if the pet's own screen is busy.
    fn retime(&mut self) {
        let wanted =
            if self.christmas_is_falling() || self.weather.active() || self.santa.is_flying() {
                LIVELY_MS
            } else if self.hidden {
                HIDDEN_MS
            } else if self.brain.lively() || self.press.is_some() {
                LIVELY_MS
            } else {
                CALM_MS
            };
        if wanted != self.timer_ms {
            self.timer_ms = wanted;
            unsafe {
                SetTimer(Some(self.hwnd), TIMER, wanted, None);
            }
        }
    }

    fn handle(&mut self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Reply {
        match message {
            WM_TIMER if wparam.0 == TIMER => self.tick(),
            WM_LBUTTONDOWN => self.pressed(wparam.0 & 0x0008 != 0), // MK_CONTROL
            WM_MOUSEMOVE => self.mouse_moved(wparam.0 & MK_BUTTONS != 0),
            WM_LBUTTONUP => self.lifted(),
            // Something else took the mouse away in the middle of a press.
            WM_CAPTURECHANGED => self.press_ended(),
            WM_MOUSELEAVE => {
                self.hover = None;
                self.watching_leave = false;
            }
            WM_RBUTTONUP => return Reply::Menu,
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => {
                self.screen_changed();
                return Reply::Default;
            }
            TRAY_MESSAGE => match lparam.0 as u32 & 0xFFFF {
                WM_LBUTTONUP => {
                    self.brain.do_action("wave");
                    self.retime();
                }
                WM_RBUTTONUP => return Reply::Menu,
                _ => {}
            },
            _ if message == self.taskbar_created && message != 0 => {
                self.tray.add();
                return Reply::Default;
            }
            _ => return Reply::Default,
        }
        Reply::Done
    }

    fn pressed(&mut self, petting: bool) {
        let Some(at) = system::cursor() else {
            return;
        };
        let (x, y) = self.brain.position();
        self.press = Some(Press {
            at,
            dx: at.x as f32 - x,
            dy: at.y as f32 - y,
            dragging: false,
            petting,
        });
        self.hover = None;
        if petting {
            self.brain.start_pat();
        } else {
            self.brain.grab();
        }
        // Keeps the mouse ours while the button is down, even off the pet.
        unsafe {
            SetCapture(self.hwnd);
        }
        self.show();
        self.retime();
    }

    fn mouse_moved(&mut self, button_down: bool) {
        let Some(at) = system::cursor() else {
            return;
        };
        if self.press.as_ref().is_some_and(|press| press.petting) {
            return;
        }
        if self.press.is_some() {
            let drag = {
                let press = self.press.as_mut().unwrap();
                if (at.x - press.at.x).abs() + (at.y - press.at.y).abs() > CLICK_SLOP {
                    press.dragging = true;
                }
                press.dragging.then_some((press.dx, press.dy))
            };
            if let Some((dx, dy)) = drag {
                if let Some(monitor) = system::monitor_at(at) {
                    self.update_monitor(monitor);
                }
                self.brain.drag_to(at.x as f32 - dx, at.y as f32 - dy);
                self.last_position = self.brain.position();
            }
            return;
        }
        if button_down {
            self.hover = None;
            return;
        }
        if let Some(last) = self.hover {
            let distance = ((at.x - last.x) as f32).hypot((at.y - last.y) as f32);
            if distance > 0.0 {
                self.brain.stroke(distance);
                self.retime();
            }
        }
        self.hover = Some(at);
        if !self.watching_leave {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            self.watching_leave = unsafe { TrackMouseEvent(&mut track) }.is_ok();
        }
    }

    fn lifted(&mut self) {
        let Some(press) = self.press.take() else {
            return;
        };
        unsafe {
            let _ = ReleaseCapture();
        }
        if press.petting {
            self.brain.end_pat();
        } else if press.dragging {
            self.brain.release();
        } else {
            self.brain.poke();
        }
        self.retime();
    }

    /// End a press ourselves: the pet is let go.
    fn drop_press(&mut self) {
        if self.press.is_some() {
            self.press_ended();
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }

    /// A press is over without its button-up.
    fn press_ended(&mut self) {
        if let Some(press) = self.press.take() {
            if press.petting {
                self.brain.cancel_pat();
            } else {
                self.brain.release();
            }
            self.retime();
        }
    }

    fn build_menu(&mut self) -> Option<HMENU> {
        if self.menu_open {
            return None;
        }
        self.menu_app.clear();
        self.menu_app.push_str(self.watcher.app());
        let app = self.menu_app.to_lowercase();
        let menu = tray::build(&MenuState {
            status: &self.watcher.status(),
            update_version: self.updates.newer().map(|release| release.version.as_str()),
            app: &self.menu_app,
            always: self.watcher.always().contains(&app),
            hat: self.brain.hat(),
            christmas: self.brain.christmas(),
            winter_counts: self.christmas_scene.decoration_counts(shell::WINTER_KINDS),
            tree_palette: self.christmas_scene.tree_palette(),
            season: self.weather.season(),
            gift_rewards: self.weather.reward_counts(),
            mode: self.watcher.mode(),
            party: self.party,
            size: if self.forced_scale.is_some() {
                None
            } else {
                Some(self.size)
            },
            autostart: system::autostart(),
        })?;
        self.menu_open = true;
        Some(menu)
    }

    fn menu_closed(&mut self, command: Option<Command>) {
        self.menu_open = false;
        let Some(command) = command else {
            return;
        };
        match command {
            Command::Always => {
                let app = self.menu_app.to_lowercase();
                let on = !self.watcher.always().contains(&app);
                self.watcher.set_always(&app, on);
                self.save();
            }
            Command::Hat => {
                let on = !self.brain.hat();
                self.brain.set_hat(on);
                self.tray.set_hat(on || self.brain.christmas());
                self.save();
            }
            Command::Christmas => {
                let christmas = !self.brain.christmas();
                self.brain.set_christmas(christmas);
                if christmas {
                    self.weather.set_season(crate::seasons::Season::Winter);
                } else if self.weather.season() == crate::seasons::Season::Winter {
                    self.weather.set_season(crate::seasons::Season::Off);
                }
                self.brain.cancel_seasonal();
                self.refresh_christmas_screens(christmas);
                self.update_seasonal_effects(0.0);
                self.tray.set_hat(self.brain.view().hat);
                self.save();
                // Menu choices take effect immediately, even during a calm tick.
                self.show();
            }
            Command::Season(season) => {
                self.brain.cancel_seasonal();
                self.weather.set_season(season);
                self.brain
                    .set_christmas(season == crate::seasons::Season::Winter);
                self.refresh_christmas_screens(false);
                self.tray.set_hat(self.brain.view().hat);
                self.update_seasonal_effects(0.0);
                self.show();
                self.save();
            }
            Command::RemoveGiftRewards(kind) => {
                self.weather.remove_rewards(kind);
                self.update_seasonal_effects(0.0);
                self.save();
            }
            Command::Mode(mode) => {
                self.watcher.set_mode(mode);
                self.save();
            }
            Command::Party => self.party = !self.party,
            Command::TreePalette(palette) => {
                self.christmas_scene.set_tree_palette(palette);
                self.show_christmas_objects();
                self.save();
            }
            Command::WinterAdd(kind, amount) => {
                let remaining = shell::MAX_WINTER_DECORATIONS
                    .saturating_sub(self.christmas_scene.objects().len() as u32);
                let amount = amount.min(remaining);
                let mut added = 0;
                for _ in 0..amount {
                    if self.christmas_scene.add_decoration(kind).is_some() {
                        added += 1;
                    } else {
                        break;
                    }
                }
                if added > 0 {
                    if !self.brain.christmas() {
                        self.brain.cancel_seasonal();
                        self.brain.set_christmas(true);
                        self.weather.set_season(crate::seasons::Season::Winter);
                        self.refresh_christmas_screens(true);
                        self.tray.set_hat(self.brain.view().hat);
                    }
                    self.sync_brain_christmas_screen();
                    self.show();
                    self.save();
                }
            }
            Command::WinterRemove(kind, amount) => {
                let mut ids: Vec<_> = self
                    .christmas_scene
                    .objects()
                    .iter()
                    .rev()
                    .filter(|object| object.kind == kind)
                    .map(|object| object.id)
                    .collect();
                if amount != u32::MAX {
                    ids.truncate(amount as usize);
                }
                let mut removed = false;
                for id in ids {
                    if self.christmas_scene.remove_decoration(id) {
                        self.window_anchors.remove(&id);
                        if let Some(mut window) = self.christmas_props.remove(&id) {
                            window.layer.show(false);
                        }
                        removed = true;
                    }
                }
                if removed {
                    self.sync_brain_christmas_screen();
                    self.show();
                    self.save();
                }
            }
            Command::Do(index) => {
                if let Some((_, name)) = Brain::menu_actions().get(index) {
                    self.brain.do_action(name);
                }
            }
            Command::Size(size) => {
                self.size = size;
                self.forced_scale = None;
                self.save();
                let scale = self.wanted_scale();
                if scale != self.scale {
                    self.rescale(scale);
                }
            }
            Command::Autostart => system::set_autostart(!system::autostart()),
            Command::Report => system::open_report(&self.watcher.report()),
            Command::Update => system::open_releases(),
            Command::Quit => unsafe { PostQuitMessage(0) },
        }
        self.retime();
    }

    fn save(&self) {
        settings::save(&Settings {
            hat: self.brain.hat(),
            christmas: self.brain.christmas(),
            mode: self.watcher.mode(),
            always: self.watcher.always().to_vec(),
            size: self.size,
            winter_counts: self
                .christmas_scene
                .saved_decoration_counts(shell::WINTER_KINDS),
            tree_palette: self.christmas_scene.tree_palette(),
            season: self.weather.season(),
            gift_rewards: self.weather.reward_counts(),
        });
    }
}

thread_local! {
    /// Everything the pet is, reached from the window procedure. Windows can
    /// call that procedure again while it is already running (many calls
    /// send messages of their own), so the state is only ever borrowed for
    /// the length of one message, and a message that arrives in the middle
    /// of another is left to Windows.
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app<R>(run: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| {
        let mut app = cell.try_borrow_mut().ok()?;
        app.as_mut().map(run)
    })
}

unsafe extern "system" fn pet_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    match with_app(|app| app.handle(message, wparam, lparam)) {
        Some(Reply::Done) => LRESULT(0),
        Some(Reply::Menu) => {
            // The menu runs its own message loop, in which the pet goes on
            // ticking, so the state must not be borrowed while it is open.
            if let Some(Some(menu)) = with_app(App::build_menu) {
                let command = tray::track(hwnd, menu);
                with_app(|app| app.menu_closed(command));
            }
            LRESULT(0)
        }
        Some(Reply::Default) | None => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Transparent pixels and non-Christmas props let mouse hits pass through.
unsafe extern "system" fn prop_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCHITTEST {
        let decoration =
            with_app(|app| app.brain.christmas() && app.decoration_window(hwnd).is_some())
                .unwrap_or(false);
        return LRESULT(if decoration { HTCLIENT } else { HTTRANSPARENT });
    }
    if message == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE);
    }
    match message {
        WM_LBUTTONDOWN => {
            if with_app(|app| app.begin_decoration_drag(hwnd)).unwrap_or(false) {
                unsafe { SetCapture(hwnd) };
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            with_app(App::drag_decoration_to_cursor);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            with_app(App::end_decoration_drag);
            unsafe {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            with_app(App::end_decoration_drag);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Run the pet until the user quits.
pub fn run(options: Options) {
    unsafe {
        // Without this Windows would stretch the pet into a blur on screens
        // zoomed above 100%.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let Some(app) = App::new(options) else {
        return;
    };
    APP.with(|cell| cell.replace(Some(app)));
    // The first tick shows the pet and starts the timer.
    with_app(App::tick);

    unsafe {
        let mut message = MSG::default();
        // 0 is "quit", -1 an error; both end the loop.
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }

    // Taken out before it is dropped: closing the windows sends messages.
    if let Some(mut app) = APP.with(|cell| cell.take()) {
        app.watcher.stop();
    }
}

#[cfg(test)]
mod anchor_tests {
    use super::*;

    const HOST: Rect = Rect {
        left: 200,
        top: 400,
        right: 1200,
        bottom: 1000,
    };

    #[test]
    fn moving_resizing_or_losing_a_host_sheds_in_place_instead_of_hiding_or_following() {
        for current in [
            Some(Rect {
                left: 240,
                right: 1240,
                ..HOST
            }),
            Some(Rect {
                top: 450,
                bottom: 1050,
                ..HOST
            }),
            Some(Rect {
                right: 1250,
                ..HOST
            }),
            None,
        ] {
            let area = Rect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            };
            let mut scene = ChristmasScene::new_with_kinds(
                vec![ChristmasMonitor {
                    bounds: area,
                    work_area: area,
                    busy: false,
                }],
                4,
                1,
                &[PropKind::ChristmasSleigh],
            );
            assert!(scene.set_attached(0, true));
            scene.set_attached_position(0, 0, 350.5, 300.25);
            let before = scene.objects()[0];
            let anchor = WindowAnchor {
                hwnd: HWND::default(),
                rect: HOST,
            };
            assert!(!anchor.detach_if_changed(&mut scene, 0, Some(HOST)));
            assert!(scene.is_attached(0));
            assert!(anchor.detach_if_changed(&mut scene, 0, current));
            assert!(!scene.is_attached(0));
            assert_eq!(
                (scene.objects()[0].x, scene.objects()[0].y),
                (before.x, before.y)
            );
            assert_eq!(scene.objects()[0].id, before.id);
            scene.tick(0.05);
            assert!(scene.objects()[0].y > before.y);
            assert!(
                scene.visible_motion(),
                "shed object must keep the active render timer"
            );
        }
    }

    #[test]
    fn a_moving_or_invisible_host_cannot_catch_objects_until_it_has_settled() {
        let mut host = UnsteadyHost {
            hwnd: HWND::default(),
            rect: Some(HOST),
            changed_at: 0.0,
        };
        assert!(host.update(Some(HOST), 0.30));
        let moved = Rect {
            left: 220,
            right: 1220,
            ..HOST
        };
        assert!(host.update(Some(moved), 0.31));
        assert!(
            host.update(Some(moved), 0.60),
            "movement restarts the quiet interval"
        );
        assert!(!host.update(Some(moved), 0.67));
        assert!(host.update(None, 2.0));
        assert!(
            host.update(None, 10.0),
            "a minimized/hidden host stays ineligible"
        );
        assert!(host.update(Some(moved), 10.1));
        assert!(host.update(Some(moved), 10.4));
        assert!(!host.update(Some(moved), 10.46));
    }
}

#[cfg(test)]
mod monitor_climb_transition_tests {
    use super::*;

    const LEFT_DISPLAY: Rect = Rect {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1080,
    };
    const RIGHT_DISPLAY: Rect = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    #[test]
    fn wall_climbing_at_a_shared_vertical_edge_does_not_switch_displays() {
        // The one-pixel probe would find the neighbouring monitor here. On a
        // wall, that probe represents a shared climbing surface, not a crossing.
        assert_eq!(
            monitor_crossing_point(
                RIGHT_DISPLAY,
                RIGHT_DISPLAY,
                (0.0, 360.0),
                (4.0, 360.0),
                96.0,
                120.0,
                true,
            ),
            None,
            "climbing down the shared left boundary stays on the right display"
        );
        assert_eq!(
            monitor_crossing_point(
                LEFT_DISPLAY,
                LEFT_DISPLAY,
                (-96.0, 360.0),
                (-100.0, 360.0),
                96.0,
                120.0,
                true,
            ),
            None,
            "climbing the shared right boundary stays on the left display"
        );
    }

    #[test]
    fn ordinary_left_and_right_edge_walks_still_select_the_adjacent_display() {
        assert_eq!(
            monitor_crossing_point(
                RIGHT_DISPLAY,
                RIGHT_DISPLAY,
                (0.0, 360.0),
                (4.0, 360.0),
                96.0,
                120.0,
                false,
            ),
            Some(POINT { x: -1, y: 420 }),
        );
        assert_eq!(
            monitor_crossing_point(
                LEFT_DISPLAY,
                LEFT_DISPLAY,
                (-96.0, 360.0),
                (-100.0, 360.0),
                96.0,
                120.0,
                false,
            ),
            Some(POINT { x: 1, y: 420 }),
        );
    }

    #[test]
    fn vertical_monitor_crossing_remains_available_during_wall_climbing() {
        assert_eq!(
            monitor_crossing_point(
                RIGHT_DISPLAY,
                RIGHT_DISPLAY,
                (0.0, 0.0),
                (0.0, 3.0),
                96.0,
                120.0,
                true,
            ),
            Some(POINT { x: 48, y: -1 }),
            "a monitor directly above can still be reached while climbing"
        );
    }
}

#[cfg(test)]
mod visibility_tests {
    use super::*;

    #[test]
    fn only_visible_opaque_pixels_block_seasonal_clicks() {
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.unwrap().into();
        let mut layer = Layer::new(w!("STATIC"), WINDOW_EX_STYLE(0), instance).unwrap();
        layer.resize(4, 4);
        layer.pixels().fill(0);
        layer.pixels()[5] = 0xff_ff_ff_ff;
        layer.present(-100, -50);
        layer.show(true);
        assert!(layer.hits_pixel(POINT { x: -99, y: -49 }));
        assert!(!layer.hits_pixel(POINT { x: -100, y: -50 }));
        assert!(!layer.hits_pixel(POINT { x: -96, y: -49 }));
        layer.show(false);
        assert!(!layer.hits_pixel(POINT { x: -99, y: -49 }));
    }

    #[test]
    fn desktop_snowman_redraws_when_only_its_melt_stage_changes() {
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.unwrap().into();
        let layer = Layer::new(w!("STATIC"), WINDOW_EX_STYLE(0), instance).unwrap();
        let mut window = PropWindow { layer, drawn: None };
        let area = Rect {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        };
        let mut scene = ChristmasScene::new_with_kinds(
            vec![ChristmasMonitor {
                bounds: area,
                work_area: area,
                busy: false,
            }],
            2,
            1,
            &[PropKind::Snowman],
        );
        paint_christmas_object(&mut window, scene.objects()[0]);
        let initial = window.layer.pixels().to_vec();
        let initial_drawing = window.drawn;
        scene.advance_lifetimes(150.0);
        paint_christmas_object(&mut window, scene.objects()[0]);
        assert!(window.drawn != initial_drawing);
        assert_ne!(window.layer.pixels(), initial.as_slice());
        assert!(
            window.layer.pixels().iter().filter(|&&p| p != 0).count()
                < initial.iter().filter(|&&p| p != 0).count()
        );
    }

    #[test]
    fn decoration_paint_leaves_failed_or_short_picture_buffers_alone() {
        let cells = [[sprites::WHITE; 2]; 2];
        paint_scene_cells(&mut [], 0, 2, &cells, 2, 2);
        let mut short = [123; 3];
        paint_scene_cells(&mut short, 4, 2, &cells, 2, 2);
        assert_eq!(short, [123; 3]);
    }

    #[test]
    fn layers_recover_when_the_desktop_changes_their_visibility() {
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.unwrap().into();
        for extra in [WINDOW_EX_STYLE(0), WS_EX_TRANSPARENT] {
            let mut layer = Layer::new(w!("STATIC"), extra, instance).unwrap();
            layer.show(true);
            assert!(unsafe { IsWindowVisible(layer.hwnd) }.as_bool());

            // Explorer can hide a tool window when the desktop is activated.
            unsafe {
                let _ = ShowWindow(layer.hwnd, SW_HIDE);
            }
            assert!(!unsafe { IsWindowVisible(layer.hwnd) }.as_bool());
            layer.show(true);
            assert!(
                unsafe { IsWindowVisible(layer.hwnd) }.as_bool(),
                "the next frame must restore the window"
            );

            layer.show(false);
            unsafe {
                let _ = ShowWindow(layer.hwnd, SW_SHOWNOACTIVATE);
            }
            layer.show(false);
            assert!(
                !unsafe { IsWindowVisible(layer.hwnd) }.as_bool(),
                "fullscreen hiding must still work after an external show"
            );
        }
    }
}

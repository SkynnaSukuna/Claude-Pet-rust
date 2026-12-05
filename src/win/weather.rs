//! Native, click-through monitor overlays for seasonal weather particles.
//!
//! Each monitor gets at most one layered window and one top-down DIB. The
//! simulation itself lives in crate::seasons and does not depend on Win32.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use std::slice;
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{
    GetLastError, COLORREF, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT,
    SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongW, IsWindowVisible,
    RegisterClassExW, SetWindowPos, ShowWindow, UpdateLayeredWindow, GWL_EXSTYLE, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::seasonal::material::{draw_loose_material, material_color};
use crate::seasonal::{
    draw_snow_mound, snow_mound_height, Canvas, Cleaner, Input, Pet, PetRequest, Pointer, Scene,
    SnowLoad, SnowProfile,
};
use crate::seasons::{LandingSurface, Particle, ParticleKind, Season, Weather};
use crate::shell::Rect;

use super::system;

const CLASS_NAME: windows::core::PCWSTR = w!("clawdpet-weather-overlay");
const WM_NCHITTEST_VALUE: u32 = 0x0084;
const WM_MOUSEACTIVATE_VALUE: u32 = 0x0021;
const HTTRANSPARENT_VALUE: isize = -1;
const MA_NOACTIVATE_VALUE: isize = 3;
const MAX_SCREEN_WIDTH: i64 = 16_384;
const MAX_SCREEN_HEIGHT: i64 = 16_384;
const MAX_SCREEN_PIXELS: u64 = 16_000_000;
const MAX_TOTAL_PIXELS: u64 = 64_000_000;
const MAX_SCREENS: usize = 32;
const MAX_FRAME_RATE: Duration = Duration::from_millis(33);

/// A click-through, non-activating particle overlay, independently rendered
/// across the monitor rectangles supplied to tick.
pub struct WeatherOverlay {
    season: Season,
    screens: Vec<ScreenWeather>,
    last_frame: Option<Instant>,
    active: bool,
    drag_screen: Option<Rect>,
    carried_snow: Option<CarriedSnow>,
    gift_rewards: [u32; 4],
    cleaner: Cleaner,
    cleaner_route: Vec<Rect>,
}

impl WeatherOverlay {
    /// Construct an off overlay without creating any native windows.
    pub fn new() -> Self {
        Self {
            season: Season::Off,
            screens: Vec::new(),
            last_frame: None,
            active: false,
            drag_screen: None,
            carried_snow: None,
            gift_rewards: [0; 4],
            cleaner: Cleaner::new(180.0),
            cleaner_route: Vec::new(),
        }
    }

    pub fn set_season(&mut self, season: Season) {
        if self.season == season {
            return;
        }
        self.season = season;
        self.carried_snow = None;
        self.drag_screen = None;
        self.cleaner = Cleaner::new(180.0);
        self.cleaner_route.clear();
        self.last_frame = None;
        if season == Season::Off {
            // Dropping each screen also destroys its native window and GDI
            // resources, so Off immediately frees all overlay resources.
            self.screens.clear();
            self.last_frame = None;
            self.active = false;
            return;
        }
        for screen in &mut self.screens {
            screen.weather.set_season(season);
            screen.scene.set_season(season);
        }
    }

    pub fn season(&self) -> Season {
        self.season
    }

    /// Desktop-coordinate profiles are sampled by pet and decoration physics
    /// before advancing, then refreshed once all contacts have been applied.
    pub fn snow_profiles(&self) -> Vec<SnowProfile> {
        if self.season != Season::Winter {
            return Vec::new();
        }
        self.screens
            .iter()
            .filter_map(|screen| {
                screen.scene.field.profile(
                    screen.rect.left as f32,
                    screen.rect.top as f32 + screen.floor,
                )
            })
            .collect()
    }

    pub fn snow_profile(&self, area: Rect) -> Option<SnowProfile> {
        if self.season != Season::Winter {
            return None;
        }
        let screen = self.screens.iter().find(|screen| screen.rect == area)?;
        screen.scene.field.profile(
            screen.rect.left as f32,
            screen.rect.top as f32 + screen.floor,
        )
    }

    fn press_snow(&mut self, loads: &[SnowLoad]) {
        if self.season != Season::Winter {
            return;
        }
        for load in loads.iter().filter(|load| {
            [load.x, load.y, load.width, load.fraction]
                .iter()
                .all(|v| v.is_finite())
                && load.width > 0.0
                && load.fraction > 0.0
        }) {
            if let Some(screen) = self.screens.iter_mut().find(|screen| {
                if screen.busy
                    || load.x < screen.rect.left as f32
                    || load.x >= screen.rect.right as f32
                {
                    return false;
                }
                let surface = screen.rect.top as f32 + screen.floor
                    - screen
                        .scene
                        .field
                        .height_at(load.x - screen.rect.left as f32);
                (load.y - surface).abs() <= 12.0
            }) {
                screen.scene.field.press(
                    load.x - screen.rect.left as f32,
                    load.width * 0.34,
                    load.fraction,
                );
            }
        }
    }

    /// Synchronize monitor state, advance each local simulation, and present
    /// no more than 30 frames per second. A true busy flag suppresses and
    /// releases that monitor's native overlay while preserving its simulation.
    pub fn tick(
        &mut self,
        dt: f32,
        screens: &[crate::christmas::Screen],
        pointer: Option<Pointer>,
        pet: Option<Pet>,
    ) -> Option<PetRequest> {
        self.tick_with_loads(dt, screens, pointer, pet, &[])
    }

    pub fn tick_with_loads(
        &mut self,
        dt: f32,
        screens: &[crate::christmas::Screen],
        pointer: Option<Pointer>,
        pet: Option<Pet>,
        loads: &[SnowLoad],
    ) -> Option<PetRequest> {
        if self.season == Season::Off {
            self.screens.clear();
            self.last_frame = None;
            self.active = false;
            return None;
        }
        self.synchronize_screens(screens);
        if self
            .drag_screen
            .is_some_and(|rect| !self.screens.iter().any(|screen| screen.rect == rect))
        {
            self.drag_screen = None;
        }
        let handled_snow = self.update_snow_carry(pointer);
        let pointer = pointer.filter(|_| !handled_snow);
        let exposed_window_surfaces = system::window_ledge_surfaces(8, 0);
        let mut request = None;
        for screen in &mut self.screens {
            if screen.busy {
                screen.scene.cancel_easter();
                continue;
            }
            let (width, _) = screen.dimensions;
            let floor = screen.floor;
            let renderable = screen.layer.as_ref().is_some_and(|layer| layer.visible);
            let local_pointer = pointer
                .filter(|_| renderable)
                .filter(|p| pointer_crosses_screen(screen.rect, *p))
                .map(|mut p| {
                    if !inside(screen.rect, p.x, p.y) {
                        p.left_pressed = false;
                        p.ctrl_click = false;
                    }
                    p.x -= screen.rect.left as f32;
                    p.y -= screen.rect.top as f32;
                    p
                });
            let owns_pet = pet.is_some_and(|p| inside(screen.rect, p.x, p.y - 1.0));
            let local_pet = pet
                .filter(|_| renderable)
                .filter(|p| {
                    p.x + p.width * 0.5 >= screen.rect.left as f32
                        && p.x - p.width * 0.5 < screen.rect.right as f32
                        && p.y >= screen.rect.top as f32
                        && p.y - p.height < screen.rect.bottom as f32
                })
                .map(|mut p| {
                    p.x -= screen.rect.left as f32;
                    p.y -= screen.rect.top as f32;
                    p.available &= owns_pet;
                    p
                });
            if self.drag_screen == Some(screen.rect)
                && pointer.is_some_and(|pointer| pointer.left_released || !pointer.down)
            {
                screen.scene.end_winter_drag();
                self.drag_screen = None;
            }
            if self.season == Season::Winter
                && self.drag_screen.is_none()
                && pointer.is_some_and(|pointer| pointer.left_pressed && !pointer.ctrl_down)
            {
                if let Some(pointer) = local_pointer.filter(|p| p.left_pressed) {
                    if screen.scene.begin_winter_drag(pointer.x, pointer.y) {
                        self.drag_screen = Some(screen.rect);
                    }
                }
            }
            if self.drag_screen == Some(screen.rect) {
                if let Some(pointer) = pointer {
                    screen.scene.winter_drag_to(
                        pointer.x - screen.rect.left as f32,
                        pointer.y - screen.rect.top as f32,
                    );
                }
            }
            let window_surfaces: Vec<LandingSurface> = exposed_window_surfaces
                .iter()
                .filter_map(|surface| {
                    let left = (surface.ledge.left - screen.rect.left as f32).max(0.0);
                    let right = (surface.ledge.right - screen.rect.left as f32).min(width as f32);
                    let y = surface.ledge.y - screen.rect.top as f32;
                    if right - left < 8.0 || y < 0.0 || y >= screen.dimensions.1 as f32 {
                        return None;
                    }
                    Some(LandingSurface {
                        key: surface.hwnd.0 as usize,
                        host_left: surface.rect.left as f32 - screen.rect.left as f32,
                        host_top: surface.rect.top as f32 - screen.rect.top as f32,
                        left,
                        right,
                        y,
                    })
                })
                .collect();
            screen.scene.field.resize(width as f32, floor);
            screen.weather.tick_with_field(
                dt,
                width,
                floor.max(1.0) as u32,
                &window_surfaces,
                &screen.scene.field,
            );
            screen.weather.interact(local_pointer, local_pet, dt);
            for landing in screen.weather.landing_amounts() {
                screen.scene.field.deposit(landing.x, landing.amount);
            }
            if let Some(mut local_request) = screen.scene.tick(
                dt,
                Input {
                    width: width as f32,
                    height: screen.dimensions.1 as f32,
                    floor,
                    pointer: local_pointer,
                    pet: local_pet,
                },
            ) {
                if owns_pet && local_pet.is_some() {
                    local_request.x += screen.rect.left as f32;
                    local_request.y += screen.rect.top as f32;
                    request = Some(local_request);
                }
            }
        }
        self.transfer_airborne_snow();
        self.tick_cleaner(dt);
        for screen in &mut self.screens {
            if screen.busy || !screen.layer.as_ref().is_some_and(|layer| layer.visible) {
                continue;
            }
            if let Some(offset) = route_offset(&self.cleaner_route, screen.rect) {
                let local_x = self.cleaner.x - offset;
                if let Some(mut caught) = screen.scene.cleaner_encounter(&mut self.cleaner, local_x)
                {
                    caught.x += screen.rect.left as f32;
                    caught.y += screen.rect.top as f32;
                    request = Some(caught);
                }
            }
        }
        self.press_snow(loads);
        let now = Instant::now();
        let due = self
            .last_frame
            .is_none_or(|last| now.saturating_duration_since(last) >= MAX_FRAME_RATE);
        if due {
            for screen in &mut self.screens {
                if screen.busy || screen.layer.is_none() {
                    continue;
                }
                let layer = screen.layer.as_mut().unwrap();
                layer.clear();
                let stride = layer.width as usize;
                screen.scene.draw(layer.pixels(), stride);
                draw_weather(layer.pixels(), stride, &screen.weather);
                if let Some(snow) = self.carried_snow {
                    draw_snow_mound(
                        &mut Canvas {
                            pixels: layer.pixels(),
                            stride,
                        },
                        snow.x - screen.rect.left as f32,
                        snow.y - screen.rect.top as f32 + 12.0,
                        snow.amount,
                    );
                }
                if let Some(offset) = route_offset(&self.cleaner_route, screen.rect) {
                    self.cleaner.draw_at(
                        &mut Canvas {
                            pixels: layer.pixels(),
                            stride,
                        },
                        self.cleaner.x - offset,
                        screen.floor,
                        self.season,
                    );
                }
                if layer.present(screen.rect.left, screen.rect.top) {
                    layer.show(true);
                } else {
                    layer.show(false);
                    screen.layer = None;
                }
            }
            self.last_frame = Some(now);
        }
        self.active = self
            .screens
            .iter()
            .any(|screen| !screen.busy && screen.layer.as_ref().is_some_and(|layer| layer.visible));
        request
    }

    /// The hand carries material in desktop coordinates, so crossing a monitor
    /// boundary or gap never clamps it to the screen where it was picked up.
    fn update_snow_carry(&mut self, pointer: Option<Pointer>) -> bool {
        if self.season != Season::Winter {
            return false;
        }
        if let Some(mut snow) = self.carried_snow {
            if let Some(pointer) = pointer.filter(|p| p.x.is_finite() && p.y.is_finite()) {
                snow.x = pointer.x;
                snow.y = pointer.y;
                self.carried_snow = Some(snow);
                if pointer.down && !pointer.left_released {
                    return true;
                }
            }
            self.drop_carried_snow();
            return true;
        }
        let Some(pointer) = pointer.filter(|p| p.left_pressed && p.down && !p.ctrl_down) else {
            return false;
        };
        if self.drag_screen.is_some() {
            return false;
        }
        let Some(index) = self.screens.iter().position(|screen| {
            !screen.busy
                && screen.layer.as_ref().is_some_and(|layer| layer.visible)
                && inside(screen.rect, pointer.x, pointer.y)
        }) else {
            return false;
        };
        self.begin_snow_carry(index, pointer.x, pointer.y)
    }

    fn begin_snow_carry(&mut self, index: usize, x: f32, y: f32) -> bool {
        let Some(screen) = self.screens.get_mut(index) else {
            return false;
        };
        let local_x = x - screen.rect.left as f32;
        let local_y = y - screen.rect.top as f32;
        if screen.scene.winter_hit_test(local_x, local_y) {
            return false;
        }
        let amount = screen.scene.field.take_near(local_x, local_y, 28.0)
            + screen.weather.take_window_snow(local_x, local_y, 28.0);
        if amount <= 0.0 {
            return false;
        }
        self.carried_snow = Some(CarriedSnow {
            source: screen.rect,
            source_x: local_x,
            source_y: local_y,
            x,
            y,
            amount,
        });
        true
    }

    fn drop_carried_snow(&mut self) {
        let Some(snow) = self.carried_snow else {
            return;
        };
        let destination = self
            .screens
            .iter()
            .position(|screen| !screen.busy && inside(screen.rect, snow.x, snow.y));
        let fallback = self
            .screens
            .iter()
            .position(|screen| screen.rect == snow.source)
            .or_else(|| (!self.screens.is_empty()).then_some(0));
        let Some(index) = destination.or(fallback) else {
            // A temporarily absent monitor list must not destroy material.
            return;
        };
        let screen = &mut self.screens[index];
        if destination.is_some() {
            screen.weather.drop_snow(
                snow.x - screen.rect.left as f32,
                snow.y - screen.rect.top as f32,
                snow.amount,
            );
        } else {
            // Busy/removed target or missing cursor: return it conservatively.
            screen
                .weather
                .drop_snow(snow.source_x, snow.source_y, snow.amount);
        }
        self.carried_snow = None;
    }

    fn transfer_airborne_snow(&mut self) {
        if self.season != Season::Winter {
            return;
        }
        let mut outgoing = Vec::new();
        for (source, screen) in self.screens.iter_mut().enumerate() {
            if screen.busy {
                continue;
            }
            outgoing.extend(
                screen
                    .scene
                    .take_crossing_snow()
                    .into_iter()
                    .map(|snow| (source, snow)),
            );
            outgoing.extend(
                screen
                    .weather
                    .take_crossing_snow()
                    .into_iter()
                    .map(|snow| (source, snow)),
            );
        }
        for (source, mut snow) in outgoing {
            let origin = self.screens[source].rect;
            let desktop_x = origin.left as f32 + snow.x;
            let desktop_y = origin.top as f32 + snow.y;
            let destination = self
                .screens
                .iter()
                .position(|screen| !screen.busy && inside(screen.rect, desktop_x, desktop_y));
            let index = destination.unwrap_or(source);
            let screen = &mut self.screens[index];
            if destination.is_some() {
                snow.x = desktop_x - screen.rect.left as f32;
                snow.y = desktop_y - screen.rect.top as f32;
            } else {
                // A desktop's actual outer edge remains a wall. An unavailable
                // display must never silently consume its neighbour's snow.
                snow.x = snow
                    .x
                    .clamp(0.0, (screen.dimensions.0 as f32 - 0.01).max(0.0));
                snow.vx = if snow.x <= 0.0 {
                    snow.vx.abs() * 0.25
                } else {
                    -snow.vx.abs() * 0.25
                };
            }
            screen.weather.receive_snow(snow);
        }
    }

    /// Keep opaque snow and toy art behind the pet's window.
    pub fn place_below(&self, pet: HWND) {
        for screen in &self.screens {
            if let Some(layer) = &screen.layer {
                if layer.visible {
                    unsafe {
                        let _ = SetWindowPos(
                            layer.hwnd,
                            Some(pet),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                        );
                    }
                }
            }
        }
    }

    pub fn reward_counts(&self) -> [u32; 4] {
        self.gift_rewards
    }

    pub fn restore_rewards(&mut self, counts: [u32; 4]) {
        let mut remaining = 12;
        self.gift_rewards = counts.map(|count| {
            let keep = count.min(remaining);
            remaining -= keep;
            keep
        });
        for screen in &mut self.screens {
            screen.scene.clear_rewards();
        }
        if let Some(screen) = self.screens.first_mut() {
            screen.scene.restore_rewards(self.gift_rewards);
        }
    }

    pub fn remove_rewards(&mut self, kind: Option<usize>) {
        let mut counts = self.gift_rewards;
        if let Some(index) = kind {
            if let Some(count) = counts.get_mut(index) {
                *count = 0;
            }
        } else {
            counts = [0; 4];
        }
        self.restore_rewards(counts);
        self.last_frame = None;
    }

    /// Called only on the closed-to-open transition of a real desktop present.
    pub fn open_gift(&mut self, x: f32, y: f32) {
        if self.gift_rewards.iter().sum::<u32>() >= 12 {
            return;
        }
        if let Some(screen) = self
            .screens
            .iter_mut()
            .find(|screen| inside(screen.rect, x, y))
        {
            screen
                .scene
                .open_gift(x - screen.rect.left as f32, screen.floor);
            self.gift_rewards = self.screens.iter().fold([0; 4], |mut counts, screen| {
                for (total, count) in counts.iter_mut().zip(screen.scene.reward_counts()) {
                    *total += count;
                }
                counts
            });
            self.last_frame = None;
        }
    }

    /// True when at least one non-busy monitor currently has a visible overlay.
    pub fn active(&self) -> bool {
        self.active
    }

    fn tick_cleaner(&mut self, dt: f32) {
        let mut route: Vec<Rect> = self.screens.iter().map(|screen| screen.rect).collect();
        route.sort_by_key(|rect| (rect.left, rect.top, rect.right, rect.bottom));
        if route != self.cleaner_route {
            // Preserve the current vehicle and its load when monitor topology
            // changes. Surviving screens keep the same local vehicle position;
            // a newly added screen behind it is visited on the next pass.
            let mut old_offset = 0.0;
            let mut position = None;
            for &rect in &self.cleaner_route {
                let width = (rect.right - rect.left) as f32;
                if self.cleaner.x >= old_offset && self.cleaner.x < old_offset + width {
                    position = route_offset(&route, rect)
                        .map(|offset| offset + self.cleaner.x - old_offset);
                    break;
                }
                old_offset += width;
            }
            if let Some(position) = position {
                self.cleaner.x = position;
            }
            self.cleaner_route = route;
        }
        let width: f32 = self
            .cleaner_route
            .iter()
            .map(|rect| (rect.right - rect.left) as f32)
            .sum();
        let Some((left, right)) = self.cleaner.advance(dt, 0.0, width, 180.0) else {
            return;
        };
        for screen in &mut self.screens {
            let Some(offset) = route_offset(&self.cleaner_route, screen.rect) else {
                continue;
            };
            let local_left = left - offset;
            let local_right = right - offset;
            if local_right >= 0.0 && local_left <= screen.dimensions.0 as f32 {
                let material = screen.scene.sweep_material(local_left, local_right);
                self.cleaner.collect(material);
            }
        }
    }

    fn synchronize_screens(&mut self, requested: &[crate::christmas::Screen]) {
        let mut old = std::mem::take(&mut self.screens);
        let mut synced = Vec::with_capacity(requested.len().min(MAX_SCREENS));
        let mut total_pixels = 0_u64;

        for monitor in requested.iter().copied() {
            let rect = monitor.work_area;
            let busy = monitor.busy;
            if synced.len() >= MAX_SCREENS
                || synced
                    .iter()
                    .any(|screen: &ScreenWeather| screen.rect == rect)
            {
                continue;
            }
            let Some((width, height, pixels)) = checked_dimensions(rect) else {
                continue;
            };

            let prior = old
                .iter()
                .position(|screen| screen.rect == rect)
                .map(|index| old.remove(index));
            let mut screen = prior.unwrap_or_else(|| ScreenWeather::new(rect, self.season));
            screen.rect = rect;
            screen.busy = busy;
            screen.dimensions = (width, height);
            screen.weather.set_season(self.season);
            screen.scene.set_season(self.season);
            screen.floor =
                (monitor.work_area.bottom as f32 - rect.top as f32).clamp(1.0, height as f32);

            let may_render = !busy && total_pixels.saturating_add(pixels) <= MAX_TOTAL_PIXELS;
            if !busy && may_render {
                total_pixels = total_pixels.saturating_add(pixels);
            }
            if !may_render {
                screen.layer = None;
            } else if screen
                .layer
                .as_ref()
                .is_none_or(|layer| (layer.width as u32, layer.height as u32) != (width, height))
            {
                screen.layer = ScreenLayer::new(rect, width, height);
            }

            synced.push(screen);
        }
        // Refund snow borrowed from the shared vehicle before a removed or
        // resized monitor drops its scene, field and native window.
        for screen in &mut old {
            screen.scene.easter.return_to_cleaner(&mut self.cleaner);
        }
        self.screens = synced;
        let present = self.screens.iter().fold([0_u32; 4], |mut counts, screen| {
            for (total, count) in counts.iter_mut().zip(screen.scene.reward_counts()) {
                *total += count;
            }
            counts
        });
        if present != self.gift_rewards {
            for screen in &mut self.screens {
                screen.scene.clear_rewards();
            }
            if let Some(screen) = self.screens.first_mut() {
                screen.scene.restore_rewards(self.gift_rewards);
            }
        }
    }
}

impl Default for WeatherOverlay {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
struct CarriedSnow {
    source: Rect,
    source_x: f32,
    source_y: f32,
    x: f32,
    y: f32,
    amount: f32,
}

struct ScreenWeather {
    rect: Rect,
    dimensions: (u32, u32),
    busy: bool,
    weather: Weather,
    scene: Scene,
    floor: f32,
    layer: Option<ScreenLayer>,
}

impl ScreenWeather {
    fn new(rect: Rect, season: Season) -> Self {
        let (width, height, _) = checked_dimensions(rect).unwrap_or((1, 1, 1));
        let mut weather = Weather::new(screen_seed(rect));
        weather.set_season(season);
        weather.set_shared_snow(true);
        let mut scene = Scene::new(screen_seed(rect));
        scene.set_season(season);
        scene.set_cleaner_managed(true);
        scene.set_shared_snow(true);
        Self {
            rect,
            dimensions: (width, height),
            busy: false,
            weather,
            scene,
            floor: height as f32,
            layer: None,
        }
    }
}

fn route_offset(route: &[Rect], target: Rect) -> Option<f32> {
    let mut offset = 0.0;
    for &rect in route {
        if rect == target {
            return Some(offset);
        }
        offset += (rect.right - rect.left) as f32;
    }
    None
}

fn inside(rect: Rect, x: f32, y: f32) -> bool {
    x >= rect.left as f32 && x < rect.right as f32 && y >= rect.top as f32 && y < rect.bottom as f32
}

fn pointer_crosses_screen(rect: Rect, pointer: Pointer) -> bool {
    if ![pointer.x, pointer.y, pointer.dx, pointer.dy]
        .iter()
        .all(|value| value.is_finite())
    {
        return false;
    }
    let mut enter = 0.0_f32;
    let mut leave = 1.0_f32;
    for (start, delta, low, high) in [
        (
            pointer.x - pointer.dx,
            pointer.dx,
            rect.left as f32 - 24.0,
            rect.right as f32 + 24.0,
        ),
        (
            pointer.y - pointer.dy,
            pointer.dy,
            rect.top as f32 - 24.0,
            rect.bottom as f32 + 24.0,
        ),
    ] {
        if delta.abs() < 0.0001 {
            if start < low || start > high {
                return false;
            }
        } else {
            let a = (low - start) / delta;
            let b = (high - start) / delta;
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
            if enter > leave {
                return false;
            }
        }
    }
    true
}

fn checked_dimensions(rect: Rect) -> Option<(u32, u32, u64)> {
    let width = rect.right as i64 - rect.left as i64;
    let height = rect.bottom as i64 - rect.top as i64;
    if width <= 0 || height <= 0 || width > MAX_SCREEN_WIDTH || height > MAX_SCREEN_HEIGHT {
        return None;
    }
    let pixels = (width as u64).checked_mul(height as u64)?;
    if pixels > MAX_SCREEN_PIXELS {
        return None;
    }
    Some((width as u32, height as u32, pixels))
}

fn screen_seed(rect: Rect) -> u64 {
    let mut value = (rect.left as u32 as u64) << 32 | rect.top as u32 as u64;
    value ^= (rect.right as u32 as u64).rotate_left(17);
    value ^= (rect.bottom as u32 as u64).rotate_left(41);
    value ^= 0x9e37_79b9_7f4a_7c15;
    value ^= value >> 30;
    value = value.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value ^= value >> 27;
    value = value.wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^= value >> 31;
    value.max(1)
}

struct ScreenLayer {
    hwnd: HWND,
    dc: HDC,
    bitmap: HBITMAP,
    spare: HGDIOBJ,
    bits: *mut u32,
    width: i32,
    height: i32,
    visible: bool,
}

impl ScreenLayer {
    fn new(rect: Rect, width: u32, height: u32) -> Option<Self> {
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
        if !register_class(instance) {
            return None;
        }

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT,
                CLASS_NAME,
                w!("clawdpet seasonal weather"),
                WS_POPUP,
                rect.left,
                rect.top,
                width as i32,
                height as i32,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .ok()?;

        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return None;
        }

        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                // A negative height makes the first DIB row the top row.
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut raw_bits: *mut c_void = null_mut();
        let bitmap = match unsafe {
            CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut raw_bits, None, 0)
        } {
            Ok(bitmap) if !raw_bits.is_null() => bitmap,
            Ok(bitmap) => {
                unsafe {
                    let _ = DeleteObject(bitmap.into());
                    let _ = DeleteDC(dc);
                    let _ = DestroyWindow(hwnd);
                }
                return None;
            }
            Err(_) => {
                unsafe {
                    let _ = DeleteDC(dc);
                    let _ = DestroyWindow(hwnd);
                }
                return None;
            }
        };
        let spare = unsafe { SelectObject(dc, bitmap.into()) };
        if spare.is_invalid() {
            unsafe {
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(dc);
                let _ = DestroyWindow(hwnd);
            }
            return None;
        }

        Some(Self {
            hwnd,
            dc,
            bitmap,
            spare,
            bits: raw_bits.cast(),
            width: width as i32,
            height: height as i32,
            visible: false,
        })
    }

    fn pixels(&mut self) -> &mut [u32] {
        let len = self.width as usize * self.height as usize;
        unsafe { slice::from_raw_parts_mut(self.bits, len) }
    }

    fn clear(&mut self) {
        self.pixels().fill(0);
    }

    fn present(&mut self, x: i32, y: i32) -> bool {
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
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&position),
                Some(&size),
                Some(self.dc),
                Some(&origin),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok()
        }
    }

    fn show(&mut self, show: bool) {
        // Shell actions can change visibility behind our back; query Windows so
        // a subsequent frame restores overlays hidden by Show Desktop/Explorer.
        let visible = unsafe { IsWindowVisible(self.hwnd) }.as_bool();
        self.visible = visible;
        if show != visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
            self.visible = unsafe { IsWindowVisible(self.hwnd) }.as_bool();
        }

        if show && unsafe { GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 } & WS_EX_TOPMOST.0 == 0 {
            unsafe {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            }
        }
    }
}

impl Drop for ScreenLayer {
    fn drop(&mut self) {
        self.show(false);
        unsafe {
            let _ = SelectObject(self.dc, self.spare);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn register_class(instance: HINSTANCE) -> bool {
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(weather_proc),
        hInstance: instance,
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&class) } != 0 {
        return true;
    }
    unsafe { GetLastError() == ERROR_CLASS_ALREADY_EXISTS }
}

unsafe extern "system" fn weather_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCHITTEST_VALUE {
        return LRESULT(HTTRANSPARENT_VALUE);
    }
    if message == WM_MOUSEACTIVATE_VALUE {
        return LRESULT(MA_NOACTIVATE_VALUE);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

const PIXEL_BLOCK: i32 = 4;

/// Render the simulated weather into a pixel buffer without creating native windows.
pub fn draw_weather(pixels: &mut [u32], stride: usize, weather: &Weather) {
    for particle in weather.particles() {
        draw_weather_particle(pixels, stride, particle);
    }
    for grain in weather.debris() {
        draw_loose_material(pixels, stride, &grain.particle, grain.amount);
    }
    draw_window_snow(pixels, stride, weather.window_snow());
}

fn draw_weather_particle(pixels: &mut [u32], stride: usize, particle: &Particle) {
    match particle.kind {
        ParticleKind::Snowflake => draw_snowflake(pixels, stride, particle),
        ParticleKind::AutumnLeaf => {
            let color = autumn_color(particle.phase);
            draw_leaf(pixels, stride, particle, color, [255, 225, 150, 220]);
        }
        ParticleKind::SummerLeaf | ParticleKind::SpringLeaf => {
            draw_leaf(
                pixels,
                stride,
                particle,
                [79, 151, 76, 222],
                [168, 207, 113, 225],
            );
        }
        ParticleKind::Fluff => draw_fluff(pixels, stride, particle),
        ParticleKind::Petal => draw_petal(pixels, stride, particle),
    }
}

fn autumn_color(phase: f32) -> [u8; 4] {
    if phase.sin() < -0.33 {
        [246, 195, 42, 245]
    } else if phase.sin() > 0.48 {
        [255, 223, 75, 245]
    } else {
        [231, 173, 36, 245]
    }
}

fn draw_snowflake(pixels: &mut [u32], stride: usize, particle: &Particle) {
    let cx = (particle.x.round() as i32).div_euclid(PIXEL_BLOCK) * PIXEL_BLOCK;
    let cy = (particle.y.round() as i32).div_euclid(PIXEL_BLOCK) * PIXEL_BLOCK;
    let blocks = (particle.size / PIXEL_BLOCK as f32).ceil().clamp(1.0, 2.0) as i32;
    for row in 0..blocks {
        for column in 0..blocks {
            draw_block(
                pixels,
                stride,
                cx + column * PIXEL_BLOCK,
                cy + row * PIXEL_BLOCK,
                [255, 255, 255, 255],
            );
        }
    }
}

fn draw_leaf(
    pixels: &mut [u32],
    stride: usize,
    particle: &Particle,
    color: [u8; 4],
    vein: [u8; 4],
) {
    let cx = (particle.x.round() as i32).div_euclid(PIXEL_BLOCK) * PIXEL_BLOCK;
    let cy = (particle.y.round() as i32).div_euclid(PIXEL_BLOCK) * PIXEL_BLOCK;
    let length = (particle.size * 1.45).max(PIXEL_BLOCK as f32);
    let width = (particle.size * 0.7).max(PIXEL_BLOCK as f32);
    let bound = (length + width).ceil() as i32;
    let (sin, cos) = particle.angle.sin_cos();
    for grid_y in -bound.div_euclid(PIXEL_BLOCK)..=bound.div_euclid(PIXEL_BLOCK) {
        for grid_x in -bound.div_euclid(PIXEL_BLOCK)..=bound.div_euclid(PIXEL_BLOCK) {
            let dx = grid_x * PIXEL_BLOCK;
            let dy = grid_y * PIXEL_BLOCK;
            let local_x = dx as f32 * cos + dy as f32 * sin;
            let local_y = -dx as f32 * sin + dy as f32 * cos;
            if (local_x / length).powi(2) + (local_y / width).powi(2) <= 1.0 {
                draw_block(
                    pixels,
                    stride,
                    cx + dx,
                    cy + dy,
                    if local_y > 0.0 { color } else { vein },
                );
            }
        }
    }
    let steps = (length / PIXEL_BLOCK as f32).ceil() as i32;
    for step in -steps..=steps {
        let dx = (step as f32 * PIXEL_BLOCK as f32 * cos).round() as i32;
        let dy = (step as f32 * PIXEL_BLOCK as f32 * sin).round() as i32;
        draw_block(pixels, stride, cx + dx, cy + dy, vein);
    }
}

fn draw_petal(pixels: &mut [u32], stride: usize, particle: &Particle) {
    let cx = (particle.x.round() as i32).div_euclid(PIXEL_BLOCK) * PIXEL_BLOCK;
    let cy = (particle.y.round() as i32).div_euclid(PIXEL_BLOCK) * PIXEL_BLOCK;
    let length = (particle.size * 1.2).max(PIXEL_BLOCK as f32);
    let width = (particle.size * 0.72).max(PIXEL_BLOCK as f32);
    let bound = (length + width).ceil() as i32;
    let (sin, cos) = particle.angle.sin_cos();
    let base = if particle.phase.sin() > 0.0 {
        [255, 235, 243, 225]
    } else {
        [239, 159, 190, 226]
    };
    for grid_y in -bound.div_euclid(PIXEL_BLOCK)..=bound.div_euclid(PIXEL_BLOCK) {
        for grid_x in -bound.div_euclid(PIXEL_BLOCK)..=bound.div_euclid(PIXEL_BLOCK) {
            let dx = grid_x * PIXEL_BLOCK;
            let dy = grid_y * PIXEL_BLOCK;
            let local_x = dx as f32 * cos + dy as f32 * sin;
            let local_y = -dx as f32 * sin + dy as f32 * cos;
            if (local_x / length).powi(2) + (local_y / width).powi(2) <= 1.0 {
                draw_block(pixels, stride, cx + dx, cy + dy, base);
            }
        }
    }
    draw_block(pixels, stride, cx, cy, [255, 249, 225, 232]);
}

fn draw_fluff(pixels: &mut [u32], stride: usize, particle: &Particle) {
    let cx = (particle.x.round() as i32).div_euclid(PIXEL_BLOCK) * PIXEL_BLOCK;
    let cy = (particle.y.round() as i32).div_euclid(PIXEL_BLOCK) * PIXEL_BLOCK;
    let radius = ((particle.size * 0.8).round() as i32).max(PIXEL_BLOCK);
    let color = [255, 255, 238, 208];
    for offset in (-radius..=radius).step_by(PIXEL_BLOCK as usize) {
        draw_block(pixels, stride, cx + offset, cy, color);
        draw_block(pixels, stride, cx, cy + offset, color);
        draw_block(pixels, stride, cx + offset, cy + offset, color);
        draw_block(pixels, stride, cx + offset, cy - offset, color);
    }
    draw_block(pixels, stride, cx, cy, [255, 249, 219, 238]);
}

fn draw_window_snow(pixels: &mut [u32], stride: usize, piles: &[crate::seasons::WindowSnow]) {
    let height = pixels.len().checked_div(stride).unwrap_or(0);
    if height == 0 {
        return;
    }
    let mut material: Vec<_> = piles
        .iter()
        .filter(|pile| {
            [pile.x, pile.y, pile.amount].iter().all(|v| v.is_finite()) && pile.amount > 0.0
        })
        .collect();
    material.sort_unstable_by(|a, b| {
        a.y.total_cmp(&b.y)
            .then(material_kind_order(a.kind).cmp(&material_kind_order(b.kind)))
            .then(a.x.total_cmp(&b.x))
            .then(a.amount.total_cmp(&b.amount))
    });
    let mut depth = vec![0.0_f64; stride];
    let mut first = 0;
    while first < material.len() {
        let y = material[first].y;
        let end = first + material[first..].partition_point(|pile| pile.y == y);
        depth.fill(0.0);
        // Every kind shares the same support depth. In particular, petals and
        // green leaves must stack rather than paint over one another's volume.
        for pile in &material[first..end] {
            let radius = (f64::from(pile.amount) * f64::from(crate::seasonal::MATERIAL_CELL_WIDTH)
                / 0.55)
                .sqrt();
            let left = (f64::from(pile.x) - radius)
                .floor()
                .max(0.0)
                .min(stride as f64) as usize;
            let right = (f64::from(pile.x) + radius)
                .ceil()
                .max(0.0)
                .min(stride as f64) as usize;
            for (offset, column) in depth[left..right].iter_mut().enumerate() {
                let x = left + offset;
                let addition = f64::from(snow_mound_height(x as f32 + 0.5 - pile.x, pile.amount));
                let base = f64::from(y) - *column;
                let top = (base - addition).floor().clamp(0.0, height as f64) as usize;
                let bottom = base.ceil().clamp(0.0, height as f64) as usize;
                if addition > 0.0 {
                    for row in top..bottom {
                        pixels[row * stride + x] =
                            material_color(pile.kind, x as i32, row as i32, pile.x * 0.07);
                    }
                }
                *column += addition;
            }
        }
        first = end;
    }
}

fn material_kind_order(kind: ParticleKind) -> u8 {
    match kind {
        ParticleKind::Snowflake => 0,
        ParticleKind::AutumnLeaf => 1,
        ParticleKind::SummerLeaf => 2,
        ParticleKind::Fluff => 3,
        ParticleKind::SpringLeaf => 4,
        ParticleKind::Petal => 5,
    }
}

fn draw_block(pixels: &mut [u32], stride: usize, x: i32, y: i32, color: [u8; 4]) {
    let left = x.div_euclid(PIXEL_BLOCK) * PIXEL_BLOCK;
    let top = y.div_euclid(PIXEL_BLOCK) * PIXEL_BLOCK;
    for row in 0..PIXEL_BLOCK {
        for column in 0..PIXEL_BLOCK {
            put_pixel(pixels, stride, left + column, top + row, color);
        }
    }
}

fn put_pixel(pixels: &mut [u32], stride: usize, x: i32, y: i32, color: [u8; 4]) {
    if x < 0 || y < 0 || stride == 0 {
        return;
    }
    let x = x as usize;
    let y = y as usize;
    if x >= stride {
        return;
    }
    let Some(index) = y.checked_mul(stride).and_then(|row| row.checked_add(x)) else {
        return;
    };
    let Some(destination) = pixels.get_mut(index) else {
        return;
    };
    let [red, green, blue, alpha] = color;
    let source = premultiplied(red, green, blue, alpha);
    *destination = blend_over(*destination, source);
}

fn premultiplied(red: u8, green: u8, blue: u8, alpha: u8) -> u32 {
    let red = (red as u32 * alpha as u32 + 127) / 255;
    let green = (green as u32 * alpha as u32 + 127) / 255;
    let blue = (blue as u32 * alpha as u32 + 127) / 255;
    (alpha as u32) << 24 | red << 16 | green << 8 | blue
}

fn blend_over(destination: u32, source: u32) -> u32 {
    let source_alpha = source >> 24;
    let inverse = 255 - source_alpha;
    let destination_alpha = destination >> 24;
    let out_alpha = source_alpha + (destination_alpha * inverse + 127) / 255;
    let blend_channel = |shift: u32| -> u32 {
        let src = (source >> shift) & 0xff;
        let dst = (destination >> shift) & 0xff;
        (src + (dst * inverse + 127) / 255).min(255)
    };
    out_alpha << 24 | blend_channel(16) << 16 | blend_channel(8) << 8 | blend_channel(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::christmas::Screen;
    fn monitor(left: i32) -> Screen {
        let bounds = Rect {
            left,
            top: 0,
            right: left + 800,
            bottom: 600,
        };
        Screen {
            bounds,
            work_area: Rect {
                bottom: 560,
                ..bounds
            },
            busy: true,
        }
    }
    #[test]
    fn weather_particles_use_pixel_blocks_and_window_snow_shows_real_volume() {
        let particle = Particle {
            x: 24.0,
            y: 24.0,
            vx: 0.0,
            vy: 0.0,
            size: 4.0,
            angle: 0.0,
            spin: 0.0,
            phase: 0.0,
            kind: ParticleKind::Snowflake,
        };
        let mut pixels = vec![0; 64 * 64];
        draw_snowflake(&mut pixels, 64, &particle);
        assert_eq!(pixels.iter().filter(|&&pixel| pixel != 0).count(), 16);

        pixels.fill(0);
        let leaf = Particle {
            kind: ParticleKind::AutumnLeaf,
            size: 8.0,
            ..particle
        };
        draw_leaf(
            &mut pixels,
            64,
            &leaf,
            [246, 195, 42, 245],
            [255, 225, 150, 220],
        );
        let lit = pixels.iter().filter(|&&pixel| pixel != 0).count();
        assert!(lit >= 16);
        assert_eq!(lit % 16, 0);

        pixels.fill(0);
        draw_window_snow(
            &mut pixels,
            64,
            &[crate::seasons::WindowSnow {
                x: 32.0,
                y: 40.0,
                blocks: 1,
                kind: ParticleKind::Snowflake,
                amount: 7.0,
            }],
        );
        let area = pixels.iter().filter(|&&pixel| pixel != 0).count();
        assert!(
            (42..=60).contains(&area),
            "7 units should show about 42 pixels, got {area}"
        );
    }

    #[test]
    fn window_falling_and_ground_snow_have_matching_visible_volume() {
        let (width, height) = (512, 300);
        let amount = 1000.0;
        let mut pixels = vec![0; width * height];
        let mut areas = Vec::new();
        draw_window_snow(
            &mut pixels,
            width,
            &[crate::seasons::WindowSnow {
                x: 256.0,
                y: 240.0,
                blocks: 16,
                kind: ParticleKind::Snowflake,
                amount,
            }],
        );
        areas.push(pixels.iter().filter(|&&pixel| pixel != 0).count());
        pixels.fill(0);
        let mut weather = Weather::new(1);
        weather.set_season(Season::Winter);
        weather.drop_snow(256.0, 240.0, amount);
        draw_weather(&mut pixels, width, &weather);
        areas.push(pixels.iter().filter(|&&pixel| pixel != 0).count());
        pixels.fill(0);
        let mut scene = Scene::new(2);
        scene.set_season(Season::Winter);
        scene.field.resize(width as f32, 240.0);
        scene.field.deposit(256.0, amount);
        scene.draw(&mut pixels, width);
        areas.push(pixels.iter().filter(|&&pixel| pixel != 0).count());
        for area in &areas {
            assert!(
                (*area as f32 - amount * 6.0).abs() < amount * 6.0 * 0.05,
                "{areas:?}"
            );
        }

        pixels.fill(0);
        draw_window_snow(
            &mut pixels,
            width,
            &[252.0, 260.0].map(|x| crate::seasons::WindowSnow {
                x,
                y: 240.0,
                blocks: 16,
                kind: ParticleKind::Snowflake,
                amount: 750.0,
            }),
        );
        let area = pixels.iter().filter(|&&pixel| pixel != 0).count();
        assert!(
            (area as f32 - 9000.0).abs() < 450.0,
            "overlapping piles hid material: {area}"
        );
    }

    fn loose_particle(kind: ParticleKind, x: f32, y: f32) -> Particle {
        Particle {
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            size: 4.0,
            angle: 0.0,
            spin: 0.7,
            phase: 0.4,
            kind,
        }
    }

    #[test]
    fn detached_snow_is_a_sparse_cloud_of_small_grains_with_conserved_area() {
        let (width, height) = (512, 320);
        for amount in [0.5, 3.5, 7.0, 112.0, 1000.0] {
            let mut airborne = vec![0; width * height];
            let particle = loose_particle(ParticleKind::Snowflake, 256.0, 160.0);
            draw_loose_material(&mut airborne, width, &particle, amount);
            let area = airborne.iter().filter(|&&pixel| pixel != 0).count();
            assert_eq!(area, (amount * 6.0).round() as usize, "{amount}");
            let mut stationary = vec![0; width * height];
            draw_window_snow(
                &mut stationary,
                width,
                &[crate::seasons::WindowSnow {
                    x: particle.x,
                    y: particle.y,
                    kind: particle.kind,
                    amount,
                    blocks: 16,
                }],
            );
            assert_ne!(
                airborne, stationary,
                "detached snow must lose its mound shape"
            );
            if amount >= 112.0 {
                let occupied: Vec<_> = airborne
                    .iter()
                    .enumerate()
                    .filter_map(|(index, &pixel)| {
                        (pixel != 0).then_some((index % width, index / width))
                    })
                    .collect();
                let left = occupied.iter().map(|&(x, _)| x).min().unwrap();
                let right = occupied.iter().map(|&(x, _)| x).max().unwrap();
                let top = occupied.iter().map(|&(_, y)| y).min().unwrap();
                let bottom = occupied.iter().map(|&(_, y)| y).max().unwrap();
                assert!((right - left + 1) * (bottom - top + 1) > area * 2);
                assert!(airborne.chunks_exact(width).all(|row| {
                    let mut run = 0;
                    row.iter().all(|&pixel| {
                        run = if pixel == 0 { 0 } else { run + 1 };
                        run <= 8
                    })
                }));
            }
        }
    }

    #[test]
    fn dry_window_and_airborne_material_show_the_whole_amount_and_keep_their_colours() {
        let (width, height) = (800, 600);
        for kind in [
            ParticleKind::AutumnLeaf,
            ParticleKind::SummerLeaf,
            ParticleKind::SpringLeaf,
            ParticleKind::Petal,
            ParticleKind::Fluff,
        ] {
            for amount in [1000.0, 10_000.0] {
                let mut stationary = vec![0; width * height];
                draw_window_snow(
                    &mut stationary,
                    width,
                    &[crate::seasons::WindowSnow {
                        x: 400.0,
                        y: 500.0,
                        blocks: 16,
                        kind,
                        amount,
                    }],
                );
                let on_window = stationary.iter().filter(|&&pixel| pixel != 0).count();
                assert!(
                    (on_window as f32 - amount * 6.0).abs() < amount * 0.3,
                    "{kind:?}: {on_window}"
                );
                assert!(stationary.iter().any(|&pixel| {
                    pixel != 0 && pixel != 0xffeef9ff && pixel != 0xffffffff && pixel != 0xffbddae8
                }));
                let mut airborne = vec![0; width * height];
                draw_loose_material(
                    &mut airborne,
                    width,
                    &loose_particle(kind, 400.0, 300.0),
                    amount,
                );
                let in_air = airborne.iter().filter(|&&pixel| pixel != 0).count();
                assert_eq!(in_air, (amount * 6.0).round() as usize, "{kind:?}");
                assert!((on_window as f32 - in_air as f32).abs() < in_air as f32 * 0.05);
            }
        }
    }

    #[test]
    fn mixed_window_material_stacks_without_hidden_volume_or_order_dependence() {
        let (width, height) = (512, 360);
        for kinds in [
            [ParticleKind::SpringLeaf, ParticleKind::Petal],
            [ParticleKind::SummerLeaf, ParticleKind::Fluff],
            [ParticleKind::AutumnLeaf, ParticleKind::Snowflake],
        ] {
            let piles = [0, 1].map(|index| crate::seasons::WindowSnow {
                x: 252.0 + index as f32 * 8.0,
                y: 300.0,
                blocks: 1,
                kind: kinds[index],
                amount: 750.0,
            });
            let mut pixels = vec![0; width * height];
            draw_window_snow(&mut pixels, width, &piles);
            let area = pixels.iter().filter(|&&pixel| pixel != 0).count();
            assert!((area as f32 - 9000.0).abs() < 450.0, "{kinds:?}: {area}");
            let first_colours = [0, 1, 2, 3].map(|x| material_color(kinds[0], x * 3, 0, 0.0));
            let second_colours = [0, 1, 2, 3].map(|x| material_color(kinds[1], x * 3, 0, 0.0));
            assert!(pixels.iter().any(|pixel| first_colours.contains(pixel)));
            assert!(pixels.iter().any(|pixel| second_colours.contains(pixel)));
            let mut reversed = vec![0; width * height];
            draw_window_snow(&mut reversed, width, &[piles[1], piles[0]]);
            assert_eq!(pixels, reversed);
        }
    }

    #[test]
    fn uncapped_material_renderers_clip_to_the_viewport_and_reject_invalid_input() {
        let mut pixels = vec![0; 64 * 48];
        let huge = loose_particle(ParticleKind::Snowflake, 32.0, 24.0);
        draw_loose_material(&mut pixels, 64, &huge, f32::MAX);
        assert!(pixels.iter().any(|&pixel| pixel != 0));
        pixels.fill(0);
        draw_window_snow(
            &mut pixels,
            64,
            &[crate::seasons::WindowSnow {
                x: 32.0,
                y: 48.0,
                kind: ParticleKind::SummerLeaf,
                amount: f32::MAX,
                blocks: 1,
            }],
        );
        assert!(pixels.iter().all(|&pixel| pixel != 0));
        pixels.fill(0);
        for amount in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            draw_loose_material(&mut pixels, 64, &huge, amount);
        }
        draw_loose_material(&mut pixels, 0, &huge, 10.0);
        draw_loose_material(&mut pixels, 65 * 48, &huge, 10.0);
        assert!(pixels.iter().all(|&pixel| pixel == 0));
        let waiting = Particle { y: -1000.0, ..huge };
        draw_weather_particle(&mut pixels, 64, &waiting);
        assert!(pixels.iter().all(|&pixel| pixel == 0));
    }

    fn snow_overlay(origins: &[i32]) -> WeatherOverlay {
        let mut overlay = WeatherOverlay::new();
        overlay.set_season(Season::Winter);
        overlay.screens = origins
            .iter()
            .map(|&left| {
                let mut screen = ScreenWeather::new(monitor(left).bounds, Season::Winter);
                screen.floor = 560.0;
                screen.scene.field.resize(800.0, 560.0);
                screen.weather.tick(0.0, 800, 560);
                screen
            })
            .collect();
        overlay
    }

    fn loose_snow_total(overlay: &WeatherOverlay) -> f32 {
        overlay.carried_snow.map_or(0.0, |snow| snow.amount)
            + overlay
                .screens
                .iter()
                .map(|screen| {
                    screen.scene.field.total()
                        + screen
                            .weather
                            .debris()
                            .iter()
                            .map(|snow| snow.amount)
                            .sum::<f32>()
                        + screen
                            .weather
                            .window_snow()
                            .iter()
                            .map(|snow| snow.amount)
                            .sum::<f32>()
                })
                .sum::<f32>()
    }

    #[test]
    fn decoration_loads_press_only_the_matching_desktop_snow_profile() {
        let mut overlay = snow_overlay(&[-800, -800, 800]);
        overlay.screens[1].rect.top = -600;
        overlay.screens[1].rect.bottom = 0;
        for screen in &mut overlay.screens {
            screen.scene.field.deposit(400.0, 6000.0);
        }
        let depths: Vec<_> = overlay
            .screens
            .iter()
            .map(|screen| screen.scene.field.height_at(400.0))
            .collect();
        let before = loose_snow_total(&overlay);
        let profiles = overlay.snow_profiles();
        let surface = profiles[1].snow_surface_at(-400.0).unwrap();
        assert!((surface - (-40.0 - depths[1])).abs() < 0.01);
        assert_eq!(
            overlay.snow_profile(overlay.screens[1].rect).unwrap(),
            profiles[1]
        );
        let load = SnowLoad {
            x: -400.0,
            y: surface,
            width: 60.0,
            fraction: 0.08,
        };
        overlay.press_snow(&[load]);
        let dent = depths[1] - overlay.screens[1].scene.field.height_at(400.0);
        assert!(dent > 0.0 && dent <= 3.0, "landing dent: {dent}");
        assert_eq!(overlay.screens[0].scene.field.height_at(400.0), depths[0]);
        assert_eq!(overlay.screens[2].scene.field.height_at(400.0), depths[2]);
        assert!((loose_snow_total(&overlay) - before).abs() < 0.05);

        let pressed = overlay.screens[1].scene.field.cells().to_vec();
        overlay.press_snow(&[
            SnowLoad {
                y: surface - 100.0,
                ..load
            },
            SnowLoad {
                x: f32::NAN,
                ..load
            },
            SnowLoad { width: 0.0, ..load },
        ]);
        overlay.screens[1].busy = true;
        overlay.press_snow(&[load]);
        assert_eq!(overlay.screens[1].scene.field.cells(), pressed);
    }

    #[test]
    fn a_handful_crosses_negative_coordinates_and_monitor_gaps_without_duplication() {
        let mut overlay = snow_overlay(&[-900, 200]);
        overlay.screens[0].scene.field.deposit(400.0, 500.0);
        assert!(overlay.begin_snow_carry(0, -500.0, 545.0));
        let amount = overlay.carried_snow.unwrap().amount;
        assert!(amount > 0.0);
        assert!((loose_snow_total(&overlay) - 500.0).abs() < 0.01);
        assert!(overlay.update_snow_carry(Some(Pointer {
            x: 50.0,
            y: 300.0,
            down: true,
            ..Pointer::default()
        })));
        assert_eq!(overlay.carried_snow.unwrap().amount, amount);
        assert!(overlay.update_snow_carry(Some(Pointer {
            x: 600.0,
            y: 300.0,
            left_released: true,
            ..Pointer::default()
        })));
        assert!(overlay.carried_snow.is_none());
        let dropped = overlay.screens[1].weather.debris();
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].particle.x, 400.0);
        assert_eq!(dropped[0].amount, amount);
        assert!((loose_snow_total(&overlay) - 500.0).abs() < 0.01);
        overlay.drop_carried_snow();
        assert!((loose_snow_total(&overlay) - 500.0).abs() < 0.01);
    }

    #[test]
    fn unavailable_drop_targets_and_missing_monitors_preserve_the_handful() {
        let mut overlay = snow_overlay(&[-800, 0]);
        overlay.screens[0].scene.field.deposit(400.0, 500.0);
        assert!(overlay.begin_snow_carry(0, -400.0, 545.0));
        let mut handful = overlay.carried_snow.unwrap();
        handful.x = 400.0;
        handful.y = 250.0;
        overlay.carried_snow = Some(handful);
        overlay.screens[1].busy = true;
        overlay.drop_carried_snow();
        assert!(overlay.carried_snow.is_none());
        assert_eq!(
            overlay.screens[0].weather.debris()[0].amount,
            handful.amount
        );
        assert!(overlay.screens[1].weather.debris().is_empty());
        assert!((loose_snow_total(&overlay) - 500.0).abs() < 0.01);

        let mut overlay = snow_overlay(&[-800]);
        overlay.carried_snow = Some(handful);
        overlay.screens.clear();
        overlay.drop_carried_snow();
        assert_eq!(overlay.carried_snow.unwrap().amount, handful.amount);
        overlay.screens = snow_overlay(&[1600]).screens;
        overlay.drop_carried_snow();
        assert!(overlay.carried_snow.is_none());
        assert!((loose_snow_total(&overlay) - handful.amount).abs() < 0.01);
    }

    #[test]
    fn airborne_snow_crosses_both_shared_edges_once_with_its_velocity() {
        use crate::seasonal::SnowTransfer;
        let mut overlay = snow_overlay(&[-800, 0]);
        overlay.screens[0].scene.receive_snow(SnowTransfer {
            x: 803.0,
            y: 300.0,
            vx: 220.0,
            vy: -50.0,
            amount: 12.0,
        });
        overlay.screens[1].weather.receive_snow(SnowTransfer {
            x: -3.0,
            y: 250.0,
            vx: -180.0,
            vy: 40.0,
            amount: 7.0,
        });
        overlay.transfer_airborne_snow();
        let left = overlay.screens[0].weather.debris();
        let right = overlay.screens[1].weather.debris();
        assert_eq!(left.len(), 1);
        assert_eq!(right.len(), 1);
        assert_eq!(
            (left[0].particle.x, left[0].particle.vx, left[0].amount),
            (797.0, -180.0, 7.0)
        );
        assert_eq!(
            (right[0].particle.x, right[0].particle.vy, right[0].amount),
            (3.0, -50.0, 12.0)
        );
        assert_eq!(loose_snow_total(&overlay), 19.0);
        overlay.transfer_airborne_snow();
        assert_eq!(loose_snow_total(&overlay), 19.0);
        assert_eq!(overlay.screens[1].weather.debris().len(), 1);
    }

    #[test]
    fn a_busy_neighbour_and_the_outer_desktop_edge_return_snow_to_its_source() {
        use crate::seasonal::SnowTransfer;
        for busy in [false, true] {
            let mut overlay = snow_overlay(if busy { &[-800, 0] } else { &[-800] });
            if busy {
                overlay.screens[1].busy = true;
            }
            overlay.screens[0].weather.receive_snow(SnowTransfer {
                x: 804.0,
                y: 300.0,
                vx: 220.0,
                vy: -50.0,
                amount: 12.0,
            });
            overlay.transfer_airborne_snow();
            let returned = overlay.screens[0].weather.debris();
            assert_eq!(returned.len(), 1);
            assert!(returned[0].particle.x < 800.0);
            assert!(returned[0].particle.vx < 0.0);
            assert_eq!(returned[0].amount, 12.0);
            assert_eq!(loose_snow_total(&overlay), 12.0);
        }
    }

    #[test]
    fn gift_collection_survives_off_reordering_and_removed_monitor() {
        let mut overlay = WeatherOverlay::new();
        overlay.restore_rewards([1, 2, 1, 0]);
        overlay.set_season(Season::Winter);
        overlay.tick(0.02, &[monitor(0), monitor(-800)], None, None);
        assert_eq!(overlay.reward_counts(), [1, 2, 1, 0]);
        assert_eq!(
            overlay
                .screens
                .iter()
                .map(|screen| screen.scene.reward_count())
                .sum::<usize>(),
            4
        );
        overlay.open_gift(-400.0, 300.0);
        let earned = overlay.reward_counts();
        assert_eq!(earned.iter().sum::<u32>(), 5);
        overlay.tick(0.02, &[monitor(-800), monitor(0)], None, None);
        assert_eq!(overlay.reward_counts(), earned);
        overlay.tick(0.02, &[monitor(1600)], None, None);
        assert_eq!(overlay.screens[0].scene.reward_counts(), earned);
        assert_eq!(overlay.screens[0].floor, 560.0);
        assert!(overlay.screens[0].layer.is_none());
        overlay.set_season(Season::Off);
        assert!(overlay.screens.is_empty());
        overlay.set_season(Season::Winter);
        overlay.tick(0.02, &[monitor(1600)], None, None);
        assert_eq!(overlay.screens[0].scene.reward_counts(), earned);
        overlay.remove_rewards(None);
        assert_eq!(overlay.reward_counts(), [0; 4]);
        assert_eq!(overlay.screens[0].scene.reward_count(), 0);
    }
    #[test]
    fn one_cleaner_crosses_negative_and_positive_monitors_in_spatial_order() {
        let mut overlay = WeatherOverlay::new();
        overlay.set_season(Season::Winter);
        overlay.synchronize_screens(&[monitor(800), monitor(-800), monitor(0)]);
        for screen in &mut overlay.screens {
            screen.scene.field.resize(800.0, 560.0);
            screen.scene.field.deposit(400.0, 90.0);
        }
        overlay.cleaner.wait = 0.0;
        for _ in 0..90 {
            overlay.tick_cleaner(0.05);
        }
        assert_eq!(
            overlay
                .cleaner_route
                .iter()
                .map(|r| r.left)
                .collect::<Vec<_>>(),
            vec![-800, 0, 800]
        );
        let scene_at = |overlay: &WeatherOverlay, left| {
            overlay
                .screens
                .iter()
                .find(|screen| screen.rect.left == left)
                .unwrap()
                .scene
                .field
                .total()
        };
        assert!(scene_at(&overlay, -800) < 0.01);
        assert!((scene_at(&overlay, 0) - 90.0).abs() < 0.01);
        assert!((scene_at(&overlay, 800) - 90.0).abs() < 0.01);
        let x = overlay.cleaner.x;
        overlay.screens.swap(0, 2);
        overlay.tick_cleaner(0.05);
        assert!(
            overlay.cleaner.x > x,
            "enumeration order restarted the route"
        );
        for _ in 0..600 {
            if overlay.cleaner.passes == 1 {
                break;
            }
            overlay.tick_cleaner(0.05);
            let total = overlay.cleaner.material
                + overlay
                    .screens
                    .iter()
                    .map(|s| s.scene.field.total())
                    .sum::<f32>();
            assert!((total - 270.0).abs() < 0.02);
        }
        assert_eq!(overlay.cleaner.passes, 1);
        assert!(overlay
            .screens
            .iter()
            .all(|screen| screen.scene.field.total() < 0.01));
        assert!((overlay.cleaner.material - 270.0).abs() < 0.02);
    }

    #[test]
    fn monitor_topology_changes_keep_the_single_cleaner_and_its_load() {
        let mut overlay = WeatherOverlay::new();
        overlay.set_season(Season::Winter);
        overlay.synchronize_screens(&[monitor(0), monitor(800)]);
        overlay.tick_cleaner(0.02);
        overlay.cleaner.active = true;
        overlay.cleaner.x = 300.0;
        overlay.cleaner.material = 123.0;
        overlay.synchronize_screens(&[monitor(800), monitor(-800), monitor(0)]);
        overlay.tick_cleaner(0.02);
        assert!(overlay.cleaner.active);
        assert!((overlay.cleaner.x - 1102.6).abs() < 0.01);
        assert_eq!(overlay.cleaner.material, 123.0);
        assert_eq!(overlay.cleaner.passes, 0);
        overlay.synchronize_screens(&[monitor(0)]);
        overlay.tick_cleaner(0.02);
        assert!(overlay.cleaner.active);
        assert!((overlay.cleaner.x - 305.2).abs() < 0.01);
        assert_eq!(overlay.cleaner.material, 123.0);
    }

    #[test]
    fn removed_or_resized_monitor_refunds_the_active_snowball_loan_once() {
        use crate::seasonal::easter::EasterEggs;
        for resize in [false, true] {
            let mut overlay = WeatherOverlay::new();
            overlay.set_season(Season::Winter);
            overlay.synchronize_screens(&[monitor(0), monitor(800)]);
            overlay.cleaner.active = true;
            overlay.cleaner.material = 4000.0;
            let pet = Some(Pet {
                x: 250.0,
                y: 560.0,
                width: 64.0,
                height: 40.0,
                facing: 1,
                available: true,
                grounded: true,
                on_ledge: false,
            });
            let mut caught = false;
            for seed in 0..100 {
                let eggs = &mut overlay.screens[0].scene.easter;
                *eggs = EasterEggs::new(seed);
                if eggs
                    .encounter(
                        Season::Winter,
                        pet,
                        800.0,
                        560.0,
                        &mut overlay.cleaner,
                        180.0,
                    )
                    .is_some()
                {
                    caught = true;
                    break;
                }
            }
            assert!(caught);
            assert!(overlay.cleaner.material < 4000.0);
            let mut requested = vec![monitor(800)];
            if resize {
                let mut changed = monitor(0);
                changed.work_area.bottom -= 10;
                requested.push(changed);
            }
            overlay.synchronize_screens(&requested);
            assert!((overlay.cleaner.material - 4000.0).abs() < 0.01);
            assert!(overlay
                .screens
                .iter()
                .all(|s| s.scene.easter.active().is_none()));
            overlay.synchronize_screens(&requested);
            assert!((overlay.cleaner.material - 4000.0).abs() < 0.01);
        }
    }

    #[test]
    fn cursor_segments_reach_each_crossed_monitor_without_endpoint_contact() {
        let rect = monitor(0).work_area;
        assert!(pointer_crosses_screen(
            rect,
            Pointer {
                x: 1000.0,
                y: 300.0,
                dx: 1200.0,
                ..Pointer::default()
            }
        ));
        assert!(!pointer_crosses_screen(
            rect,
            Pointer {
                x: 1000.0,
                y: 900.0,
                dx: 1200.0,
                ..Pointer::default()
            }
        ));
        assert!(!pointer_crosses_screen(
            rect,
            Pointer {
                x: f32::NAN,
                ..Pointer::default()
            }
        ));
    }

    #[test]
    fn native_season_overlays_render_without_capturing_desktop_input() {
        let mut overlay = WeatherOverlay::new();
        let mut screen = monitor(0);
        screen.busy = false;
        screen.work_area = Rect {
            left: 0,
            top: 0,
            right: 320,
            bottom: 240,
        };
        for season in [
            Season::Winter,
            Season::Spring,
            Season::Summer,
            Season::Autumn,
        ] {
            overlay.set_season(season);
            overlay.tick(0.02, &[screen], None, None);
            let layer = overlay.screens[0]
                .layer
                .as_ref()
                .expect("create native seasonal DIB and window");
            assert_eq!((layer.width, layer.height), (320, 240));
            let style = unsafe { GetWindowLongW(layer.hwnd, GWL_EXSTYLE) as u32 };
            assert_ne!(style & WS_EX_TRANSPARENT.0, 0);
            assert_ne!(style & WS_EX_NOACTIVATE.0, 0);
        }
        overlay.set_season(Season::Off);
        assert!(overlay.screens.is_empty());
        assert!(!overlay.active());
    }

    #[test]
    fn invalid_monitors_are_skipped_and_saved_rewards_stay_bounded() {
        let mut overlay = WeatherOverlay::new();
        overlay.restore_rewards([u32::MAX; 4]);
        assert_eq!(overlay.reward_counts(), [12, 0, 0, 0]);
        overlay.set_season(Season::Spring);
        let mut invalid = monitor(0);
        invalid.work_area.right = invalid.work_area.left;
        assert!(overlay.tick(0.02, &[invalid], None, None).is_none());
        assert!(overlay.screens.is_empty());
        assert_eq!(overlay.reward_counts().iter().sum::<u32>(), 12);
    }
}

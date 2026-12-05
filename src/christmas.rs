//! One Christmas scene shared by the whole virtual desktop.
//!
//! This module owns object identity, physical coordinates and seasonal state.
//! Windows only supply monitor rectangles, mouse positions and pet events.

use crate::seasonal::{SnowLoad, SnowProfile};
use crate::shell::Rect;
use crate::sprites::{self, PresentStyle, PropKind, TreeDecor};

pub type DecorationId = u32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChristmasTarget {
    pub id: DecorationId,
    pub kind: PropKind,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub tree: TreeDecor,
    pub present_open: bool,
    pub santa_gift: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeTask {
    Ornaments,
    Garland,
    Topper,
    Lights,
    Palette,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChristmasAction {
    Greet,
    OpenPresent,
    Move,
    Decorate(TreeTask),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChristmasEvent {
    pub id: DecorationId,
    pub action: ChristmasAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub bounds: Rect,
    pub work_area: Rect,
    pub busy: bool,
}

const GRAVITY: f32 = 1500.0;
const TERMINAL_SPEED: f32 = 3200.0;
const PHYSICS_STEP: f32 = 0.017;
const MAX_TICK: f32 = 0.5;
/// Desktop snowmen keep their shape for two minutes, then melt over one minute.
pub const SNOWMAN_MELT_DELAY: f64 = 120.0;
pub const SNOWMAN_MELT_DURATION: f64 = 60.0;
/// Opened presents stay visible for twenty seconds, then leave the scene.
pub const PRESENT_LIFETIME: f32 = 20.0;
/// Santa's unopened deliveries age out after two minutes.
const DELIVERED_PRESENT_LIFETIME: f32 = 120.0;
const DELIVERED_PRESENT_FADE: f32 = 20.0;
const PRESENT_FADE: f32 = 5.0;
const PRESENT_OPENING: f32 = 0.35;
const PRESENT_CONFETTI: f32 = 0.85;
const REACTION_TIME: f32 = 3.2;
const MAX_THROW_SPEED: f32 = 2400.0;

/// A visible window top from the same exposed-edge query used by the pet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LandingSurface {
    pub key: usize,
    pub left: f32,
    pub right: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Landing {
    pub id: DecorationId,
    pub surface: usize,
}

/// Recent cursor motion, in desktop pixels per second, independent of mouse event rate.
pub struct ThrowGesture {
    position: (f32, f32),
    sampled_at: f64,
    moved_at: f64,
    velocity: (f32, f32),
}

impl ThrowGesture {
    pub fn new(position: (f32, f32), now: f64) -> Self {
        Self {
            position,
            sampled_at: now,
            moved_at: now,
            velocity: (0.0, 0.0),
        }
    }

    pub fn sample(&mut self, position: (f32, f32), now: f64) {
        if !finite_point(position) || !now.is_finite() || now <= self.sampled_at {
            return;
        }
        let elapsed = now - self.sampled_at;
        if elapsed < 0.008 {
            return;
        }
        let dx = position.0 - self.position.0;
        let dy = position.1 - self.position.1;
        if dx.abs() + dy.abs() > 0.25 {
            let weight = if elapsed > 0.12 {
                1.0
            } else {
                1.0 - (-elapsed as f32 / 0.025).exp()
            };
            let vx = dx / elapsed as f32;
            let vy = dy / elapsed as f32;
            self.velocity.0 += (vx - self.velocity.0) * weight;
            self.velocity.1 += (vy - self.velocity.1) * weight;
            self.moved_at = now;
        }
        self.position = position;
        self.sampled_at = now;
    }

    pub fn velocity(&self, now: f64) -> (f32, f32) {
        if !now.is_finite() || now - self.moved_at > 0.12 {
            return (0.0, 0.0);
        }
        let speed = self.velocity.0.hypot(self.velocity.1);
        if speed < 90.0 || !speed.is_finite() {
            return (0.0, 0.0);
        }
        let factor = (MAX_THROW_SPEED / speed).min(1.0);
        (self.velocity.0 * factor, self.velocity.1 * factor)
    }
}

#[derive(Clone, Copy)]
struct PhysicsProfile {
    /// Relative heft controls how much of a hand's impulse becomes launch speed.
    mass: f32,
    gravity: f32,
    terminal_speed: f32,
    bounce: f32,
    air_drag: f32,
    ground_drag: f32,
    landing_retention: f32,
}

fn physics_profile(kind: PropKind) -> PhysicsProfile {
    let (mass, gravity, terminal_speed, bounce, air_drag, ground_drag, landing_retention) =
        match kind {
            PropKind::ChristmasTree => (4.0, 2100.0, 2600.0, 0.02, 1.8, 12.0, 0.12),
            PropKind::Snowman => (3.4, 2250.0, 2800.0, 0.01, 1.4, 10.0, 0.16),
            PropKind::ChristmasPresents => (1.0, 1250.0, 2100.0, 0.22, 0.65, 6.5, 0.40),
            // Loaded runners retain momentum both on the floor and on window tops.
            PropKind::ChristmasSleigh => (2.1, 1500.0, 2450.0, 0.03, 0.18, 0.30, 0.97),
            PropKind::SnowGlobe => (4.8, 2900.0, 3400.0, 0.04, 0.45, 4.2, 0.48),
            PropKind::ChristmasCandle => (2.6, 2450.0, 3000.0, 0.03, 1.1, 9.0, 0.20),
            PropKind::ChristmasBell => (1.8, 1800.0, 2550.0, 0.18, 0.5, 3.5, 0.62),
            PropKind::CandyCane => (0.75, 1350.0, 1950.0, 0.12, 1.5, 5.0, 0.35),
            PropKind::ChristmasStocking => (0.45, 850.0, 1250.0, 0.0, 3.2, 8.0, 0.08),
            PropKind::GingerbreadMan => (0.65, 1600.0, 2200.0, 0.16, 1.8, 7.0, 0.30),
            _ => (1.0, GRAVITY, TERMINAL_SPEED, 0.0, 1.0, 4.0, 0.25),
        };
    PhysicsProfile {
        mass,
        gravity,
        terminal_speed,
        bounce,
        air_drag,
        ground_drag,
        landing_retention,
    }
}

/// Exact displacement under linear drag, independent of the render interval.
fn horizontal_step(velocity: &mut f32, drag: f32, dt: f32) -> f32 {
    let decay = (-drag * dt).exp();
    let distance = *velocity * (1.0 - decay) / drag;
    *velocity *= decay;
    if velocity.abs() < 0.5 {
        *velocity = 0.0;
    }
    distance
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decoration {
    pub id: DecorationId,
    pub kind: PropKind,
    pub x: f32,
    pub y: f32,
    pub scale: i32,
    pub screen: usize,
    pub frame: u8,
    pub tree: TreeDecor,
    pub present_style: PresentStyle,
    /// Resting on a stationary exposed window top; never follows a moving host.
    attached: bool,
    support: Option<LandingSurface>,
    /// Bottom contact on deformable ground snow, independent of window attachment.
    snow_support: Option<f32>,
    /// A shed object must clear its old host before it can land on it again.
    ignored_surface: Option<(usize, f32)>,
    /// Santa's deliveries are session objects, not part of the saved decoration set.
    temporary: bool,
    attached_visible: bool,
    velocity_x: f32,
    velocity_y: f32,
    age: f32,
    /// Wall time is independent of the repeating animation clock.
    snowman_age: f64,
    reaction_left: f32,
    present_left: f32,
    present_opened: bool,
}

impl Decoration {
    pub fn is_opened(&self) -> bool {
        self.present_opened
    }

    /// Fade only gifts with a running lifetime; untouched saved presents stay opaque.
    pub fn present_opacity(&self) -> u8 {
        if self.kind != PropKind::ChristmasPresents || self.present_left <= 0.0 {
            return 255;
        }
        let fade = if self.temporary && !self.present_opened {
            DELIVERED_PRESENT_FADE
        } else {
            PRESENT_FADE
        };
        if self.present_left >= fade {
            255
        } else {
            (self.present_left / fade * 255.0).round().clamp(0.0, 255.0) as u8
        }
    }

    pub fn snowman_melt_stage(&self) -> u8 {
        if self.kind != PropKind::Snowman {
            return 0;
        }
        let progress =
            ((self.snowman_age - SNOWMAN_MELT_DELAY) / SNOWMAN_MELT_DURATION).clamp(0.0, 1.0);
        (progress * f64::from(sprites::SNOWMAN_MELT_STAGES)) as u8
    }

    fn size(&self) -> (f32, f32) {
        let (width, height) = sprites::christmas_prop_size(self.kind).unwrap_or((1, 1));
        (
            width as f32 * self.scale as f32,
            height as f32 * self.scale as f32,
        )
    }

    fn floor(&self, screen: &Screen) -> f32 {
        let (_, height) = self.size();
        (screen.work_area.bottom as f32 - height).max(screen.work_area.top as f32)
    }

    fn falling(&self, screen: &Screen) -> bool {
        let rest_y = self
            .snow_support
            .map_or_else(|| self.floor(screen), |bottom| bottom - self.size().1);
        self.velocity_x.abs() > 0.5
            || (!self.attached && (self.y < rest_y - 0.01 || self.velocity_y.abs() > 0.01))
    }

    fn detach(&mut self, ignored_host: Option<usize>) {
        self.attached = false;
        self.attached_visible = true;
        self.support = None;
        self.snow_support = None;
        self.ignored_surface = ignored_host.map(|key| (key, 0.35));
        // Coordinates and velocity describe the last real contact. Moving the
        // host must not teleport the object, clamp it, or cancel its momentum.
    }

    fn land_horizontal(&mut self, profile: PhysicsProfile, impact: f32, center: f32) {
        if self.kind == PropKind::ChristmasSleigh && self.velocity_x.abs() < 30.0 {
            // Even a nearly vertical drop tips onto the runners. Prefer the
            // existing direction, otherwise skid toward room on the support.
            let direction = if self.velocity_x.abs() > 0.5 {
                self.velocity_x.signum()
            } else if self.x + self.size().0 * 0.5 <= center {
                1.0
            } else {
                -1.0
            };
            self.velocity_x = direction * (impact * 0.12).min(260.0);
        }
        self.velocity_x *= profile.landing_retention;
    }

    fn slide_on_support(&mut self, dt: f32, profile: PhysicsProfile) {
        let Some(surface) = self.support else {
            return;
        };
        self.x += horizontal_step(&mut self.velocity_x, profile.ground_drag, dt);
        let width = self.size().0;
        if self.x < surface.left || self.x + width > surface.right {
            self.detach(Some(surface.key));
        }
    }

    fn clamp_to(&mut self, screen: &Screen) {
        let (width, height) = self.size();
        let area = screen.work_area;
        self.x = self.x.clamp(
            area.left as f32,
            (area.right as f32 - width).max(area.left as f32),
        );
        self.y = self.y.clamp(
            area.top as f32,
            (area.bottom as f32 - height).max(area.top as f32),
        );
        if self.y >= self.floor(screen) {
            self.velocity_y = 0.0;
        }
    }

    fn update_frame(&mut self) {
        // Reduce while still floating point: an age-to-u8 cast would saturate
        // after a few minutes and freeze remote decorations permanently.
        let cycle = |period: f32| ((self.age / period).rem_euclid(4.0)) as u8;
        self.frame = match self.kind {
            PropKind::ChristmasTree => cycle(0.28),
            PropKind::ChristmasPresents if !self.present_opened => 0,
            PropKind::ChristmasPresents
                if self.present_left > PRESENT_LIFETIME - PRESENT_OPENING =>
            {
                1
            }
            PropKind::ChristmasPresents
                if self.present_left > PRESENT_LIFETIME - PRESENT_CONFETTI =>
            {
                2
            }
            PropKind::ChristmasPresents => 3,
            PropKind::Snowman if self.reaction_left > 0.0 => {
                1 + (self.age / 0.35).rem_euclid(2.0) as u8
            }
            PropKind::Snowman => u8::from(self.age % 6.0 < 0.2),
            PropKind::CandyCane if self.reaction_left > 0.0 => 2,
            PropKind::CandyCane => u8::from(self.age % 2.4 < 0.35),
            PropKind::ChristmasBell => cycle(0.2),
            PropKind::ChristmasCandle => cycle(0.12),
            PropKind::ChristmasStocking => cycle(0.55),
            PropKind::GingerbreadMan => cycle(0.4),
            PropKind::SnowGlobe => cycle(0.3),
            PropKind::ChristmasSleigh => cycle(0.45),
            _ => 0,
        };
    }
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    id: DecorationId,
    offset_x: f32,
    offset_y: f32,
}

pub struct Scene {
    screens: Vec<Screen>,
    objects: Vec<Decoration>,
    /// IDs are never reused, even when an object is removed while a pet event
    /// referencing it is still queued.
    next_id: u64,
    scale: i32,
    tree_palette: u8,
    drag: Option<Drag>,
    move_rng: Random,
    snow_loads: Vec<SnowLoad>,
}

impl Scene {
    /// The shell supplies at least one display (including its own fallback).
    pub fn new(screens: Vec<Screen>, scale: i32, seed: u64) -> Scene {
        Self::new_with_kinds(screens, scale, seed, &sprites::CHRISTMAS_SET)
    }

    /// Build a scene from an arbitrary list of winter objects. Repeated kinds
    /// are independent, so a menu can add as many copies as the desktop can
    /// reasonably display.
    pub fn new_with_kinds(
        screens: Vec<Screen>,
        scale: i32,
        seed: u64,
        kinds: &[PropKind],
    ) -> Scene {
        assert!(
            !screens.is_empty(),
            "a Christmas scene needs at least one screen"
        );
        let scale = scale.max(1);
        let objects = kinds
            .iter()
            .enumerate()
            .map(|(index, &kind)| Decoration {
                id: index as DecorationId,
                kind,
                x: 0.0,
                y: 0.0,
                scale,
                screen: 0,
                frame: 0,
                tree: TreeDecor::default(),
                present_style: PresentStyle::from_index(index),
                attached: false,
                support: None,
                snow_support: None,
                ignored_surface: None,
                temporary: false,
                attached_visible: true,
                velocity_x: 0.0,
                velocity_y: 0.0,
                age: (index as f32 * 0.47).rem_euclid(60.0),
                snowman_age: 0.0,
                reaction_left: 0.0,
                present_left: 0.0,
                present_opened: false,
            })
            .collect();
        let mut scene = Scene {
            screens,
            objects,
            next_id: kinds.len() as u64,
            scale,
            tree_palette: 0,
            drag: None,
            move_rng: Random::new(seed ^ 0xA1D3_5EED_9347_0021),
            snow_loads: Vec::new(),
        };
        scene.randomize(seed);
        scene
    }

    pub fn objects(&self) -> &[Decoration] {
        &self.objects
    }

    pub fn screens(&self) -> &[Screen] {
        &self.screens
    }

    pub fn decoration_counts<const N: usize>(&self, kinds: [PropKind; N]) -> [u32; N] {
        let mut counts = [0u32; N];
        for object in &self.objects {
            if let Some(index) = kinds.iter().position(|&kind| kind == object.kind) {
                counts[index] = counts[index].saturating_add(1);
            }
        }
        counts
    }

    pub fn saved_decoration_counts<const N: usize>(&self, kinds: [PropKind; N]) -> [u32; N] {
        let mut counts = [0u32; N];
        for object in self.objects.iter().filter(|object| !object.temporary) {
            if let Some(index) = kinds.iter().position(|&kind| kind == object.kind) {
                counts[index] = counts[index].saturating_add(1);
            }
        }
        counts
    }

    /// A real draggable present delivered by Santa, with the sleigh's initial momentum.
    pub fn drop_present(
        &mut self,
        point: (f32, f32),
        velocity: (f32, f32),
    ) -> Option<DecorationId> {
        if !finite_point(velocity)
            || self.objects.len() >= crate::shell::MAX_WINTER_DECORATIONS as usize
        {
            return None;
        }
        let id = self.add_decoration_near(PropKind::ChristmasPresents, point)?;
        let object = self.objects.iter_mut().find(|object| object.id == id)?;
        object.temporary = true;
        object.present_left = DELIVERED_PRESENT_LIFETIME;
        object.velocity_x = velocity.0.clamp(-MAX_THROW_SPEED, MAX_THROW_SPEED);
        object.velocity_y = velocity.1.clamp(-MAX_THROW_SPEED, MAX_THROW_SPEED);
        Some(id)
    }

    pub fn tree_palette(&self) -> u8 {
        self.tree_palette % sprites::TREE_PALETTE_COUNT
    }

    pub fn set_tree_palette(&mut self, palette: u8) {
        let palette = palette % sprites::TREE_PALETTE_COUNT;
        self.tree_palette = palette;
        for object in &mut self.objects {
            if object.kind == PropKind::ChristmasTree {
                object.tree.palette = palette;
            }
        }
    }

    pub fn add_decoration(&mut self, kind: PropKind) -> Option<DecorationId> {
        if !kind.is_christmas() {
            return None;
        }
        let id = DecorationId::try_from(self.next_id).ok()?;
        self.next_id += 1;
        let screen_index = (self.move_rng.next() as usize) % self.screens.len();
        let area = self.screens[screen_index].work_area;
        let fit = fitting_scale(kind, self.scale, area);
        let (width, height) = sprites::christmas_prop_size(kind).unwrap_or((1, 1));
        let high = (area.right as f32 - width as f32 * fit as f32).max(area.left as f32);
        let x = self.move_rng.range(area.left as f32, high);
        let y = (area.bottom as f32 - height as f32 * fit as f32).max(area.top as f32);
        self.objects.push(Decoration {
            id,
            kind,
            x,
            y,
            scale: fit,
            screen: screen_index,
            frame: 0,
            tree: TreeDecor {
                palette: if kind == PropKind::ChristmasTree {
                    self.tree_palette
                } else {
                    0
                },
                ..TreeDecor::default()
            },
            present_style: PresentStyle::from_index(id as usize),
            attached: false,
            support: None,
            snow_support: None,
            ignored_surface: None,
            temporary: false,
            attached_visible: true,
            velocity_x: 0.0,
            velocity_y: 0.0,
            age: self.move_rng.unit() * 60.0,
            snowman_age: 0.0,
            reaction_left: 0.0,
            present_left: 0.0,
            present_opened: false,
        });
        Some(id)
    }

    /// Adds a winter prop close to a desktop point instead of choosing a random display.
    pub fn add_decoration_near(
        &mut self,
        kind: PropKind,
        point: (f32, f32),
    ) -> Option<DecorationId> {
        if !point.0.is_finite() || !point.1.is_finite() {
            return None;
        }
        let id = self.add_decoration(kind)?;
        let screen_index = nearest_screen(&self.screens, point, 0);
        let screen = self.screens[screen_index];
        let object = self.objects.iter_mut().find(|object| object.id == id)?;
        object.screen = screen_index;
        object.scale = fitting_scale(kind, self.scale, screen.work_area);
        let (width, height) = sprites::christmas_prop_size(kind).unwrap_or((1, 1));
        let width = width as f32 * object.scale as f32;
        let height = height as f32 * object.scale as f32;
        object.x = (point.0 - width * 0.5).clamp(
            screen.bounds.left as f32,
            (screen.bounds.right as f32 - width).max(screen.bounds.left as f32),
        );
        object.y = (point.1 - height).clamp(
            screen.bounds.top as f32,
            (screen.bounds.bottom as f32 - height).max(screen.bounds.top as f32),
        );
        object.velocity_x = 0.0;
        object.velocity_y = 0.0;
        Some(id)
    }

    pub fn remove_decoration(&mut self, id: DecorationId) -> bool {
        let Some(index) = self.objects.iter().position(|object| object.id == id) else {
            return false;
        };
        self.drag = self.drag.filter(|drag| drag.id != id);
        self.objects.remove(index);
        true
    }

    pub fn set_attached_visible(&mut self, id: DecorationId, visible: bool) {
        if let Some(object) = self.objects.iter_mut().find(|object| object.id == id) {
            if object.attached {
                object.attached_visible = visible;
            }
        }
    }

    pub fn can_attach_to_window(&self, id: DecorationId) -> bool {
        self.objects
            .iter()
            .any(|object| object.id == id && object.kind.is_christmas())
    }

    pub fn set_attached(&mut self, id: DecorationId, attached: bool) -> bool {
        let Some(object) = self.objects.iter_mut().find(|object| object.id == id) else {
            return false;
        };
        if attached && !object.kind.is_christmas() {
            return false;
        }
        if attached {
            object.attached = true;
            object.attached_visible = true;
            object.support = None;
            object.snow_support = None;
            object.ignored_surface = None;
            object.velocity_x = 0.0;
            object.velocity_y = 0.0;
            self.drag = self.drag.filter(|drag| drag.id != id);
        } else {
            object.detach(object.support.map(|surface| surface.key));
        }
        true
    }

    /// Lose a native host in place; the same moving host cannot immediately
    /// catch the object again. Other lower windows remain valid landing places.
    pub fn detach_from_window(&mut self, id: DecorationId, host: usize) -> bool {
        let Some(object) = self.objects.iter_mut().find(|object| object.id == id) else {
            return false;
        };
        object.detach(Some(host));
        true
    }

    pub fn is_attached(&self, id: DecorationId) -> bool {
        self.objects
            .iter()
            .any(|object| object.id == id && object.attached)
    }

    /// Refresh only the exposed contact segment, never translate with its host.
    pub fn set_attached_surface(&mut self, id: DecorationId, surface: LandingSurface) {
        if let Some(object) = self.objects.iter_mut().find(|object| object.id == id) {
            if object.attached {
                object.support = Some(surface);
                object.attached_visible = true;
            }
        }
    }

    /// Place an attached sprite at an explicit desktop coordinate.
    pub fn set_attached_position(&mut self, id: DecorationId, screen: usize, x: f32, y: f32) {
        if !x.is_finite() || !y.is_finite() || screen >= self.screens.len() {
            return;
        }
        if let Some(object) = self.objects.iter_mut().find(|object| object.id == id) {
            if object.attached {
                object.screen = screen;
                object.x = x;
                object.y = y;
                object.velocity_x = 0.0;
                object.velocity_y = 0.0;
                object.attached_visible = true;
            }
        }
    }

    /// The pet carries an item to a nearby spot and sets it directly on the floor.
    pub fn move_decoration(&mut self, id: DecorationId) -> bool {
        let Some(index) = self.objects.iter().position(|object| object.id == id) else {
            return false;
        };
        let screen_index = self.objects[index].screen.min(self.screens.len() - 1);
        let area = self.screens[screen_index].work_area;
        let (width, height) = self.objects[index].size();
        let old_x = self.objects[index].x;
        let low = (old_x - 240.0).max(area.left as f32);
        let high = (old_x + 240.0).min((area.right as f32 - width).max(area.left as f32));
        let x = if high > low {
            self.move_rng.range(low, high)
        } else {
            old_x.clamp(
                area.left as f32,
                (area.right as f32 - width).max(area.left as f32),
            )
        };
        let floor = (area.bottom as f32 - height).max(area.top as f32);
        let object = &mut self.objects[index];
        object.detach(None);
        object.screen = screen_index;
        object.x = x;
        object.y = floor;
        object.velocity_x = 0.0;
        object.velocity_y = 0.0;
        object.reaction_left = REACTION_TIME;
        object.update_frame();
        true
    }

    /// Keep every object, its identity and seasonal state across display changes.
    /// If enumeration temporarily returns no displays, retain the last geometry.
    pub fn refresh_screens(&mut self, screens: Vec<Screen>, scale: i32) {
        self.end_drag();
        if screens.is_empty() {
            return;
        }
        let scale = scale.max(1);
        let old_screens = std::mem::replace(&mut self.screens, screens);
        let changed_scale = scale != self.scale;
        self.scale = scale;
        for object in &mut self.objects {
            let old = old_screens.get(object.screen);
            let retained = old.and_then(|old| {
                self.screens
                    .iter()
                    .position(|screen| screen.bounds == old.bounds)
            });
            let (width, height) = object.size();
            let screen = retained.unwrap_or_else(|| {
                nearest_screen(
                    &self.screens,
                    (object.x + width / 2.0, object.y + height / 2.0),
                    0,
                )
            });
            object.screen = screen;
            let fit = fitting_scale(object.kind, scale, self.screens[screen].work_area);
            if object.attached {
                object.scale = fit;
                object.velocity_y = 0.0;
                continue;
            }
            // Each object keeps the pet's scale, limited only by its own display fit.
            object.scale = fit;
            if retained.is_none()
                || changed_scale
                || old.is_some_and(|old| old.work_area != self.screens[screen].work_area)
            {
                object.snow_support = None;
                object.velocity_y = 0.0;
            }
            object.clamp_to(&self.screens[screen]);
        }
    }

    /// Shuffle one global set across the displays without changing IDs, tree
    /// decorations or a present's open/recovery state.
    pub fn randomize(&mut self, seed: u64) {
        self.end_drag();
        let mut random = Random::new(seed);
        let mut screens: Vec<_> = (0..self.screens.len()).collect();
        random.shuffle(&mut screens);
        let mut order: Vec<_> = self
            .objects
            .iter()
            .enumerate()
            .filter_map(|(index, object)| (!object.attached).then_some(index))
            .collect();
        random.shuffle(&mut order);
        for (slot, &index) in order.iter().enumerate() {
            self.objects[index].screen = screens[slot % screens.len()];
            self.objects[index].snow_support = None;
            self.objects[index].velocity_y = 0.0;
        }
        for screen_index in 0..self.screens.len() {
            let group: Vec<_> = order
                .iter()
                .copied()
                .filter(|&index| {
                    !self.objects[index].attached && self.objects[index].screen == screen_index
                })
                .collect();
            if group.is_empty() {
                continue;
            }
            let area = self.screens[screen_index].work_area;
            let available = (area.right as f32 - area.left as f32).max(1.0);
            // Adding more decorations must not resize the existing ones. Only
            // reduce an individual sprite if it cannot fit on this display.
            for &index in &group {
                let object = &mut self.objects[index];
                object.scale = fitting_scale(object.kind, self.scale, area);
            }
            let used: f32 = group
                .iter()
                .map(|&index| self.objects[index].size().0)
                .sum();
            if used <= available {
                let room = available - used;
                let gap = (self.scale as f32 * 2.0).min(room / (group.len() + 1) as f32);
                let free = (room - gap * (group.len() + 1) as f32).max(0.0);
                let weights: Vec<_> = (0..=group.len()).map(|_| random.unit() + 0.05).collect();
                let weight_sum: f32 = weights.iter().sum();
                let mut x = area.left as f32 + gap + free * weights[0] / weight_sum;
                for (slot, &index) in group.iter().enumerate() {
                    let object = &mut self.objects[index];
                    object.x = x;
                    object.y = object.floor(&self.screens[screen_index]);
                    object.clamp_to(&self.screens[screen_index]);
                    object.update_frame();
                    x += object.size().0 + gap + free * weights[slot + 1] / weight_sum;
                }
            } else {
                // A crowded display may not fit one row at the normal size.
                // Preserve each object's size and choose the least crowded of
                // a bounded number of possible floor positions.
                let mut occupied: Vec<(f32, f32)> = Vec::new();
                for &index in &group {
                    let object = &mut self.objects[index];
                    let width = object.size().0;
                    let low = area.left as f32;
                    let high = (area.right as f32 - width).max(low);
                    let mut chosen = low;
                    let mut best_overlap = f32::INFINITY;
                    for _ in 0..48 {
                        let candidate = random.range(low, high);
                        let overlap: f32 = occupied
                            .iter()
                            .map(|&(left, right)| {
                                (candidate + width).min(right) - candidate.max(left)
                            })
                            .map(|overlap| overlap.max(0.0))
                            .sum();
                        if overlap < best_overlap {
                            chosen = candidate;
                            best_overlap = overlap;
                        }
                        if overlap <= 0.0 {
                            break;
                        }
                    }
                    object.x = chosen;
                    object.y = object.floor(&self.screens[screen_index]);
                    object.clamp_to(&self.screens[screen_index]);
                    object.update_frame();
                    occupied.push((object.x, object.x + width));
                }
            }
        }
    }

    pub fn set_busy(&mut self, bounds: Rect, busy: bool) {
        for screen in &mut self.screens {
            if screen.bounds == bounds {
                screen.busy = busy;
            }
        }
    }

    /// Advance every object's animation, even when the pet is on another screen.
    /// Hidden screens use the same bounded physics as visible screens.
    pub fn tick(&mut self, dt: f32) {
        self.tick_with_surfaces(dt, &[]);
    }

    /// Advance real lifetimes separately from bounded motion, even while the scene is hidden.
    pub fn advance_lifetimes(&mut self, elapsed: f32) -> bool {
        if !elapsed.is_finite() || elapsed <= 0.0 {
            return false;
        }
        for object in &mut self.objects {
            if object.kind == PropKind::Snowman {
                object.snowman_age += f64::from(elapsed);
            }
            if object.present_opened || object.temporary {
                object.present_left = (object.present_left - elapsed).max(0.0);
            }
        }
        let before = self.objects.len();
        self.objects.retain(|object| {
            !((object.kind == PropKind::Snowman
                && object.snowman_age >= SNOWMAN_MELT_DELAY + SNOWMAN_MELT_DURATION)
                || ((object.present_opened || object.temporary) && object.present_left <= 0.0))
        });
        if self
            .drag
            .is_some_and(|drag| !self.objects.iter().any(|object| object.id == drag.id))
        {
            self.drag = None;
        }
        before != self.objects.len()
    }

    /// A combined simulation step for callers without a separate wall-time lifecycle.
    pub fn tick_with_surfaces(&mut self, dt: f32, surfaces: &[LandingSurface]) -> Vec<Landing> {
        self.tick_with_snow(dt, surfaces, &[])
    }

    /// Use the same immutable snow surface as the pet and native seasonal overlay.
    pub fn tick_with_snow(
        &mut self,
        dt: f32,
        surfaces: &[LandingSurface],
        snow: &[SnowProfile],
    ) -> Vec<Landing> {
        self.advance_lifetimes(dt);
        self.tick_physics_with_snow(dt, surfaces, snow)
    }

    /// Correct settled contacts after the overlay applies this frame's small loads.
    /// A falling, held or window-supported object keeps its physical coordinates.
    pub fn follow_snow(&mut self, snow: &[SnowProfile]) {
        let dragged = self.dragging();
        for object in &mut self.objects {
            if dragged == Some(object.id) || object.attached {
                continue;
            }
            let screen = &self.screens[object.screen];
            let (_, height) = object.size();
            let bottom = object.y + height;
            if let Some(old) = object.snow_support {
                let next = ground_snow(screen, object.x + object.size().0 * 0.5, height, snow);
                let target = next.unwrap_or(screen.work_area.bottom as f32);
                if object.velocity_y.abs() <= 0.01 && target - old <= snow_step_height(object) {
                    object.y = target - height;
                    object.snow_support = next;
                } else {
                    object.snow_support = None;
                }
            } else if object.velocity_y.abs() <= 0.01
                && (bottom - screen.work_area.bottom as f32).abs() <= 0.02
            {
                if let Some(surface) =
                    ground_snow(screen, object.x + object.size().0 * 0.5, height, snow)
                {
                    // Snow accumulating under a resting object carries it upward.
                    object.y = surface - height;
                    object.snow_support = Some(surface);
                }
            }
        }
    }

    /// Loads are consumed once; a stationary decoration does not excavate snow.
    pub fn take_snow_loads(&mut self) -> Vec<SnowLoad> {
        std::mem::take(&mut self.snow_loads)
    }

    pub fn needs_window_surfaces(&self) -> bool {
        self.objects.iter().any(|object| {
            let screen = &self.screens[object.screen];
            !screen.busy && self.dragging() != Some(object.id) && object.falling(screen)
        })
    }

    /// Swept bottom-edge contacts catch even a fast throw between rendered frames.
    /// Window tops are one-way: objects pass up through them and settle on descent.
    pub fn tick_physics(&mut self, dt: f32, surfaces: &[LandingSurface]) -> Vec<Landing> {
        self.tick_physics_with_snow(dt, surfaces, &[])
    }

    fn tick_physics_with_snow(
        &mut self,
        dt: f32,
        surfaces: &[LandingSurface],
        snow: &[SnowProfile],
    ) -> Vec<Landing> {
        let mut landed = Vec::new();
        self.snow_loads.clear();
        self.follow_snow(snow);
        if !dt.is_finite() || dt <= 0.0 {
            return landed;
        }
        let dt = dt.min(MAX_TICK);
        let dragged = self.dragging();
        for object in &mut self.objects {
            object.age = (object.age + dt).rem_euclid(60.0);
            object.reaction_left = (object.reaction_left - dt).max(0.0);
            object.update_frame();
            let ignored_host = object.ignored_surface.map(|(key, _)| key);
            if let Some((key, left)) = object.ignored_surface {
                object.ignored_surface = (left > dt).then_some((key, left - dt));
            }
            if dragged == Some(object.id) {
                continue;
            }
            let profile = physics_profile(object.kind);
            if object.attached {
                object.snow_support = None;
                object.slide_on_support(dt, profile);
                continue;
            }
            let screen = &self.screens[object.screen];
            let floor = object.floor(screen);
            let (width, height) = object.size();
            let low_x = screen.work_area.left as f32;
            let high_x = (screen.work_area.right as f32 - width).max(low_x);
            if object.snow_support.is_none() && object.velocity_y >= 0.0 && !screen.busy {
                if let Some(surface) = ground_snow(screen, object.x + width * 0.5, height, snow)
                    .filter(|surface| object.y <= *surface && object.y + height > *surface)
                {
                    // A released sprite may already overlap the soft surface.
                    // Resolve that contact before gravity can pull it through.
                    object.y = surface - height;
                    object.velocity_y = 0.0;
                    object.velocity_x *= profile.landing_retention * 0.55;
                    object.snow_support = Some(surface);
                    self.snow_loads.push(SnowLoad {
                        x: object.x + width * 0.5,
                        y: surface,
                        width,
                        fraction: 0.08,
                    });
                }
            }
            if (object.snow_support.is_some() || object.y >= floor - 0.01)
                && object.velocity_y.abs() < 0.01
            {
                let old_x = object.x;
                let old_bottom = object.y + height;
                let moved = horizontal_step(&mut object.velocity_x, profile.ground_drag, dt);
                object.x = (old_x + moved).clamp(low_x, high_x);
                if object.x != old_x + moved {
                    object.velocity_x = 0.0;
                }
                let mut snow_bottom = ground_snow(screen, object.x + width * 0.5, height, snow);
                let mut bottom = snow_bottom.unwrap_or(screen.work_area.bottom as f32);
                let step_height = snow_step_height(object);
                if old_bottom - bottom > step_height {
                    // Runners cannot teleport up the side of a steep snow bank.
                    object.x = old_x;
                    object.velocity_x = 0.0;
                    snow_bottom = ground_snow(screen, object.x + width * 0.5, height, snow);
                    bottom = snow_bottom.unwrap_or(screen.work_area.bottom as f32);
                }
                if bottom - old_bottom > step_height {
                    object.snow_support = None;
                    // Keep the old elevation, then fall normally on the next tick.
                    continue;
                }
                object.y = bottom - height;
                object.velocity_y = 0.0;
                object.snow_support = snow_bottom;
                if snow_bottom.is_some() && (object.x - old_x).abs() > 0.1 {
                    self.snow_loads.push(SnowLoad {
                        x: object.x + width * 0.5,
                        y: bottom,
                        width,
                        fraction: (dt * 0.04).min(0.004),
                    });
                }
                continue;
            }
            object.snow_support = None;
            let mut remaining = dt;
            while remaining > 0.0 {
                let step = remaining.min(PHYSICS_STEP);
                remaining -= step;
                let gravity = profile.gravity * object.scale as f32;
                let old_x = object.x;
                let old_bottom = object.y + height;
                let moved_x =
                    object.x + horizontal_step(&mut object.velocity_x, profile.air_drag, step);
                object.x = moved_x.clamp(low_x, high_x);
                if object.x != moved_x {
                    object.velocity_x = 0.0;
                }
                let accelerate =
                    ((profile.terminal_speed - object.velocity_y) / gravity).clamp(0.0, step);
                object.y += object.velocity_y * accelerate
                    + 0.5 * gravity * accelerate * accelerate
                    + profile.terminal_speed * (step - accelerate);
                object.velocity_y =
                    (object.velocity_y + gravity * step).min(profile.terminal_speed);
                let bottom = object.y + height;
                let snow_contact = if !screen.busy && object.velocity_y >= 0.0 {
                    crossed_snow(
                        screen,
                        height,
                        snow,
                        (old_x + width * 0.5, old_bottom),
                        (object.x + width * 0.5, bottom),
                    )
                } else {
                    None
                };
                if !screen.busy && bottom >= old_bottom && object.velocity_y >= 0.0 {
                    let margin = (width * 0.2).min(18.0);
                    let contact = surfaces
                        .iter()
                        .filter_map(|surface| {
                            if ignored_host == Some(surface.key)
                                || !surface.left.is_finite()
                                || !surface.right.is_finite()
                                || !surface.y.is_finite()
                                || surface.right - surface.left < width
                                || surface.y - height < screen.work_area.top as f32
                                || surface.y > screen.work_area.bottom as f32
                                || surface.left < low_x
                                || surface.right > screen.work_area.right as f32
                                || old_bottom > surface.y + 0.01
                                || bottom < surface.y
                                || snow_contact.is_some_and(|(_, snow_y)| surface.y > snow_y)
                            {
                                return None;
                            }
                            let fraction = ((surface.y - old_bottom)
                                / (bottom - old_bottom).max(0.001))
                            .clamp(0.0, 1.0);
                            let x = old_x + (object.x - old_x) * fraction;
                            (x >= surface.left - margin && x + width <= surface.right + margin)
                                .then_some((surface, x.clamp(surface.left, surface.right - width)))
                        })
                        .min_by(|(a, _), (b, _)| a.y.total_cmp(&b.y));
                    if let Some((surface, x)) = contact {
                        object.x = x;
                        object.y = surface.y - height;
                        object.land_horizontal(
                            profile,
                            object.velocity_y,
                            (surface.left + surface.right) * 0.5,
                        );
                        object.velocity_y = 0.0;
                        object.attached = true;
                        object.attached_visible = true;
                        object.support = Some(*surface);
                        object.snow_support = None;
                        object.ignored_surface = None;
                        object.slide_on_support(remaining, profile);
                        landed.push(Landing {
                            id: object.id,
                            surface: surface.key,
                        });
                        break;
                    }
                }
                if let Some((center_x, surface)) = snow_contact {
                    object.x = (center_x - width * 0.5).clamp(low_x, high_x);
                    object.y = surface - height;
                    object.velocity_y = 0.0;
                    object.velocity_x *= profile.landing_retention * 0.55;
                    if object.velocity_x.abs() < 0.5 {
                        object.velocity_x = 0.0;
                    }
                    object.snow_support = Some(surface);
                    self.snow_loads.push(SnowLoad {
                        x: object.x + width * 0.5,
                        y: surface,
                        width,
                        fraction: 0.08,
                    });
                    break;
                }
                if object.y >= floor {
                    object.y = floor;
                    object.snow_support = None;
                    object.land_horizontal(
                        profile,
                        object.velocity_y,
                        (low_x + high_x + width) * 0.5,
                    );
                    let rebound_speed = object.velocity_y * profile.bounce;
                    if rebound_speed > 24.0 * object.scale as f32 {
                        object.velocity_y = -rebound_speed;
                    } else {
                        object.velocity_y = 0.0;
                    }
                    if object.velocity_y == 0.0 && object.velocity_x.abs() < 0.05 {
                        object.velocity_x = 0.0;
                    }
                    break;
                }
            }
        }
        self.objects.retain(|object| {
            !((object.present_opened || object.temporary) && object.present_left <= 0.0)
        });
        if self
            .drag
            .is_some_and(|drag| !self.objects.iter().any(|object| object.id == drag.id))
        {
            self.drag = None;
        }
        landed.retain(|landing| {
            self.objects.iter().any(|object| {
                object.id == landing.id
                    && object.attached
                    && object
                        .support
                        .is_some_and(|surface| surface.key == landing.surface)
            })
        });
        landed
    }

    /// Only settled objects on the pet's current, unoccupied display can be
    /// visited. Several targets of the same kind retain their distinct IDs.
    pub fn targets(&self, bounds: Rect) -> Vec<ChristmasTarget> {
        self.objects
            .iter()
            .filter_map(|object| {
                let screen = &self.screens[object.screen];
                if screen.bounds != bounds
                    || screen.busy
                    || self.dragging() == Some(object.id)
                    || object.falling(screen)
                {
                    return None;
                }
                if object.attached && !object.attached_visible {
                    return None;
                }
                let (width, height) = object.size();
                Some(ChristmasTarget {
                    id: object.id,
                    kind: object.kind,
                    x: object.x,
                    y: object.y,
                    width,
                    height,
                    tree: object.tree,
                    present_open: object.kind == PropKind::ChristmasPresents
                        && object.present_opened,
                    santa_gift: object.kind == PropKind::ChristmasPresents
                        && object.temporary
                        && !object.present_opened,
                })
            })
            .collect()
    }

    pub fn apply_event(&mut self, event: ChristmasEvent) {
        if event.action == ChristmasAction::Move {
            self.move_decoration(event.id);
            return;
        }
        let Some(object) = self.objects.iter_mut().find(|object| object.id == event.id) else {
            return;
        };
        match event.action {
            ChristmasAction::Greet => object.reaction_left = REACTION_TIME,
            ChristmasAction::OpenPresent if object.kind == PropKind::ChristmasPresents => {
                if !object.present_opened {
                    object.present_opened = true;
                    object.present_left = PRESENT_LIFETIME;
                }
            }
            ChristmasAction::Decorate(task) if object.kind == PropKind::ChristmasTree => {
                match task {
                    TreeTask::Ornaments => {
                        object.tree.ornaments = object.tree.ornaments.saturating_add(1).min(6)
                    }
                    TreeTask::Garland => object.tree.garland = true,
                    TreeTask::Topper => object.tree.topper = true,
                    TreeTask::Lights => object.tree.lights = (object.tree.lights % 4 + 1) % 4,
                    TreeTask::Palette => {
                        object.tree.palette =
                            (object.tree.palette + 1) % sprites::TREE_PALETTE_COUNT
                    }
                }
                object.reaction_left = REACTION_TIME;
            }
            _ => {}
        }
        object.update_frame();
    }

    pub fn begin_drag(&mut self, id: DecorationId, cursor: (f32, f32)) -> bool {
        if !finite_point(cursor) {
            return false;
        }
        let Some(index) = self.objects.iter().position(|object| object.id == id) else {
            return false;
        };
        if self.screens[self.objects[index].screen].busy {
            return false;
        }
        self.end_drag();
        let object = &mut self.objects[index];
        object.detach(None);
        object.velocity_x = 0.0;
        object.velocity_y = 0.0;
        self.drag = Some(Drag {
            id,
            offset_x: cursor.0 - object.x,
            offset_y: cursor.1 - object.y,
        });
        true
    }

    /// Follow the cursor in global desktop coordinates. In particular, do not
    /// clamp to the original monitor before the cursor can reach another one.
    pub fn drag_to(&mut self, cursor: (f32, f32)) {
        if !finite_point(cursor) {
            return;
        }
        let Some(drag) = self.drag else {
            return;
        };
        let Some(object) = self.objects.iter_mut().find(|object| object.id == drag.id) else {
            self.drag = None;
            return;
        };
        object.screen = nearest_screen(&self.screens, cursor, object.screen);
        object.x = cursor.0 - drag.offset_x;
        object.y = cursor.1 - drag.offset_y;
        object.velocity_y = 0.0;
    }

    pub fn end_drag(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        let Some(object) = self.objects.iter_mut().find(|object| object.id == drag.id) else {
            return;
        };
        let screen = &self.screens[object.screen];
        // Keep the grabbed sprite point under the cursor when changing scale;
        // only the final work-area clamp may move it away from that point.
        let old_scale = object.scale as f32;
        let new_scale = fitting_scale(object.kind, self.scale, screen.work_area);
        let ratio = new_scale as f32 / old_scale;
        object.x += drag.offset_x * (1.0 - ratio);
        object.y += drag.offset_y * (1.0 - ratio);
        object.scale = new_scale;
        object.velocity_y = 0.0;
        object.clamp_to(screen);
    }

    pub fn throw_drag(&mut self, velocity: (f32, f32)) {
        let id = self.dragging();
        self.end_drag();
        if !finite_point(velocity) {
            return;
        }
        if let Some(object) =
            id.and_then(|id| self.objects.iter_mut().find(|object| object.id == id))
        {
            let response = physics_profile(object.kind).mass.sqrt().recip();
            object.velocity_x = (velocity.0 * response).clamp(-MAX_THROW_SPEED, MAX_THROW_SPEED);
            object.velocity_y = (velocity.1 * response).clamp(-MAX_THROW_SPEED, MAX_THROW_SPEED);
        }
    }

    pub fn dragging(&self) -> Option<DecorationId> {
        self.drag.map(|drag| drag.id)
    }

    /// A captured object remains visible even when its current display is busy.
    /// The shell should prioritize this over the pet's hidden/idle timer.
    pub fn visible_motion(&self) -> bool {
        self.drag.is_some()
            || self.objects.iter().any(|object| {
                let screen = &self.screens[object.screen];
                !screen.busy && (object.falling(screen) || object.reaction_left > 0.0)
            })
    }
}

fn ground_snow(screen: &Screen, center_x: f32, height: f32, snow: &[SnowProfile]) -> Option<f32> {
    snow.iter()
        .filter(|profile| (profile.floor - screen.work_area.bottom as f32).abs() <= 0.5)
        .filter_map(|profile| profile.snow_surface_at(center_x))
        .filter(|surface| surface.is_finite())
        .min_by(f32::total_cmp)
        .map(|surface| surface.max(screen.work_area.top as f32 + height))
}

fn snow_step_height(object: &Decoration) -> f32 {
    (object.size().1 * 0.12).clamp(6.0, 14.0)
}

/// Sample a complete substep then refine the first descending snow contact.
/// Starting below a bank does not teleport an airborne object to its crest.
fn crossed_snow(
    screen: &Screen,
    height: f32,
    snow: &[SnowProfile],
    from: (f32, f32),
    to: (f32, f32),
) -> Option<(f32, f32)> {
    if snow.is_empty() || to.1 < from.1 || !finite_point(from) || !finite_point(to) {
        return None;
    }
    let point = |t: f32| (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
    let mut previous_t = 0.0;
    let mut previous_gap =
        ground_snow(screen, from.0, height, snow).map(|surface| from.1 - surface);
    for sample in 1..=8 {
        let t = sample as f32 / 8.0;
        let (x, bottom) = point(t);
        let gap = ground_snow(screen, x, height, snow).map(|surface| bottom - surface);
        if previous_gap.is_some_and(|gap| gap <= 0.01) && gap.is_some_and(|gap| gap >= 0.0) {
            let (mut low, mut high) = (previous_t, t);
            for _ in 0..10 {
                let middle = (low + high) * 0.5;
                let (x, bottom) = point(middle);
                if ground_snow(screen, x, height, snow).is_some_and(|surface| bottom >= surface) {
                    high = middle;
                } else {
                    low = middle;
                }
            }
            let (x, _) = point(high);
            return ground_snow(screen, x, height, snow).map(|surface| (x, surface));
        }
        previous_t = t;
        previous_gap = gap;
    }
    None
}

fn fitting_scale(kind: PropKind, desired: i32, area: Rect) -> i32 {
    let (width, height) = sprites::christmas_prop_size(kind).unwrap_or((1, 1));
    let available_width = (area.right as f32 - area.left as f32).max(1.0);
    let available_height = (area.bottom as f32 - area.top as f32).max(1.0);
    desired
        .max(1)
        .min((available_width / width as f32).floor() as i32)
        .min((available_height / height as f32).floor() as i32)
        .max(1)
}

fn finite_point(point: (f32, f32)) -> bool {
    point.0.is_finite() && point.1.is_finite()
}

fn nearest_screen(screens: &[Screen], point: (f32, f32), preferred: usize) -> usize {
    let distance = |rect: Rect| {
        let dx = (rect.left as f32 - point.0)
            .max(0.0)
            .max(point.0 - rect.right as f32);
        let dy = (rect.top as f32 - point.1)
            .max(0.0)
            .max(point.1 - rect.bottom as f32);
        dx * dx + dy * dy
    };
    let mut chosen = preferred.min(screens.len() - 1);
    let mut best = distance(screens[chosen].bounds);
    for (index, screen) in screens.iter().enumerate() {
        let candidate = distance(screen.bounds);
        if candidate < best {
            best = candidate;
            chosen = index;
        }
    }
    chosen
}

struct Random(u64);

impl Random {
    fn new(seed: u64) -> Random {
        let value = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x2545_F491_4F6C_DD1D;
        Random(if value == 0 { 1 } else { value })
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / 16_777_216.0
    }

    fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high.max(low) - low) * self.unit()
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for index in (1..items.len()).rev() {
            let other = (self.next() % (index + 1) as u64) as usize;
            items.swap(index, other);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(left: i32, top: i32, right: i32, bottom: i32) -> Screen {
        Screen {
            bounds: Rect {
                left,
                top,
                right,
                bottom,
            },
            work_area: Rect {
                left,
                top,
                right,
                bottom: bottom - 40,
            },
            busy: false,
        }
    }

    fn settle(scene: &mut Scene) {
        for _ in 0..80 {
            scene.tick(0.1);
        }
    }

    fn assert_inside(scene: &Scene) {
        for object in scene.objects() {
            let area = scene.screens[object.screen].work_area;
            let (width, height) = object.size();
            assert!(object.x.is_finite() && object.y.is_finite());
            assert!(object.x >= area.left as f32);
            assert!(object.y >= area.top as f32);
            assert!(object.x <= (area.right as f32 - width).max(area.left as f32) + 0.001);
            assert!(object.y <= (area.bottom as f32 - height).max(area.top as f32) + 0.001);
        }
    }

    #[test]
    fn only_one_set_exists_regardless_of_display_count() {
        let screens = vec![
            screen(-1920, 0, 0, 1080),
            screen(0, 0, 1920, 1080),
            screen(1920, 0, 3840, 1080),
        ];
        let mut scene = Scene::new(screens.clone(), 6, 1);
        assert_eq!(scene.objects.len(), sprites::CHRISTMAS_SET.len());
        for (index, object) in scene.objects.iter().enumerate() {
            assert_eq!(object.id, index as DecorationId);
            assert_eq!(object.kind, sprites::CHRISTMAS_SET[index]);
        }
        for index in 0..screens.len() {
            let count = scene
                .objects
                .iter()
                .filter(|object| object.screen == index)
                .count();
            assert!((4..=5).contains(&count));
        }
        scene.refresh_screens(vec![screens[1]], 6);
        assert_eq!(scene.objects.len(), sprites::CHRISTMAS_SET.len());
        assert_inside(&scene);
    }

    #[test]
    fn random_layout_is_reproducible_and_floor_footprints_fit_when_room_allows() {
        let screens = vec![screen(0, 0, 1920, 1080)];
        let first = Scene::new(screens.clone(), 6, 23);
        let again = Scene::new(screens.clone(), 6, 23);
        let different = Scene::new(screens, 6, 24);
        assert_eq!(first.objects, again.objects);
        assert_ne!(first.objects, different.objects);
        assert_inside(&first);
        let mut intervals: Vec<_> = first
            .objects
            .iter()
            .map(|object| (object.x, object.x + object.size().0))
            .collect();
        intervals.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        for pair in intervals.windows(2) {
            assert!(pair[0].1 <= pair[1].0 + 0.001);
        }
    }

    #[test]
    fn crowded_layout_keeps_the_normal_size_for_every_decoration() {
        let screens = vec![screen(0, 0, 1280, 720)];
        let mut scene = Scene::new(screens.clone(), 6, 23);
        assert!(scene.objects.iter().all(|object| object.scale == 6));
        assert_inside(&scene);

        for kind in sprites::CHRISTMAS_SET {
            scene.add_decoration(kind).unwrap();
        }
        scene.randomize(24);
        assert!(scene.objects.iter().all(|object| object.scale == 6));
        assert_inside(&scene);

        scene.refresh_screens(screens, 6);
        assert!(scene.objects.iter().all(|object| object.scale == 6));
        assert_inside(&scene);
    }

    #[test]
    fn only_an_individual_display_fit_can_reduce_decoration_size() {
        let screens = vec![screen(0, 0, 160, 160)];
        let mut scene = Scene::new(screens.clone(), 6, 25);
        for object in &scene.objects {
            assert_eq!(
                object.scale,
                fitting_scale(object.kind, 6, screens[0].work_area)
            );
        }
        assert_inside(&scene);
        scene.refresh_screens(vec![screen(0, 0, 1920, 1080)], 6);
        assert!(scene.objects.iter().all(|object| object.scale == 6));
    }

    #[test]
    fn randomized_decorations_start_settled_at_their_own_floor() {
        let scene = Scene::new(
            vec![screen(-1280, -200, 0, 824), screen(0, 100, 1920, 1180)],
            6,
            3,
        );
        assert!(!scene.visible_motion());
        for object in &scene.objects {
            assert_eq!(object.y, object.floor(&scene.screens[object.screen]));
            assert_eq!(object.velocity_y, 0.0);
        }
        assert_inside(&scene);
    }

    #[test]
    fn gravity_retains_fractions_and_is_independent_of_tick_frequency() {
        let screens = vec![screen(0, 0, 1920, 3000)];
        let mut fast = Scene::new(screens.clone(), 6, 4);
        let mut slow = Scene::new(screens, 6, 4);
        for scene in [&mut fast, &mut slow] {
            scene.objects[0].y = 20.25;
            scene.objects[0].velocity_y = 0.0;
        }
        for _ in 0..20 {
            fast.tick(0.01);
        }
        for _ in 0..2 {
            slow.tick(0.1);
        }
        assert!((fast.objects[0].y - slow.objects[0].y).abs() < 0.005);
        assert!(fast.objects[0].y.fract() != 0.0);
        for _ in 0..10 {
            slow.tick(0.5);
        }
        assert!(slow.objects[0].velocity_y <= TERMINAL_SPEED);
    }

    #[test]
    fn drag_crosses_monitors_without_original_screen_clamp() {
        let mut scene = Scene::new(
            vec![screen(0, 0, 1920, 1080), screen(-1600, -100, 0, 900)],
            6,
            5,
        );
        settle(&mut scene);
        let id = scene.objects[0].id;
        let object = scene.objects[0];
        let grab = (object.x + 12.0, object.y + 18.0);
        assert!(scene.begin_drag(id, grab));
        scene.drag_to((-800.0, 50.0));
        assert_eq!(scene.objects[0].screen, 1);
        assert_eq!((scene.objects[0].x, scene.objects[0].y), (-812.0, 32.0));
        let position = (scene.objects[0].x, scene.objects[0].y);
        scene.tick(0.5);
        assert_eq!((scene.objects[0].x, scene.objects[0].y), position);
        assert!(!scene
            .targets(scene.screens[1].bounds)
            .iter()
            .any(|target| target.id == id));
        scene.end_drag();
        assert_eq!(scene.dragging(), None);
        let before = scene.objects[0].y;
        scene.tick(0.1);
        assert!(scene.objects[0].y > before);
        settle(&mut scene);
        assert_inside(&scene);
        assert_eq!(scene.objects[0].id, id);
    }

    #[test]
    fn vertical_drag_uses_the_new_screens_floor() {
        let mut scene = Scene::new(
            vec![screen(0, 0, 1280, 720), screen(0, -1024, 1280, 0)],
            5,
            6,
        );
        let object = scene.objects[0];
        assert!(scene.begin_drag(object.id, (object.x, object.y)));
        scene.drag_to((400.0, -800.0));
        assert_eq!(scene.objects[0].screen, 1);
        scene.end_drag();
        settle(&mut scene);
        assert!(scene.objects[0].y < 0.0);
        assert_eq!(
            scene.objects[0].y,
            scene.objects[0].floor(&scene.screens[1])
        );
    }

    #[test]
    fn gaps_and_busy_screens_do_not_lose_a_captured_object() {
        let mut scene = Scene::new(
            vec![screen(0, 0, 1280, 720), screen(1600, 0, 2880, 720)],
            5,
            7,
        );
        let object = scene.objects[0];
        assert!(scene.begin_drag(object.id, (object.x, object.y)));
        scene.drag_to((1500.0, 100.0));
        assert_eq!(scene.objects[0].screen, 1);
        scene.set_busy(scene.screens[1].bounds, true);
        scene.drag_to((1800.0, 100.0));
        assert_eq!(scene.dragging(), Some(object.id));
        assert!(scene.visible_motion());
        scene.end_drag();
        assert!(!scene
            .targets(scene.screens[1].bounds)
            .iter()
            .any(|target| target.id == object.id));
        assert!(!scene.begin_drag(object.id, (1800.0, 100.0)));
    }

    #[test]
    fn monitor_reorder_preserves_positions_ids_and_seasonal_state() {
        let first = screen(-1920, 0, 0, 1080);
        let second = screen(0, 0, 1920, 1080);
        let mut scene = Scene::new(vec![first, second], 6, 8);
        scene.apply_event(ChristmasEvent {
            id: 0,
            action: ChristmasAction::Decorate(TreeTask::Topper),
        });
        scene.apply_event(ChristmasEvent {
            id: 1,
            action: ChristmasAction::OpenPresent,
        });
        let before = scene.objects.clone();
        scene.refresh_screens(vec![second, first], 6);
        for (old, new) in before.iter().zip(&scene.objects) {
            assert_eq!(old.id, new.id);
            assert_eq!(old.kind, new.kind);
            assert_eq!((old.x, old.y, old.scale), (new.x, new.y, new.scale));
            assert_eq!(old.tree, new.tree);
            assert_eq!(old.present_left, new.present_left);
            assert_eq!(new.screen, 1 - old.screen);
        }
    }

    #[test]
    fn removing_a_display_during_drag_rehomes_instead_of_deleting() {
        let first = screen(0, 0, 1920, 1080);
        let second = screen(-1280, 0, 0, 1024);
        let mut scene = Scene::new(vec![first, second], 6, 9);
        let object = scene.objects[0];
        assert!(scene.begin_drag(object.id, (object.x, object.y)));
        scene.drag_to((-1000.0, 50.0));
        scene.refresh_screens(vec![first], 6);
        assert_eq!(scene.dragging(), None);
        assert_eq!(scene.objects.len(), sprites::CHRISTMAS_SET.len());
        assert!(scene.objects.iter().all(|object| object.screen == 0));
        assert_inside(&scene);
        scene.drag_to((-500.0, 0.0));
        scene.end_drag();
        scene.tick(0.5);
        assert_inside(&scene);
    }

    #[test]
    fn empty_refresh_and_invalid_time_are_safe() {
        let mut scene = Scene::new(vec![screen(0, 0, 1920, 1080)], 6, 10);
        let before = scene.objects.clone();
        scene.refresh_screens(Vec::new(), 0);
        for dt in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            scene.tick(dt);
        }
        assert_eq!(scene.objects, before);
        scene.tick(10.0);
        let after_stall = scene.objects.clone();
        let mut bounded = Scene::new(vec![screen(0, 0, 1920, 1080)], 6, 10);
        bounded.advance_lifetimes(10.0 - MAX_TICK);
        bounded.tick(MAX_TICK);
        assert_eq!(after_stall, bounded.objects);
    }

    #[test]
    fn targets_exclude_remote_falling_busy_and_dragged_objects() {
        let first = screen(0, 0, 1920, 1080);
        let second = screen(-1920, 0, 0, 1080);
        let mut scene = Scene::new(vec![first, second], 6, 11);
        assert!(scene.targets(first.bounds).len() < scene.objects.len());
        settle(&mut scene);
        let local = scene.targets(first.bounds);
        assert!(!local.is_empty());
        assert!(local
            .iter()
            .all(|target| scene.objects[target.id as usize].screen == 0));
        let id = local[0].id;
        assert!(scene.begin_drag(id, (local[0].x, local[0].y)));
        assert!(!scene
            .targets(first.bounds)
            .iter()
            .any(|target| target.id == id));
        scene.end_drag();
        scene.set_busy(first.bounds, true);
        assert!(scene.targets(first.bounds).is_empty());
        assert!(!scene.targets(second.bounds).is_empty());
    }

    #[test]
    fn attached_window_ornaments_remain_visitable_and_movable() {
        let mut scene = Scene::new(vec![screen(0, 0, 1920, 1080)], 6, 120);
        settle(&mut scene);
        let id = scene
            .objects
            .iter()
            .find(|object| object.kind == PropKind::ChristmasBell)
            .unwrap()
            .id;
        assert!(scene.can_attach_to_window(id));
        assert!(scene.set_attached(id, true));
        scene.set_attached_position(id, 0, 300.0, 20.0);
        assert!(scene
            .targets(scene.screens[0].bounds)
            .iter()
            .any(|target| target.id == id));

        assert!(scene.move_decoration(id));
        assert!(!scene.objects[id as usize].attached);
        assert!(scene.objects[id as usize].reaction_left > 0.0);

        for object in &scene.objects {
            assert!(scene.can_attach_to_window(object.id));
        }
    }

    #[test]
    fn every_decoration_can_be_moved_without_losing_tree_state() {
        let mut scene = Scene::new(vec![screen(0, 0, 1920, 1080)], 6, 121);
        settle(&mut scene);
        scene.apply_event(ChristmasEvent {
            id: 0,
            action: ChristmasAction::Decorate(TreeTask::Topper),
        });
        let tree_before = scene.objects[0].tree;
        for object in scene.objects().to_vec() {
            assert!(scene.move_decoration(object.id), "id {}", object.id);
            assert!(!scene.objects[object.id as usize].attached);
        }
        assert_eq!(scene.objects[0].tree, tree_before);
        assert!(!scene.move_decoration(DecorationId::MAX));
    }

    #[test]
    fn detaching_an_ornament_preserves_desktop_position_and_momentum() {
        let mut scene = Scene::new(vec![screen(0, 0, 1920, 1080)], 6, 122);
        let id = scene.objects[0].id;
        assert!(scene.set_attached(id, true));
        scene.set_attached_position(id, 0, 300.25, 200.75);
        scene.objects[0].velocity_x = 275.0;
        scene.objects[0].velocity_y = -40.0;
        let before = scene.objects[0];
        assert!(scene.detach_from_window(id, 17));
        let detached = scene.objects[0];
        assert_eq!((detached.x, detached.y), (before.x, before.y));
        assert_eq!(
            (detached.velocity_x, detached.velocity_y),
            (before.velocity_x, before.velocity_y)
        );
        assert!(!detached.attached);
        assert!(detached.attached_visible);
        assert_eq!(detached.id, before.id);
        assert_eq!(detached.tree, before.tree);
        assert_eq!(detached.present_style, before.present_style);
        scene.tick(0.05);
        assert!(scene.objects[0].x > before.x);
        assert!(scene.objects[0].y > before.y);
    }

    #[test]
    fn tree_tasks_are_bounded_and_survive_randomize_and_rescale() {
        let mut scene = Scene::new(vec![screen(0, 0, 1920, 1080)], 6, 12);
        for _ in 0..100 {
            scene.apply_event(ChristmasEvent {
                id: 0,
                action: ChristmasAction::Decorate(TreeTask::Ornaments),
            });
        }
        for task in [
            TreeTask::Garland,
            TreeTask::Topper,
            TreeTask::Lights,
            TreeTask::Palette,
        ] {
            scene.apply_event(ChristmasEvent {
                id: 0,
                action: ChristmasAction::Decorate(task),
            });
        }
        let tree = scene.objects[0].tree;
        assert_eq!(tree.ornaments, 6);
        assert!(tree.garland && tree.topper);
        assert_eq!((tree.lights, tree.palette), (1, 1));
        scene.randomize(99);
        scene.refresh_screens(vec![screen(-1920, -100, 0, 980)], 4);
        assert_eq!(scene.objects[0].tree, tree);
        for _ in 0..3 {
            scene.apply_event(ChristmasEvent {
                id: 0,
                action: ChristmasAction::Decorate(TreeTask::Lights),
            });
        }
        for _ in 1..sprites::TREE_PALETTE_COUNT {
            scene.apply_event(ChristmasEvent {
                id: 0,
                action: ChristmasAction::Decorate(TreeTask::Palette),
            });
        }
        assert_eq!(
            (scene.objects[0].tree.lights, scene.objects[0].tree.palette),
            (0, 0)
        );
    }

    #[test]
    fn identical_presents_have_independent_timers_across_monitor_changes() {
        let mut scene = Scene::new(
            vec![screen(0, 0, 1920, 1080), screen(-1920, 0, 0, 1080)],
            6,
            13,
        );
        let presents: Vec<_> = scene
            .objects
            .iter()
            .filter(|object| object.kind == PropKind::ChristmasPresents)
            .map(|object| object.id)
            .collect();
        assert!(presents.len() >= 2);
        scene.apply_event(ChristmasEvent {
            id: presents[0],
            action: ChristmasAction::OpenPresent,
        });
        assert_eq!(scene.objects[presents[0] as usize].frame, 1);
        assert_eq!(scene.objects[presents[1] as usize].frame, 0);
        for _ in 0..20 {
            scene.tick(0.5);
        }
        scene.refresh_screens(vec![screen(0, 0, 1920, 1080)], 6);
        let opened = scene
            .objects
            .iter()
            .find(|object| object.id == presents[0])
            .unwrap();
        assert!((opened.present_left - 10.0).abs() < 0.001);
        assert_eq!(opened.frame, 3);
        for _ in 0..19 {
            scene.tick(0.5);
        }
        assert!(scene.objects.iter().any(|object| object.id == presents[0]));
        scene.tick(0.5);
        assert!(!scene.objects.iter().any(|object| object.id == presents[0]));
        let closed = scene
            .objects
            .iter()
            .find(|object| object.id == presents[1])
            .unwrap();
        assert_eq!(closed.frame, 0);
        assert_eq!(closed.present_left, 0.0);
    }

    #[test]
    fn added_copies_have_stable_ids_beyond_the_old_u8_limit() {
        let mut scene = Scene::new_with_kinds(vec![screen(0, 0, 1920, 1080)], 6, 16, &[]);
        let ids: Vec<_> = (0..300)
            .map(|_| scene.add_decoration(PropKind::ChristmasPresents).unwrap())
            .collect();
        assert_eq!(ids.len(), 300);
        assert_eq!(ids[299], 299);
        let survivor_before = *scene
            .objects
            .iter()
            .find(|object| object.id == 299)
            .unwrap();
        assert!(scene.remove_decoration(0));
        assert!(scene.remove_decoration(127));
        assert!(!scene.remove_decoration(127));
        let survivor_after = scene
            .objects
            .iter()
            .find(|object| object.id == 299)
            .unwrap();
        assert_eq!(*survivor_after, survivor_before);
        assert_eq!(scene.add_decoration(PropKind::ChristmasPresents), Some(300));
        assert_eq!(
            scene.decoration_counts([PropKind::ChristmasPresents]),
            [299]
        );
        assert_eq!(scene.add_decoration(PropKind::Ball), None);

        // An old event for a deleted object must not affect the replacement.
        scene.apply_event(ChristmasEvent {
            id: 0,
            action: ChristmasAction::OpenPresent,
        });
        assert!(scene
            .objects
            .iter()
            .all(|object| object.present_left == 0.0));
    }

    #[test]
    fn removal_can_delete_attached_and_captured_objects_without_losing_others() {
        let mut scene = Scene::new(vec![screen(0, 0, 1920, 1080)], 6, 17);
        assert!(scene.set_attached(0, true));
        assert!(scene.remove_decoration(0));
        let object = scene
            .objects
            .iter()
            .find(|object| object.id == 1)
            .copied()
            .unwrap();
        assert!(scene.begin_drag(object.id, (object.x, object.y)));
        assert!(scene.remove_decoration(2));
        assert_eq!(scene.dragging(), Some(object.id));
        assert!(scene.remove_decoration(object.id));
        assert_eq!(scene.dragging(), None);
        assert!(scene.objects.iter().any(|object| object.id == 3));
    }

    #[test]
    fn hidden_window_objects_are_not_visitable_until_the_host_returns() {
        let mut scene = Scene::new(vec![screen(0, 0, 1920, 1080)], 6, 18);
        assert!(scene.set_attached(1, true));
        scene.set_attached_position(1, 0, 500.0, 200.0);
        assert!(scene
            .targets(scene.screens[0].bounds)
            .iter()
            .any(|target| target.id == 1));
        scene.set_attached_visible(1, false);
        assert!(!scene
            .targets(scene.screens[0].bounds)
            .iter()
            .any(|target| target.id == 1));
        scene.set_attached_visible(1, true);
        assert!(scene
            .targets(scene.screens[0].bounds)
            .iter()
            .any(|target| target.id == 1));
    }

    #[test]
    fn a_fast_throw_lands_on_the_first_window_top_it_crosses() {
        let mut scene = Scene::new_with_kinds(
            vec![screen(0, 0, 1920, 1080)],
            4,
            21,
            &[PropKind::ChristmasPresents],
        );
        scene.objects[0].x = 300.0;
        scene.objects[0].y = 100.0;
        scene.objects[0].velocity_x = 500.0;
        scene.objects[0].velocity_y = 2100.0;
        let surfaces = [
            LandingSurface {
                key: 2,
                left: 200.0,
                right: 900.0,
                y: 650.0,
            },
            LandingSurface {
                key: 1,
                left: 200.0,
                right: 900.0,
                y: 350.0,
            },
        ];
        let landed = scene.tick_with_surfaces(0.5, &surfaces);
        assert_eq!(landed, vec![Landing { id: 0, surface: 1 }]);
        let object = scene.objects[0];
        assert!(object.attached);
        assert_eq!(object.y + object.size().1, 350.0);
        assert!(object.velocity_x > 0.0 && object.velocity_x < 500.0);
        assert_eq!(object.velocity_y, 0.0);
        assert!(object.x > 300.0);
        assert!(!scene
            .targets(scene.screens[0].bounds)
            .iter()
            .any(|target| target.id == 0));
        for _ in 0..40 {
            scene.tick_with_surfaces(0.05, &surfaces);
        }
        assert!(scene
            .targets(scene.screens[0].bounds)
            .iter()
            .any(|target| target.id == 0));
    }

    #[test]
    fn upward_throws_pass_through_a_top_and_settle_on_the_way_down() {
        let mut scene = Scene::new_with_kinds(
            vec![screen(0, 0, 1920, 1080)],
            4,
            22,
            &[PropKind::ChristmasPresents],
        );
        let height = scene.objects[0].size().1;
        scene.objects[0].x = 300.0;
        scene.objects[0].y = 400.0 - height;
        scene.objects[0].velocity_y = -1800.0;
        let surfaces = [LandingSurface {
            key: 8,
            left: 200.0,
            right: 900.0,
            y: 300.0,
        }];
        assert!(scene.tick_with_surfaces(0.1, &surfaces).is_empty());
        assert!(!scene.objects[0].attached);
        let mut landed = Vec::new();
        for _ in 0..50 {
            landed.extend(scene.tick_with_surfaces(0.02, &surfaces));
        }
        assert_eq!(landed, vec![Landing { id: 0, surface: 8 }]);
        assert_eq!(scene.objects[0].y + height, 300.0);
    }

    #[test]
    fn narrow_or_unreachable_edges_do_not_catch_a_falling_item() {
        let mut scene = Scene::new_with_kinds(
            vec![screen(0, 0, 1920, 1080)],
            6,
            23,
            &[PropKind::ChristmasTree],
        );
        scene.objects[0].x = 300.0;
        scene.objects[0].y = 50.0;
        let surfaces = [
            LandingSurface {
                key: 1,
                left: 300.0,
                right: 350.0,
                y: 300.0,
            },
            LandingSurface {
                key: 2,
                left: 900.0,
                right: 1300.0,
                y: 400.0,
            },
            LandingSurface {
                key: 3,
                left: 200.0,
                right: 900.0,
                y: 100.0,
            },
        ];
        for _ in 0..30 {
            assert!(scene.tick_with_surfaces(0.1, &surfaces).is_empty());
        }
        assert!(!scene.objects[0].attached);
        assert_eq!(
            scene.objects[0].y,
            scene.objects[0].floor(&scene.screens[0])
        );
    }

    #[test]
    fn releasing_a_gesture_retains_momentum_but_a_paused_cursor_does_not_throw() {
        let mut gesture = ThrowGesture::new((0.0, 0.0), 1.0);
        for i in 1..=10 {
            gesture.sample((i as f32 * 16.0, -i as f32 * 20.0), 1.0 + i as f64 * 0.016);
        }
        let velocity = gesture.velocity(1.16);
        assert!(velocity.0 > 800.0 && velocity.1 < -1000.0);
        assert!(velocity.0.hypot(velocity.1) <= MAX_THROW_SPEED + 0.01);
        assert_eq!(gesture.velocity(1.4), (0.0, 0.0));
        let mut scene = Scene::new_with_kinds(
            vec![screen(0, 0, 1920, 1080)],
            4,
            24,
            &[PropKind::ChristmasPresents],
        );
        let object = scene.objects[0];
        scene.begin_drag(object.id, (object.x, object.y));
        scene.drag_to((500.0, 400.0));
        scene.throw_drag(velocity);
        let before = scene.objects[0];
        scene.tick(0.016);
        assert!(scene.objects[0].x > before.x);
        assert!(scene.objects[0].y < before.y);
        assert_eq!(scene.dragging(), None);
    }

    #[test]
    fn santa_delivery_keeps_a_drag_and_does_not_inflate_saved_counts() {
        let mut scene = Scene::new_with_kinds(
            vec![screen(0, 0, 1920, 1080)],
            4,
            25,
            &[PropKind::ChristmasTree],
        );
        let tree = scene.objects[0];
        scene.begin_drag(tree.id, (tree.x, tree.y));
        let gift = scene.drop_present((600.0, 200.0), (80.0, 40.0)).unwrap();
        assert_eq!(scene.dragging(), Some(tree.id));
        assert_eq!(scene.decoration_counts([PropKind::ChristmasPresents]), [1]);
        assert_eq!(
            scene.saved_decoration_counts([PropKind::ChristmasPresents]),
            [0]
        );
        scene.apply_event(ChristmasEvent {
            id: gift,
            action: ChristmasAction::OpenPresent,
        });
        for _ in 0..39 {
            scene.tick(0.5);
        }
        assert!(scene.objects.iter().any(|object| object.id == gift));
        // Repeated visits must not extend an opened gift's life.
        scene.apply_event(ChristmasEvent {
            id: gift,
            action: ChristmasAction::OpenPresent,
        });
        scene.tick(0.5);
        assert!(!scene.objects.iter().any(|object| object.id == gift));
        assert_eq!(scene.dragging(), Some(tree.id));
    }

    #[test]
    fn delivered_presents_are_new_targets_and_fade_before_expiring() {
        let bounds = screen(0, 0, 1920, 1080);
        let mut scene = Scene::new_with_kinds(vec![bounds], 4, 26, &[]);
        let gift = scene.drop_present((600.0, 1080.0), (0.0, 0.0)).unwrap();
        let target = scene
            .targets(bounds.bounds)
            .into_iter()
            .find(|target| target.id == gift)
            .expect("settled Santa gift is visitable");
        assert!(target.santa_gift);
        assert!(!target.present_open);
        assert_eq!(
            scene.saved_decoration_counts([PropKind::ChristmasPresents]),
            [0]
        );
        assert_eq!(
            scene
                .objects
                .iter()
                .find(|object| object.id == gift)
                .unwrap()
                .present_opacity(),
            255
        );

        scene.advance_lifetimes(101.0);
        let fading = scene
            .objects
            .iter()
            .find(|object| object.id == gift)
            .unwrap();
        assert!(fading.present_opacity() < 255);
        assert!(fading.present_opacity() > 0);
        scene.advance_lifetimes(19.0);
        assert!(!scene.objects.iter().any(|object| object.id == gift));
    }

    #[test]
    fn each_winter_kind_has_its_own_physics_profile() {
        let tree = physics_profile(PropKind::ChristmasTree);
        let present = physics_profile(PropKind::ChristmasPresents);
        let sleigh = physics_profile(PropKind::ChristmasSleigh);
        let globe = physics_profile(PropKind::SnowGlobe);
        let bell = physics_profile(PropKind::ChristmasBell);
        let gingerbread = physics_profile(PropKind::GingerbreadMan);
        assert_ne!(tree.gravity, present.gravity);
        assert_ne!(tree.bounce, present.bounce);
        assert_ne!(present.ground_drag, sleigh.ground_drag);
        assert_ne!(globe.terminal_speed, sleigh.terminal_speed);
        assert_ne!(bell.gravity, gingerbread.gravity);

        let mut scene = Scene::new_with_kinds(
            vec![screen(0, 0, 1920, 3000)],
            6,
            19,
            &[
                PropKind::ChristmasTree,
                PropKind::ChristmasPresents,
                PropKind::ChristmasSleigh,
            ],
        );
        for object in &mut scene.objects {
            object.x = 500.0;
            object.y = 300.0;
            object.velocity_x = 200.0;
            object.velocity_y = 0.0;
        }
        scene.tick(0.1);
        let tree = scene
            .objects
            .iter()
            .find(|object| object.kind == PropKind::ChristmasTree)
            .unwrap();
        let present = scene
            .objects
            .iter()
            .find(|object| object.kind == PropKind::ChristmasPresents)
            .unwrap();
        let sleigh = scene
            .objects
            .iter()
            .find(|object| object.kind == PropKind::ChristmasSleigh)
            .unwrap();
        assert!(tree.velocity_y > present.velocity_y);
        assert!(sleigh.velocity_x > present.velocity_x);
        assert!(tree.velocity_x < present.velocity_x);
    }

    #[test]
    fn a_shed_object_ignores_its_moving_host_but_can_land_on_a_lower_window() {
        let mut scene = Scene::new_with_kinds(
            vec![screen(0, 0, 1920, 1400)],
            4,
            31,
            &[PropKind::ChristmasSleigh],
        );
        let height = scene.objects[0].size().1;
        scene.objects[0].x = 300.0;
        scene.objects[0].y = 400.0 - height;
        scene.objects[0].velocity_x = 220.0;
        assert!(scene.set_attached(0, true));
        scene.objects[0].velocity_x = 220.0;
        let old_host = LandingSurface {
            key: 71,
            left: 200.0,
            right: 1500.0,
            y: 400.0,
        };
        scene.set_attached_surface(0, old_host);
        let before = scene.objects[0];
        assert!(scene.detach_from_window(0, old_host.key));
        assert_eq!(scene.objects[0].x, before.x);
        assert_eq!(scene.objects[0].y, before.y);
        assert_eq!(scene.objects[0].velocity_x, before.velocity_x);
        let surfaces = [
            LandingSurface {
                y: 410.0,
                ..old_host
            },
            LandingSurface {
                key: 83,
                left: 100.0,
                right: 1700.0,
                y: 650.0,
            },
        ];
        assert!(scene.tick_with_surfaces(0.1, &surfaces).is_empty());
        assert!(
            !scene.objects[0].attached,
            "moving host must not catch the shed object"
        );
        assert!(scene.objects[0].x > before.x && scene.objects[0].y > before.y);
        let mut landed = Vec::new();
        for _ in 0..12 {
            landed.extend(scene.tick_with_surfaces(0.025, &surfaces));
        }
        assert_eq!(landed, vec![Landing { id: 0, surface: 83 }]);
        assert_eq!(scene.objects[0].y + height, 650.0);
        assert_eq!(scene.objects[0].id, before.id);
    }

    #[test]
    fn equal_hand_gestures_launch_light_props_farther_than_heavy_ones() {
        let mut scene = Scene::new_with_kinds(
            vec![screen(0, 0, 3000, 2400)],
            4,
            32,
            &[
                PropKind::ChristmasStocking,
                PropKind::ChristmasPresents,
                PropKind::SnowGlobe,
            ],
        );
        for id in 0..3 {
            let object = scene.objects[id];
            assert!(scene.begin_drag(object.id, (object.x, object.y)));
            scene.drag_to((600.0, 700.0));
            scene.throw_drag((900.0, -900.0));
        }
        scene.tick(0.12);
        let [stocking, present, globe] = scene.objects.as_slice() else {
            unreachable!()
        };
        assert!(stocking.x > present.x && present.x > globe.x);
        assert!(stocking.y < present.y && present.y < globe.y);
        assert!(stocking.velocity_y < present.velocity_y && present.velocity_y < globe.velocity_y);
        assert_eq!(
            scene.saved_decoration_counts([
                PropKind::ChristmasStocking,
                PropKind::ChristmasPresents,
                PropKind::SnowGlobe
            ]),
            [1, 1, 1]
        );
    }

    #[test]
    fn a_loaded_sleigh_keeps_sliding_after_floor_and_window_landings() {
        for window_top in [false, true] {
            let mut scene = Scene::new_with_kinds(
                vec![screen(0, 0, 4000, 1600)],
                4,
                33,
                &[PropKind::ChristmasSleigh, PropKind::ChristmasPresents],
            );
            let contact_y = if window_top { 650.0 } else { 1560.0 };
            for object in &mut scene.objects {
                object.x = 400.0;
                object.y = contact_y - object.size().1 - 20.0;
                object.velocity_x = 650.0;
                object.velocity_y = 500.0;
            }
            let surfaces = if window_top {
                vec![LandingSurface {
                    key: 91,
                    left: 100.0,
                    right: 3500.0,
                    y: contact_y,
                }]
            } else {
                Vec::new()
            };
            scene.tick_with_surfaces(0.1, &surfaces);
            let sleigh_start = scene.objects[0].x;
            let present_start = scene.objects[1].x;
            assert_eq!(scene.objects[0].y + scene.objects[0].size().1, contact_y);
            for _ in 0..10 {
                scene.tick_with_surfaces(0.05, &surfaces);
            }
            let slide = scene.objects[0].x - sleigh_start;
            let present_slide = scene.objects[1].x - present_start;
            assert!(
                slide > 200.0,
                "runners must visibly slide, window={window_top}: {slide}"
            );
            assert!(slide > present_slide * 3.0);
            assert!(scene.objects[0].velocity_x > 350.0);
            assert_eq!(scene.objects[0].attached, window_top);
            assert!(
                scene.visible_motion(),
                "window-supported slide needs the lively timer"
            );
        }
    }

    #[test]
    fn a_vertical_sleigh_drop_tips_onto_its_runners_and_skids() {
        for window_top in [false, true] {
            let mut scene = Scene::new_with_kinds(
                vec![screen(0, 0, 3000, 1400)],
                4,
                35,
                &[PropKind::ChristmasSleigh],
            );
            let contact_y = if window_top { 700.0 } else { 1360.0 };
            scene.objects[0].x = 400.0;
            scene.objects[0].y = contact_y - scene.objects[0].size().1 - 100.0;
            let surfaces = if window_top {
                vec![LandingSurface {
                    key: 103,
                    left: 100.0,
                    right: 2500.0,
                    y: contact_y,
                }]
            } else {
                Vec::new()
            };
            for _ in 0..20 {
                scene.tick_with_surfaces(0.025, &surfaces);
            }
            assert!(
                scene.objects[0].x > 435.0,
                "vertical landing should skid, window={window_top}"
            );
            assert!(scene.objects[0].velocity_x > 80.0);
            assert_eq!(scene.objects[0].attached, window_top);
        }
    }

    #[test]
    fn a_sleigh_sliding_off_a_window_keeps_its_speed_and_falls() {
        let mut scene = Scene::new_with_kinds(
            vec![screen(0, 0, 1920, 1400)],
            4,
            34,
            &[PropKind::ChristmasSleigh],
        );
        let surface = LandingSurface {
            key: 101,
            left: 200.0,
            right: 650.0,
            y: 450.0,
        };
        assert!(scene.set_attached(0, true));
        scene.objects[0].x = surface.right - scene.objects[0].size().0 - 5.0;
        scene.objects[0].y = surface.y - scene.objects[0].size().1;
        scene.objects[0].velocity_x = 400.0;
        scene.set_attached_surface(0, surface);
        scene.tick_with_surfaces(0.05, &[surface]);
        assert!(!scene.objects[0].attached);
        assert!(scene.objects[0].velocity_x > 350.0);
        let before = scene.objects[0];
        assert!(scene.tick_with_surfaces(0.05, &[surface]).is_empty());
        assert!(scene.objects[0].x > before.x && scene.objects[0].y > before.y);
    }

    fn snow_profile(left: f32, width: f32, floor: f32, depth: f32) -> SnowProfile {
        let mut field = crate::seasonal::Field::default();
        field.resize(width, floor);
        for column in 0..(width / 6.0).ceil() as usize {
            field.deposit(column as f32 * 6.0 + 3.0, depth);
        }
        field.profile(left, floor).unwrap()
    }

    fn single_snow_decoration(kind: PropKind) -> Scene {
        let mut scene = Scene::new_with_kinds(vec![screen(0, 0, 1200, 840)], 2, 41, &[kind]);
        scene.objects[0].x = 350.0;
        scene
    }

    #[test]
    fn decorations_land_softly_on_snow_and_become_available_targets() {
        for kind in [
            PropKind::ChristmasTree,
            PropKind::SnowGlobe,
            PropKind::ChristmasPresents,
            PropKind::ChristmasSleigh,
        ] {
            let mut scene = single_snow_decoration(kind);
            let snow = vec![snow_profile(0.0, 1200.0, 800.0, 90.0)];
            scene.objects[0].y = 80.0;
            scene.objects[0].velocity_y = 1000.0;
            let mut loads = Vec::new();
            for _ in 0..100 {
                assert!(scene.tick_with_snow(0.025, &[], &snow).is_empty());
                loads.extend(scene.take_snow_loads());
                if scene.objects[0].snow_support.is_some() {
                    break;
                }
            }
            let object = scene.objects[0];
            let center = object.x + object.size().0 * 0.5;
            let surface = snow[0].snow_surface_at(center).unwrap();
            assert!(
                (object.y + object.size().1 - surface).abs() < 0.02,
                "{kind:?}"
            );
            assert_eq!(object.velocity_y, 0.0, "snow must absorb the impact");
            assert!(!object.attached);
            assert_eq!(loads.len(), 1);
            assert!((loads[0].fraction - 0.08).abs() < 0.001);
            assert!(scene.take_snow_loads().is_empty());
            assert_eq!(scene.targets(scene.screens[0].bounds).len(), 1);
            assert!(!scene.visible_motion());
        }
    }

    #[test]
    fn a_decoration_released_partly_in_snow_settles_without_falling_through() {
        let mut scene = single_snow_decoration(PropKind::SnowGlobe);
        let snow = vec![snow_profile(0.0, 1200.0, 800.0, 90.0)];
        let object = scene.objects[0];
        let (width, height) = object.size();
        let surface = snow[0].surface_at(object.x + width * 0.5).unwrap();
        assert!(scene.begin_drag(object.id, (object.x, object.y)));
        scene.drag_to((object.x, surface - height + 4.0));
        scene.end_drag();
        scene.tick_with_snow(0.025, &[], &snow);
        assert!(scene.objects[0].snow_support.is_some());
        assert!((scene.objects[0].y + height - surface).abs() < 0.02);
        let loads = scene.take_snow_loads();
        assert_eq!(loads.len(), 1);
        assert_eq!(loads[0].fraction, 0.08);
        for _ in 0..100 {
            scene.tick_with_snow(0.025, &[], &snow);
            assert!(scene.take_snow_loads().is_empty());
            assert!((scene.objects[0].y + height - surface).abs() < 0.02);
        }
    }

    #[test]
    fn towering_snow_keeps_decorations_visible_without_capping_its_depth() {
        let monitor = screen(-1200, -500, 0, 340);
        let mut scene = Scene::new_with_kinds(vec![monitor], 2, 45, &[PropKind::ChristmasTree]);
        let snow = vec![snow_profile(-1200.0, 1200.0, 300.0, 1600.0)];
        let center = scene.objects[0].x + scene.objects[0].size().0 * 0.5;
        let depth = snow[0].depth_at(center).unwrap();
        scene.follow_snow(&snow);
        assert_eq!(scene.objects[0].y, monitor.work_area.top as f32);
        scene.tick_with_snow(0.025, &[], &snow);
        assert_eq!(scene.objects[0].y, monitor.work_area.top as f32);
        assert_eq!(snow[0].depth_at(center), Some(depth));
        assert!(depth > 1000.0);
    }

    #[test]
    fn settled_snow_contacts_follow_growth_and_small_compaction_without_digging() {
        let mut scene = single_snow_decoration(PropKind::ChristmasTree);
        let snow = vec![snow_profile(0.0, 1200.0, 800.0, 80.0)];
        scene.follow_snow(&snow);
        let initial_y = scene.objects[0].y;
        assert!(scene.objects[0].snow_support.is_some());
        let higher = vec![snow_profile(0.0, 1200.0, 800.0, 110.0)];
        scene.follow_snow(&higher);
        assert!((scene.objects[0].y - initial_y + 30.0).abs() < 0.01);
        let pressed = vec![snow_profile(0.0, 1200.0, 800.0, 106.0)];
        scene.follow_snow(&pressed);
        assert!((scene.objects[0].y - initial_y + 26.0).abs() < 0.01);
        let settled_y = scene.objects[0].y;
        for _ in 0..200 {
            scene.tick_with_snow(0.025, &[], &pressed);
            assert!(scene.take_snow_loads().is_empty());
            assert!((scene.objects[0].y - settled_y).abs() < 0.01);
        }
    }

    #[test]
    fn snow_removal_and_sharp_edges_release_objects_without_teleporting_down() {
        let mut scene = single_snow_decoration(PropKind::SnowGlobe);
        let snow = vec![snow_profile(0.0, 1200.0, 800.0, 90.0)];
        scene.follow_snow(&snow);
        let supported_y = scene.objects[0].y;
        scene.follow_snow(&[]);
        assert!(scene.objects[0].snow_support.is_none());
        assert_eq!(scene.objects[0].y, supported_y);
        scene.tick_with_snow(0.05, &[], &[]);
        assert!(scene.objects[0].y > supported_y);
        assert!(scene.objects[0].y < scene.objects[0].floor(&scene.screens[0]));
        for _ in 0..100 {
            scene.tick_with_snow(0.05, &[], &[]);
        }
        assert_eq!(
            scene.objects[0].y,
            scene.objects[0].floor(&scene.screens[0])
        );

        let edge = vec![snow_profile(0.0, 400.0, 800.0, 90.0)];
        let width = scene.objects[0].size().0;
        scene.objects[0].x = 398.0 - width * 0.5;
        scene.follow_snow(&edge);
        let before = scene.objects[0].y;
        scene.objects[0].velocity_x = 220.0;
        scene.tick_with_snow(0.05, &[], &edge);
        assert!(scene.objects[0].x + width * 0.5 > 400.0);
        assert!(scene.objects[0].snow_support.is_none());
        assert_eq!(scene.objects[0].y, before);
        scene.tick_with_snow(0.05, &[], &edge);
        assert!(scene.objects[0].y > before);
    }

    #[test]
    fn snow_following_never_moves_held_attached_or_airborne_decorations() {
        let mut scene = single_snow_decoration(PropKind::ChristmasTree);
        let snow = vec![snow_profile(0.0, 1200.0, 800.0, 90.0)];
        scene.objects[0].y = 120.0;
        scene.objects[0].velocity_y = -20.0;
        let before = scene.objects[0].y;
        scene.follow_snow(&snow);
        assert_eq!(scene.objects[0].y, before);
        assert!(scene.objects[0].snow_support.is_none());

        scene.set_attached(0, true);
        scene.follow_snow(&snow);
        assert_eq!(scene.objects[0].y, before);
        assert!(scene.objects[0].snow_support.is_none());
        assert!(scene.begin_drag(0, (360.0, 140.0)));
        scene.drag_to((370.0, 700.0));
        let held = (scene.objects[0].x, scene.objects[0].y);
        scene.tick_with_snow(0.1, &[], &snow);
        scene.follow_snow(&snow);
        assert_eq!((scene.objects[0].x, scene.objects[0].y), held);
        assert!(scene.take_snow_loads().is_empty());
    }

    #[test]
    fn descending_objects_hit_the_first_of_snow_and_window_supports() {
        for (ledge_y, expect_window) in [(600.0, true), (760.0, false)] {
            let mut scene = single_snow_decoration(PropKind::ChristmasTree);
            let snow = vec![snow_profile(0.0, 1200.0, 800.0, 90.0)];
            let ledge = LandingSurface {
                key: 900,
                left: 0.0,
                right: 1200.0,
                y: ledge_y,
            };
            scene.objects[0].y = 70.0;
            scene.objects[0].velocity_y = 2200.0;
            let mut window_landings = Vec::new();
            for _ in 0..40 {
                window_landings.extend(scene.tick_with_snow(0.025, &[ledge], &snow));
                if scene.objects[0].attached || scene.objects[0].snow_support.is_some() {
                    break;
                }
            }
            assert_eq!(scene.objects[0].attached, expect_window);
            assert_eq!(window_landings.len(), usize::from(expect_window));
            assert_eq!(scene.objects[0].snow_support.is_some(), !expect_window);
        }
    }

    #[test]
    fn snow_profiles_use_the_objects_monitor_floor_and_desktop_center() {
        let mut scene = Scene::new_with_kinds(
            vec![screen(-1200, 0, 0, 840), screen(0, -500, 1200, 340)],
            2,
            42,
            &[PropKind::ChristmasTree, PropKind::ChristmasTree],
        );
        for (index, object) in scene.objects.iter_mut().enumerate() {
            object.screen = index;
            object.x = if index == 0 { -800.0 } else { 400.0 };
            object.y = object.floor(&scene.screens[index]);
        }
        let wrong_floor = snow_profile(-1200.0, 1200.0, 300.0, 150.0);
        scene.follow_snow(&[wrong_floor]);
        assert!(scene
            .objects
            .iter()
            .all(|object| object.snow_support.is_none()));
        let snow = vec![
            snow_profile(-1200.0, 1200.0, 800.0, 90.0),
            snow_profile(0.0, 1200.0, 300.0, 45.0),
        ];
        scene.follow_snow(&snow);
        assert!((scene.objects[0].y + scene.objects[0].size().1 - 710.0).abs() < 0.01);
        assert!((scene.objects[1].y + scene.objects[1].size().1 - 255.0).abs() < 0.01);
        assert_eq!(scene.targets(scene.screens[0].bounds).len(), 1);
        assert_eq!(scene.targets(scene.screens[1].bounds).len(), 1);
    }

    #[test]
    fn sliding_decorations_press_snow_gently_but_stationary_ones_do_not() {
        let mut scene = single_snow_decoration(PropKind::ChristmasSleigh);
        let snow = vec![snow_profile(0.0, 1200.0, 800.0, 90.0)];
        scene.follow_snow(&snow);
        scene.objects[0].velocity_x = 300.0;
        scene.tick_with_snow(0.1, &[], &snow);
        let loads = scene.take_snow_loads();
        assert_eq!(loads.len(), 1);
        assert!(loads[0].fraction > 0.0 && loads[0].fraction <= 0.004);
        assert!(scene.objects[0].snow_support.is_some());
        scene.objects[0].velocity_x = 0.0;
        scene.tick_with_snow(0.1, &[], &snow);
        assert!(scene.take_snow_loads().is_empty());
    }

    #[test]
    fn a_sliding_decoration_tracks_a_smooth_mound_instead_of_falling_through_it() {
        let mut scene = single_snow_decoration(PropKind::ChristmasSleigh);
        let mut field = crate::seasonal::Field::default();
        field.resize(1200.0, 800.0);
        field.deposit(500.0, 1200.0);
        let snow = vec![field.profile(0.0, 800.0).unwrap()];
        let width = scene.objects[0].size().0;
        scene.objects[0].x = 420.0 - width * 0.5;
        scene.follow_snow(&snow);
        scene.objects[0].velocity_x = 110.0;
        let before_x = scene.objects[0].x;
        for _ in 0..80 {
            scene.tick_with_snow(0.025, &[], &snow);
            let object = scene.objects[0];
            let surface = snow[0].surface_at(object.x + width * 0.5).unwrap();
            assert!((object.y + object.size().1 - surface).abs() < 0.03);
            assert!(object.snow_support.is_some());
        }
        assert!(scene.objects[0].x > before_x + 100.0);
    }

    #[test]
    fn monitor_reorder_preserves_an_existing_snow_contact() {
        let screens = vec![screen(-1200, 0, 0, 840), screen(0, 0, 1200, 840)];
        let mut scene = Scene::new_with_kinds(screens.clone(), 2, 43, &[PropKind::ChristmasTree]);
        scene.objects[0].screen = 0;
        scene.objects[0].x = -800.0;
        scene.objects[0].y = scene.objects[0].floor(&scene.screens[0]);
        let snow = vec![snow_profile(-1200.0, 1200.0, 800.0, 90.0)];
        scene.follow_snow(&snow);
        let before = scene.objects[0];
        scene.refresh_screens(vec![screens[1], screens[0]], 2);
        scene.tick_with_snow(0.05, &[], &snow);
        assert_eq!(scene.objects[0].screen, 1);
        assert_eq!(scene.objects[0].x, before.x);
        assert_eq!(scene.objects[0].y, before.y);
        assert_eq!(scene.objects[0].snow_support, before.snow_support);
    }

    #[test]
    fn animations_keep_cycling_after_many_minutes() {
        let mut scene = Scene::new(vec![screen(0, 0, 1920, 1080)], 6, 14);
        for _ in 0..4000 {
            scene.tick(0.5);
        }
        let mut frames = [false; 4];
        for _ in 0..100 {
            scene.tick(0.1);
            frames[scene.objects[0].frame as usize] = true;
            assert!(scene
                .objects
                .iter()
                .all(|object| object.frame < sprites::prop_frames(object.kind)));
        }
        assert!(frames.into_iter().all(|seen| seen));
    }
}

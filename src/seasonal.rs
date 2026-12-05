//! Interactive seasonal desktop scenes. Coordinates are local screen pixels.
//! The native overlay supplies a work-area floor, pointer and the real pet.

pub mod autumn;
pub mod spring;
pub mod summer;
pub mod winter;

use crate::seasons::Season;

#[derive(Clone, Copy, Debug, Default)]
pub struct Pointer {
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
    pub down: bool,
    pub left_pressed: bool,
    pub left_released: bool,
    pub ctrl_down: bool,
    /// True for one simulation tick on the transition to Ctrl+left-click.
    pub ctrl_click: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Pet {
    /// Body centre and feet, rather than the padded sprite window.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub facing: i8,
    pub available: bool,
    pub grounded: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Input {
    pub width: f32,
    pub height: f32,
    pub floor: f32,
    pub pointer: Option<Pointer>,
    pub pet: Option<Pet>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PetAction {
    Gather,
    Roll,
    Throw,
    Build,
    Jump,
    Cheer,
    Swing,
    Slide,
    Splash,
    Relax,
    Bubbles,
    Sad,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetRequest {
    pub x: f32,
    pub y: f32,
    pub action: PetAction,
}

impl PetRequest {
    pub fn at(x: f32, floor: f32, action: PetAction) -> Self {
        Self {
            x,
            y: floor,
            action,
        }
    }
}

/// A bounded ground coating. One cell is six desktop pixels wide; cell values
/// are material depth. All removal operations return the material actually used.
#[derive(Clone, Debug, Default)]
pub struct Field {
    pub width: f32,
    pub floor: f32,
    cells: Vec<f32>,
    reach_margin: f32,
}

impl Field {
    pub fn resize(&mut self, width: f32, floor: f32) {
        self.width = width.max(1.0);
        self.floor = floor.max(1.0);
        self.cells
            .resize(((self.width / 6.0).ceil() as usize).clamp(1, 5500), 0.0);
    }
    pub fn clear(&mut self) {
        self.cells.fill(0.0);
    }
    pub fn cells(&self) -> &[f32] {
        &self.cells
    }
    pub fn total(&self) -> f32 {
        self.cells.iter().sum()
    }
    pub fn height_at(&self, x: f32) -> f32 {
        if !x.is_finite() || x < 0.0 {
            return 0.0;
        }
        self.cells.get((x / 6.0) as usize).copied().unwrap_or(0.0)
    }
    pub fn deposit(&mut self, x: f32, amount: f32) {
        if !x.is_finite() || !amount.is_finite() || amount <= 0.0 || self.cells.is_empty() {
            return;
        }
        let index = (x / 6.0).floor().clamp(0.0, (self.cells.len() - 1) as f32) as usize;
        let weight_sum: f32 = (-2_i32..=2)
            .filter(|offset| {
                index as i32 + offset >= 0 && index as i32 + offset < self.cells.len() as i32
            })
            .map(|offset| match offset.abs() {
                0 => 0.4,
                1 => 0.2,
                _ => 0.1,
            })
            .sum();
        let mut overflow = 0.0;
        for offset in -2_i32..=2 {
            let i = index as i32 + offset;
            if let Some(cell) = usize::try_from(i).ok().and_then(|i| self.cells.get_mut(i)) {
                let weight = match offset.abs() {
                    0 => 0.4,
                    1 => 0.2,
                    _ => 0.1,
                } / weight_sum;
                let added = amount * weight;
                let stored = added.min((64.0 - *cell).max(0.0));
                *cell += stored;
                overflow += added - stored;
            }
        }
        // A compressed footprint or a shovel can move more than one cell holds.
        // Spread its excess into free neighbouring cells instead of deleting it.
        for distance in 0..self.cells.len() {
            if overflow <= 0.00001 {
                break;
            }
            for candidate in [index.checked_sub(distance), index.checked_add(distance)] {
                if let Some(cell) = candidate.and_then(|i| self.cells.get_mut(i)) {
                    let stored = overflow.min((64.0 - *cell).max(0.0));
                    *cell += stored;
                    overflow -= stored;
                }
            }
        }
    }
    pub fn gather(&mut self, x: f32, radius: f32, amount: f32) -> f32 {
        if !x.is_finite() || !radius.is_finite() || !amount.is_finite() || amount <= 0.0 {
            return 0.0;
        }
        let mut collected = 0.0;
        for (index, cell) in self.cells.iter_mut().enumerate() {
            if ((index as f32 + 0.5) * 6.0 - x).abs() <= radius {
                let take = (*cell).min(amount - collected).max(0.0);
                *cell -= take;
                collected += take;
                if collected >= amount {
                    break;
                }
            }
        }
        collected
    }
    pub fn take_range(&mut self, left: f32, right: f32) -> f32 {
        if !left.is_finite() || !right.is_finite() || right < left {
            return 0.0;
        }
        let mut material = 0.0;
        for (index, cell) in self.cells.iter_mut().enumerate() {
            let x = (index as f32 + 0.5) * 6.0;
            if x >= left && x <= right {
                material += *cell;
                *cell = 0.0;
            }
        }
        material
    }
    pub fn sweep(&mut self, left: f32, right: f32) {
        self.take_range(left, right);
    }
    pub fn set_reach(&mut self, pet_width: f32) {
        self.reach_margin = if pet_width.is_finite() {
            (pet_width * 0.5).clamp(0.0, self.width * 0.5)
        } else {
            0.0
        };
    }
    pub fn reachable_x(&self, x: f32) -> f32 {
        let margin = self.reach_margin.min(self.width * 0.5);
        x.clamp(margin, self.width - margin)
    }
    pub fn richest(&self) -> Option<f32> {
        self.cells
            .iter()
            .enumerate()
            .filter(|(_, depth)| **depth > 0.25)
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| self.reachable_x((i as f32 + 0.5) * 6.0))
    }
}

const PIXEL_BLOCK: f32 = 4.0;

/// Clipped integer pixel art; all colours use opaque 0xAARRGGBB.
pub struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    pub stride: usize,
}
impl Canvas<'_> {
    pub fn pixel(&mut self, x: i32, y: i32, color: u32) {
        if x < 0 || y < 0 || self.stride == 0 || x as usize >= self.stride {
            return;
        }
        if let Some(pixel) = (y as usize)
            .checked_mul(self.stride)
            .and_then(|row| row.checked_add(x as usize))
            .and_then(|i| self.pixels.get_mut(i))
        {
            *pixel = color;
        }
    }
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        let height = self.pixels.len().checked_div(self.stride).unwrap_or(0);
        let snap_down = |value: f32| (value / PIXEL_BLOCK).floor() * PIXEL_BLOCK;
        let snap_up = |value: f32| (value / PIXEL_BLOCK).ceil() * PIXEL_BLOCK;
        let left = (snap_down(x) as i32).max(0).min(self.stride as i32);
        let right = (snap_up(x + w) as i32).max(0).min(self.stride as i32);
        let top = (snap_down(y) as i32).max(0).min(height as i32);
        let bottom = (snap_up(y + h) as i32).max(0).min(height as i32);
        if right <= left || bottom <= top {
            return;
        }
        for row in top..bottom {
            self.pixels[row as usize * self.stride + left as usize
                ..row as usize * self.stride + right as usize]
                .fill(color);
        }
    }
    /// Draw crisp one-screen-pixel detail without the seasonal block snapping.
    pub fn detail_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        let height = self.pixels.len().checked_div(self.stride).unwrap_or(0);
        if self.stride == 0
            || ![x, y, w, h].iter().all(|value| value.is_finite())
            || w <= 0.0
            || h <= 0.0
        {
            return;
        }
        let left = x.floor().clamp(0.0, self.stride as f32) as usize;
        let right = (x + w).ceil().clamp(0.0, self.stride as f32) as usize;
        let top = y.floor().clamp(0.0, height as f32) as usize;
        let bottom = (y + h).ceil().clamp(0.0, height as f32) as usize;
        if right <= left || bottom <= top {
            return;
        }
        for row in top..bottom {
            self.pixels[row * self.stride + left..row * self.stride + right].fill(color);
        }
    }

    /// A crisp scanline disc used by detailed winter pixel art.
    pub fn detail_disc(&mut self, x: f32, y: f32, radius: f32, color: u32) {
        if ![x, y, radius].iter().all(|value| value.is_finite()) {
            return;
        }
        let radius = radius.clamp(0.0, 160.0);
        let rows = radius.ceil() as i32;
        for dy in -rows..=rows {
            let distance_y = dy as f32 + 0.5;
            if distance_y.abs() > radius {
                continue;
            }
            let half = (radius * radius - distance_y * distance_y).sqrt();
            self.detail_rect(x - half, y + dy as f32, half * 2.0, 1.0, color);
        }
    }

    pub fn disc(&mut self, x: f32, y: f32, radius: f32, color: u32) {
        let radius = radius.clamp(0.0, 160.0) as i32;
        for dy in -radius..=radius {
            let half = ((radius * radius - dy * dy) as f32).sqrt() as i32;
            self.rect(
                x - half as f32,
                y + dy as f32,
                (half * 2 + 1) as f32,
                1.0,
                color,
            );
        }
    }
    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, thickness: f32, color: u32) {
        let steps = ((x2 - x1).abs().max((y2 - y1).abs()).ceil() as usize).clamp(1, 32768);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            self.rect(
                x1 + (x2 - x1) * t,
                y1 + (y2 - y1) * t,
                thickness,
                thickness,
                color,
            );
        }
    }
    pub fn leaf(&mut self, x: f32, y: f32, size: f32, angle: f32, color: u32) {
        let (sin, cos) = angle.sin_cos();
        let size = size.clamp(1.0, 16.0) as i32;
        for i in -size..=size {
            let width = (size - i.abs()).max(1) as f32 * 0.5;
            self.disc(x + i as f32 * cos, y + i as f32 * sin, width, color);
        }
    }
}

/// A small reusable sweeper. Modes choose a two-to-four-minute interval.
#[derive(Clone, Debug)]
pub struct Cleaner {
    pub x: f32,
    pub active: bool,
    pub wait: f32,
    pub passes: u32,
    /// Material currently pushed ahead of the blade, in Field depth units.
    pub material: f32,
    /// Native overlays share one desktop cleaner instead of running local ones.
    pub managed: bool,
}
impl Cleaner {
    pub fn new(interval: f32) -> Self {
        Self {
            x: -100.0,
            active: false,
            wait: interval,
            passes: 0,
            material: 0.0,
            managed: false,
        }
    }
    pub fn collect(&mut self, material: f32) {
        if material.is_finite() && material > 0.0 {
            self.material += material;
        }
    }
    /// Advance exactly one vehicle in virtual-desktop coordinates. Monitor
    /// enumeration and the pet's current display do not restart its route.
    pub fn advance(&mut self, dt: f32, left: f32, right: f32, interval: f32) -> Option<(f32, f32)> {
        if self.managed
            || ![dt, left, right, interval].iter().all(|v| v.is_finite())
            || dt <= 0.0
            || right <= left
        {
            return None;
        }
        let dt = dt.min(0.05);
        if !self.active {
            self.wait -= dt;
            if self.wait <= 0.0 {
                self.active = true;
                self.x = left - 80.0;
                self.material = 0.0;
            }
        }
        if !self.active {
            return None;
        }
        let previous = self.x;
        self.x += dt * 130.0;
        let range = (
            previous - 48.0,
            self.x + self.mound_front_offset().max(52.0),
        );
        // Leave enough room for the whole growing mound to exit the right edge.
        if self.x > right + 120.0 + self.mound_radius() * 2.0 {
            self.active = false;
            self.wait = interval;
            self.passes += 1;
        }
        Some(range)
    }
    /// Returns the swept range and stores the removed coating in the mound.
    pub fn tick(&mut self, dt: f32, field: &mut Field, interval: f32) -> Option<(f32, f32)> {
        let range = self.advance(dt, 0.0, field.width, interval)?;
        self.collect(field.take_range(range.0, range.1));
        Some(range)
    }
    pub fn mound_radius(&self) -> f32 {
        (self.material * 6.0 / std::f32::consts::PI)
            .sqrt()
            .min(130.0)
    }
    fn mound_center_offset(&self) -> f32 {
        let radius = self.mound_radius();
        // A floor-supported circle tangent to the blade (29,-28)..(49,-2).
        // Small/large mounds touch its lower/upper endpoint respectively.
        let normal_length = 1076.0_f32.sqrt();
        let contact_depth = radius * (1.0 - 20.0 / normal_length);
        if contact_depth < 2.0 {
            49.0 + (4.0 * radius - 4.0).max(0.0).sqrt()
        } else if contact_depth > 28.0 {
            29.0 + (56.0 * radius - 784.0).max(0.0).sqrt()
        } else {
            49.0 + (radius * (normal_length - 20.0) + 40.0) / 26.0
        }
    }
    fn mound_front_offset(&self) -> f32 {
        self.mound_center_offset() + self.mound_radius()
    }
    pub fn draw(&self, canvas: &mut Canvas<'_>, floor: f32, snow: bool) {
        self.draw_at(
            canvas,
            self.x,
            floor,
            if snow { Season::Winter } else { Season::Autumn },
        );
    }
    pub fn draw_at(&self, canvas: &mut Canvas<'_>, x: f32, floor: f32, season: Season) {
        if !self.active || self.managed {
            return;
        }
        let snow = season == Season::Winter;
        let radius = self.mound_radius();
        if radius >= 1.0 {
            let center = x + self.mound_center_offset();
            if snow {
                canvas.disc(center, floor - radius, radius, 0xffbedbe8);
                canvas.disc(
                    center - radius * 0.08,
                    floor - radius * 1.08,
                    radius * 0.9,
                    0xfff5fcff,
                );
                let roll = self.x / radius.max(4.0);
                for i in 0..5 {
                    let angle = roll + i as f32 * 1.2566;
                    canvas.rect(
                        center + angle.cos() * radius * 0.62,
                        floor - radius + angle.sin() * radius * 0.62,
                        4.0,
                        4.0,
                        0xffbddae8,
                    );
                }
            } else {
                let colors = match season {
                    Season::Spring => [0xff80c56c, 0xffffa8cd, 0xffffd0e2],
                    Season::Summer => [0xff319c50, 0xff73d86d, 0xffb1ef70],
                    _ => [0xffc59025, 0xffefbc35, 0xffffdf57],
                };
                for row in (0..(radius * 1.5).ceil() as i32).step_by(4) {
                    let t = row as f32 / (radius * 1.5).max(1.0);
                    let half = radius * (1.0 - t * t).max(0.0).sqrt();
                    canvas.rect(
                        center - half,
                        floor - row as f32 - 4.0,
                        half * 2.0,
                        4.0,
                        colors[(row / 4) as usize % 3],
                    );
                }
                for i in 0..16 {
                    let t = i as f32 * 2.39996;
                    canvas.leaf(
                        center + t.sin() * radius * 0.72,
                        floor - radius * (0.3 + 0.9 * t.cos().abs()),
                        4.0,
                        t + self.x * 0.008,
                        colors[i % 3],
                    );
                }
            }
        }
        let body = if snow { 0xffff9e32 } else { 0xff4fa673 };
        canvas.rect(x - 35.0, floor - 36.0, 60.0, 25.0, 0xff293950);
        canvas.rect(x - 32.0, floor - 40.0, 52.0, 26.0, body);
        canvas.rect(x - 14.0, floor - 60.0, 28.0, 24.0, body);
        canvas.rect(x - 10.0, floor - 56.0, 19.0, 14.0, 0xffb8f1fa);
        canvas.rect(x - 6.0, floor - 66.0, 10.0, 6.0, 0xffffe87c);
        canvas.disc(x - 20.0, floor - 9.0, 10.0, 0xff273345);
        canvas.disc(x + 16.0, floor - 9.0, 10.0, 0xff273345);
        canvas.disc(x - 20.0, floor - 9.0, 4.0, 0xffc1d3df);
        canvas.disc(x + 16.0, floor - 9.0, 4.0, 0xffc1d3df);
        canvas.line(
            x + 29.0,
            floor - 28.0,
            x + 49.0,
            floor - 2.0,
            5.0,
            0xffe5edf5,
        );
        if !snow {
            for i in 0..6 {
                canvas.line(
                    x + 40.0,
                    floor - 5.0,
                    x + 28.0 + i as f32 * 5.0,
                    floor,
                    2.0,
                    0xffffda65,
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Grain {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    material: f32,
    angle: f32,
}

pub struct Scene {
    seed: u64,
    season: Season,
    pub field: Field,
    winter: winter::Winter,
    spring: spring::Spring,
    summer: summer::Summer,
    autumn: autumn::Autumn,
    last_pointer: Option<(f32, f32)>,
    pending_request: Option<PetRequest>,
    request_left: f32,
    grains: Vec<Grain>,
    last_pet: Option<Pet>,
    cleaner_managed: bool,
    cleaner_reaction: bool,
}

impl Scene {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            season: Season::Off,
            field: Field::default(),
            winter: winter::Winter::new(seed),
            spring: spring::Spring::new(seed),
            summer: summer::Summer::new(seed),
            autumn: autumn::Autumn::new(seed),
            last_pointer: None,
            pending_request: None,
            request_left: 0.0,
            grains: Vec::with_capacity(192),
            last_pet: None,
            cleaner_managed: false,
            cleaner_reaction: false,
        }
    }
    pub fn set_season(&mut self, season: Season) {
        if self.season == season {
            return;
        }
        self.season = season;
        self.field.clear();
        let rewards = self.winter.reward_counts();
        self.winter = winter::Winter::new(self.seed ^ 71);
        self.winter.restore_rewards(rewards);
        self.spring = spring::Spring::new(self.seed ^ 83);
        self.summer = summer::Summer::new(self.seed ^ 97);
        self.autumn = autumn::Autumn::new(self.seed ^ 109);
        self.last_pointer = None;
        self.pending_request = None;
        self.request_left = 0.0;
        self.grains.clear();
        self.last_pet = None;
        self.cleaner_reaction = false;
        self.set_cleaner_managed(self.cleaner_managed);
    }

    /// Disable the four screen-local timers when a native desktop supplies one
    /// vehicle for every monitor. Standalone previews retain a local cleaner.
    pub fn set_cleaner_managed(&mut self, managed: bool) {
        self.cleaner_managed = managed;
        self.winter.cleaner.managed = managed;
        self.spring.cleaner.managed = managed;
        self.summer.cleaner.managed = managed;
        self.autumn.cleaner.managed = managed;
    }

    pub fn sweep_material(&mut self, left: f32, right: f32) -> f32 {
        let mut material = self.field.take_range(left, right);
        material += match self.season {
            Season::Winter => {
                let (amount, snowman) = self.winter.sweep_objects(left, right);
                self.cleaner_reaction |= snowman;
                amount
            }
            Season::Spring => self.spring.sweep_objects(left, right),
            Season::Summer => self.summer.sweep_objects(left, right),
            Season::Autumn => self.autumn.sweep_objects(left, right),
            Season::Off => 0.0,
        };
        material
    }

    pub fn winter_hit_test(&self, x: f32, y: f32) -> bool {
        self.season == Season::Winter && self.winter.hit_test(x, y)
    }

    pub fn begin_winter_drag(&mut self, x: f32, y: f32) -> bool {
        self.season == Season::Winter && self.winter.begin_drag(x, y)
    }

    pub fn winter_drag_to(&mut self, x: f32, y: f32) {
        if self.season == Season::Winter {
            self.winter.drag_to(x, y);
        }
    }

    pub fn end_winter_drag(&mut self) {
        if self.season == Season::Winter {
            self.winter.end_drag();
        }
    }
    pub fn deposit(&mut self, x: f32) {
        let amount = match self.season {
            Season::Winter => 7.0,
            Season::Autumn => 12.0,
            Season::Summer => 9.0,
            Season::Spring => 12.0,
            Season::Off => 0.0,
        };
        self.field.deposit(x, amount);
    }
    pub fn tick(&mut self, dt: f32, input: Input) -> Option<PetRequest> {
        if self.season == Season::Off {
            return None;
        }
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.05)
        } else {
            0.0
        };
        self.field.resize(input.width, input.floor);
        if let Some(pet) = input.pet {
            self.field.set_reach(pet.width);
        }
        let floor = input.floor;
        let winter = self.season == Season::Winter;
        self.grains.retain_mut(|grain| {
            grain.vy = (grain.vy + if winter { 620.0 } else { 260.0 } * dt).min(if winter {
                900.0
            } else {
                260.0
            });
            grain.vx *= (-if winter { 0.45 } else { 1.2 } * dt).exp();
            let flutter = if winter {
                0.0
            } else {
                grain.angle.sin() * 24.0
            };
            grain.x = (grain.x + (grain.vx + flutter) * dt).clamp(0.0, input.width.max(1.0));
            grain.y += grain.vy * dt;
            grain.angle += (grain.vx * 0.02 + 2.0) * dt;
            if grain.vy >= 0.0 && grain.y >= floor - self.field.height_at(grain.x) {
                self.field.deposit(grain.x, grain.material);
                false
            } else {
                true
            }
        });
        if let Some(pointer) = input
            .pointer
            .filter(|p| [p.x, p.y, p.dx, p.dy].iter().all(|v| v.is_finite()))
        {
            let source = (pointer.x - pointer.dx, pointer.y - pointer.dy);
            let movement = pointer.dx.hypot(pointer.dy);
            if movement > 0.5 {
                let mut removed = Vec::new();
                for (index, depth) in self.field.cells.iter_mut().enumerate() {
                    if *depth <= 0.01 {
                        continue;
                    }
                    let x = (index as f32 + 0.5) * 6.0;
                    let y = floor - *depth;
                    if segment_distance((x, y), source, (pointer.x, pointer.y)) < 24.0 {
                        let take = (*depth).min(movement * if pointer.down { 0.9 } else { 0.28 });
                        *depth -= take;
                        removed.push((x, y - 3.0, take));
                    }
                }
                let step = dt.max(0.008);
                for (x, y, material) in removed {
                    self.scatter_ground(
                        x,
                        y,
                        material,
                        (pointer.dx / step * 0.35).clamp(-440.0, 440.0),
                        (pointer.dy / step * 0.3 - 90.0).clamp(-380.0, -60.0),
                    );
                }
            }
            self.last_pointer = Some((pointer.x, pointer.y));
        } else {
            self.last_pointer = None;
        }
        if let Some(pet) = input.pet.filter(|p| {
            [p.x, p.y, p.width, p.height].iter().all(|v| v.is_finite()) && p.width > 0.0
        }) {
            let previous = self.last_pet;
            let dx = previous.map_or(0.0, |old| pet.x - old.x);
            let landed = previous.is_some_and(|old| !old.grounded) && pet.grounded;
            if pet.grounded && (pet.y - floor).abs() <= 12.0 && dt > 0.0 {
                let half = pet.width * 0.34;
                let pressure = 1.0 - (-dt * if landed { 90.0 } else { 36.0 }).exp();
                let mut displaced = Vec::new();
                for (index, depth) in self.field.cells.iter_mut().enumerate() {
                    let x = (index as f32 + 0.5) * 6.0;
                    if (x - pet.x).abs() <= half && *depth > 1.0 {
                        let take = (*depth - 1.0) * pressure;
                        let y = floor - *depth;
                        *depth -= take;
                        displaced.push((x, y, take));
                    }
                }
                let moving = dx.abs() / dt.max(0.008) > 8.0;
                for (x, y, material) in displaced {
                    let side = if moving {
                        dx.signum()
                    } else if x < pet.x {
                        -1.0
                    } else {
                        1.0
                    };
                    let edge = (pet.x + side * (half + 21.0)).clamp(0.0, input.width);
                    let flying = if moving || landed {
                        material * 0.65
                    } else {
                        0.0
                    };
                    self.field.deposit(edge, material - flying);
                    if flying > 0.0 {
                        self.scatter_ground(
                            x,
                            y - 4.0,
                            flying,
                            side * (95.0 + (dx / dt.max(0.008)).abs().min(260.0) * 0.6),
                            if landed { -260.0 } else { -145.0 },
                        );
                    }
                }
            }
            self.last_pet = Some(pet);
        } else {
            self.last_pet = None;
        }
        if self.cleaner_reaction {
            self.cleaner_reaction = false;
            if let Some(pet) = input.pet.filter(|pet| pet.available && pet.grounded) {
                return Some(PetRequest::at(pet.x, floor, PetAction::Sad));
            }
        }
        let request = match self.season {
            Season::Winter => self.winter.tick(dt, &mut self.field, input),
            Season::Spring => self.spring.tick(dt, &mut self.field, input),
            Season::Summer => self.summer.tick(dt, &mut self.field, input),
            Season::Autumn => self.autumn.tick(dt, &mut self.field, input),
            Season::Off => None,
        };
        if let Some(request) = request {
            if request.action == PetAction::Gather {
                self.pending_request = Some(request);
                self.request_left = 0.85;
            } else {
                self.pending_request = None;
                self.request_left = 0.0;
            }
            return Some(request);
        } else {
            self.request_left = (self.request_left - dt).max(0.0);
        }
        if self.request_left > 0.0 {
            self.pending_request
        } else {
            self.pending_request = None;
            None
        }
    }
    fn scatter_ground(&mut self, x: f32, y: f32, material: f32, vx: f32, vy: f32) {
        let count = 3.min(192_usize.saturating_sub(self.grains.len()));
        if count == 0 {
            // Saturated effects still keep the displaced coating on the ground.
            self.field.deposit(x + vx.signum() * 30.0, material);
            return;
        }
        for i in 0..count {
            let spread = i as f32 - (count - 1) as f32 * 0.5;
            self.grains.push(Grain {
                x: (x + spread * 3.0).clamp(0.0, self.field.width),
                y,
                vx: vx + spread * 24.0,
                vy: vy - spread.abs() * 20.0,
                material: material / count as f32,
                angle: i as f32 + x * 0.05,
            });
        }
    }
    pub fn draw(&self, pixels: &mut [u32], stride: usize) {
        let mut canvas = Canvas { pixels, stride };
        let winter = self.season == Season::Winter;
        for (i, depth) in self.field.cells().iter().copied().enumerate() {
            if depth < 0.5 {
                continue;
            }
            let x = i as f32 * 6.0;
            let color = match self.season {
                Season::Winter => 0xfffaffff,
                Season::Autumn => {
                    if i % 3 == 0 {
                        0xffffdf57
                    } else {
                        0xffedb531
                    }
                }
                Season::Spring => {
                    if i % 3 == 0 {
                        0xffffb3d9
                    } else {
                        0xff9bda76
                    }
                }
                _ => 0xff52d66b,
            };
            canvas.rect(
                x,
                self.field.floor - depth.round(),
                6.0,
                depth.round(),
                color,
            );
            if winter && depth > 3.0 {
                canvas.rect(x, self.field.floor - 2.0, 6.0, 2.0, 0xffbddae8);
            }
        }
        for grain in &self.grains {
            if winter {
                canvas.rect(grain.x, grain.y, 3.0, 3.0, 0xffffffff);
            } else {
                canvas.leaf(
                    grain.x,
                    grain.y,
                    4.0,
                    grain.angle,
                    match self.season {
                        Season::Autumn => 0xffffd33d,
                        Season::Spring if grain.angle.sin() > 0.0 => 0xffffb3d9,
                        _ => 0xff73d86d,
                    },
                );
            }
        }
        match self.season {
            Season::Winter => self.winter.draw(&mut canvas),
            Season::Spring => self.spring.draw(&mut canvas),
            Season::Summer => self.summer.draw(&mut canvas),
            Season::Autumn => self.autumn.draw(&mut canvas),
            Season::Off => (),
        }
    }
    pub fn open_gift(&mut self, x: f32, floor: f32) {
        self.winter.open_gift(x, floor);
    }
    pub fn clear_rewards(&mut self) {
        self.winter.clear_rewards();
    }
    pub fn reward_count(&self) -> usize {
        self.winter.reward_count()
    }
    pub fn reward_counts(&self) -> [u32; 4] {
        self.winter.reward_counts()
    }
    pub fn restore_rewards(&mut self, counts: [u32; 4]) {
        self.winter.restore_rewards(counts);
    }
}

fn segment_distance(point: (f32, f32), from: (f32, f32), to: (f32, f32)) -> f32 {
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let t = (((point.0 - from.0) * dx + (point.1 - from.1) * dy) / (dx * dx + dy * dy).max(0.001))
        .clamp(0.0, 1.0);
    (point.0 - from.0 - dx * t).hypot(point.1 - from.1 - dy * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input(pointer: Option<Pointer>) -> Input {
        Input {
            width: 800.0,
            height: 600.0,
            floor: 560.0,
            pointer,
            pet: None,
        }
    }
    #[test]
    fn field_edges_conserve_material_and_gather_cannot_create_it() {
        let mut field = Field::default();
        field.resize(800.0, 560.0);
        field.deposit(0.0, 90.0);
        assert!((field.total() - 90.0).abs() < 0.001);
        let before = field.total();
        let taken = field.gather(8.0, 30.0, 120.0);
        assert!((field.total() + taken - before).abs() < 0.001);
        assert_eq!(field.gather(8.0, 30.0, 20.0), 0.0);
        field.deposit(f32::NAN, 100.0);
        assert_eq!(field.total(), 0.0);
    }
    #[test]
    fn mouse_can_lift_material_and_it_settles_again_without_duplication() {
        let mut scene = Scene::new(7);
        scene.set_season(Season::Winter);
        scene.field.resize(800.0, 560.0);
        scene.field.deposit(400.0, 70.0);
        let total = scene.field.total();
        scene.tick(
            0.02,
            input(Some(Pointer {
                x: 430.0,
                y: 530.0,
                dx: 30.0,
                dy: -25.0,
                down: true,
                left_pressed: true,
                left_released: false,
                ctrl_down: false,
                ctrl_click: false,
            })),
        );
        assert!(!scene.grains.is_empty());
        assert!(scene.field.total() < total);
        assert!(
            (scene.field.total() + scene.grains.iter().map(|grain| grain.material).sum::<f32>()
                - total)
                .abs()
                < 0.001
        );
        for _ in 0..150 {
            scene.tick(0.02, input(None));
        }
        assert!(scene.grains.is_empty());
        assert!((scene.field.total() - total).abs() < 0.001);
    }
    #[test]
    fn paws_compress_the_whole_footprint_and_kick_material_in_every_season() {
        for season in [
            Season::Winter,
            Season::Autumn,
            Season::Spring,
            Season::Summer,
        ] {
            let mut scene = Scene::new(55);
            scene.set_season(season);
            scene.set_cleaner_managed(true);
            scene.field.resize(800.0, 560.0);
            for x in (240..560).step_by(6) {
                scene.field.deposit(x as f32, 22.0);
            }
            let total = scene.field.total();
            let initial_depth = scene.field.height_at(400.0);
            let mut pet = Pet {
                x: 400.0,
                y: 560.0,
                width: 64.0,
                height: 64.0,
                facing: 1,
                available: false,
                grounded: true,
            };
            for _ in 0..8 {
                scene.tick(
                    0.02,
                    Input {
                        pet: Some(pet),
                        ..input(None)
                    },
                );
            }
            assert!(
                scene.field.height_at(pet.x) < initial_depth * 0.2,
                "{season:?}"
            );
            pet.x += 5.0;
            scene.tick(
                0.02,
                Input {
                    pet: Some(pet),
                    ..input(None)
                },
            );
            assert!(!scene.grains.is_empty(), "{season:?}: no displaced spray");
            let flying: f32 = scene.grains.iter().map(|grain| grain.material).sum();
            assert!(
                (scene.field.total() + flying - total).abs() < 0.02,
                "{season:?}"
            );
            assert!(scene.grains.len() <= 192);
        }
    }
    #[test]
    fn a_fast_cursor_crossing_a_pile_lifts_it_between_sample_endpoints() {
        let mut scene = Scene::new(56);
        scene.set_season(Season::Winter);
        scene.field.resize(800.0, 560.0);
        scene.field.deposit(400.0, 70.0);
        let total = scene.field.total();
        scene.tick(
            0.02,
            input(Some(Pointer {
                x: 650.0,
                y: 540.0,
                dx: 500.0,
                dy: 0.0,
                ..Pointer::default()
            })),
        );
        assert!(!scene.grains.is_empty());
        assert!(
            (scene.field.total() + scene.grains.iter().map(|g| g.material).sum::<f32>() - total)
                .abs()
                < 0.01
        );
    }
    #[test]
    fn cleaner_transfers_coating_into_one_growing_mound() {
        let mut field = Field::default();
        field.resize(800.0, 560.0);
        for x in [100.0, 400.0, 700.0] {
            field.deposit(x, 90.0);
        }
        let total = field.total();
        let mut cleaner = Cleaner::new(0.0);
        let mut previous_mass = 0.0;
        while cleaner.passes == 0 {
            cleaner.tick(0.05, &mut field, 180.0);
            assert!(cleaner.material >= previous_mass);
            assert!((cleaner.material + field.total() - total).abs() < 0.01);
            previous_mass = cleaner.material;
        }
        assert_eq!(field.total(), 0.0);
        assert!((cleaner.material - total).abs() < 0.01);
        assert!(cleaner.mound_radius() > 20.0);
    }
    #[test]
    fn growing_snow_mound_stays_in_contact_with_the_blade_and_floor() {
        let mut cleaner = Cleaner::new(0.0);
        for radius in [2.0_f32, 10.0, 25.0, 60.0, 100.0, 130.0] {
            cleaner.material = radius * radius * std::f32::consts::PI / 6.0;
            let center = (cleaner.mound_center_offset(), -cleaner.mound_radius());
            let distance = segment_distance(center, (29.0, -28.0), (49.0, -2.0));
            assert!((distance - radius).abs() < 0.01, "radius={radius}");
        }
    }
    #[test]
    fn externally_managed_scenes_never_spawn_a_local_vehicle() {
        let mut scene = Scene::new(57);
        scene.set_cleaner_managed(true);
        for season in [
            Season::Winter,
            Season::Autumn,
            Season::Spring,
            Season::Summer,
        ] {
            scene.set_season(season);
            scene.field.resize(800.0, 560.0);
            scene.field.deposit(400.0, 70.0);
            for _ in 0..5_000 {
                scene.tick(0.05, input(None));
            }
            assert!((scene.field.total() - 70.0).abs() < 0.01, "{season:?}");
        }
    }
    #[test]
    fn switching_off_clears_material_but_preserves_earned_surprises() {
        let mut scene = Scene::new(22);
        scene.set_season(Season::Winter);
        scene.field.resize(800.0, 560.0);
        scene.deposit(400.0);
        scene.open_gift(400.0, 560.0);
        assert_eq!(scene.reward_count(), 1);
        scene.set_season(Season::Off);
        assert_eq!(scene.field.total(), 0.0);
        assert!(scene.tick(0.02, input(None)).is_none());
        assert_eq!(scene.reward_count(), 1);
        scene.set_season(Season::Winter);
        assert_eq!(scene.reward_count(), 1);
        scene.clear_rewards();
        assert_eq!(scene.reward_count(), 0);
    }
}

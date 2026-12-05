//! Interactive seasonal desktop scenes. Coordinates are local screen pixels.
//! The native overlay supplies a work-area floor, pointer and the real pet.

pub mod autumn;
pub mod easter;
pub(crate) mod material;
mod portrait;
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
    /// Recent cursor velocity in desktop pixels/second, sampled before the click.
    /// Pure simulation callers may omit it and use dx/dy over their tick instead.
    pub throw_velocity: Option<(f32, f32)>,
    /// True for one simulation tick on a left-Ctrl + desktop left-click.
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
    /// Physical support is a window ledge rather than the desktop terrain.
    pub on_ledge: bool,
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
    SnowRide,
    SnowEscape,
    Tribute,
    SkyWatch,
    Royal,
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

/// One conservative handoff between screen-local snow simulations. The host
/// translates x/y through desktop coordinates; velocity and volume are unchanged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnowTransfer {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub amount: f32,
}

impl SnowTransfer {
    pub fn is_valid(self) -> bool {
        [self.x, self.y, self.vx, self.vy, self.amount]
            .iter()
            .all(|v| v.is_finite())
            && self.amount > 0.0
    }
}

/// Width represented by one material-depth unit. Six square desktop pixels
/// are conserved when material moves between a ledge, debris and the ground.
pub const MATERIAL_CELL_WIDTH: f32 = 6.0;

/// One contact applies a small conservative deformation in desktop pixels.
#[derive(Clone, Copy, Debug)]
pub struct SnowLoad {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub fraction: f32,
}

/// Immutable desktop-coordinate snapshot shared by pet and decoration physics.
#[derive(Clone, Debug, PartialEq)]
pub struct SnowProfile {
    pub left: f32,
    pub floor: f32,
    width: f32,
    cells: Vec<f32>,
}

impl SnowProfile {
    pub fn covers(&self, x: f32) -> bool {
        x.is_finite() && x >= self.left && x <= self.left + self.width
    }

    pub fn depth_at(&self, x: f32) -> Option<f32> {
        if !self.covers(x) || self.cells.is_empty() {
            return None;
        }
        let position = (x - self.left) / MATERIAL_CELL_WIDTH - 0.5;
        if position <= 0.0 {
            return Some(self.cells[0]);
        }
        let index = position.floor() as usize;
        let left = *self.cells.get(index)?;
        let right = self.cells.get(index + 1).copied().unwrap_or(left);
        let blend = position.fract();
        let blend = blend * blend * (3.0 - 2.0 * blend);
        Some(left + (right - left) * blend)
    }

    pub fn surface_at(&self, x: f32) -> Option<f32> {
        Some(self.floor - self.depth_at(x)?)
    }

    pub fn snow_surface_at(&self, x: f32) -> Option<f32> {
        let depth = self.depth_at(x)?;
        (depth > 0.01).then_some(self.floor - depth)
    }
}

/// A ground coating with bounded cell count and unrestricted material depth.
/// A cell stores mean depth over six pixels: visible area = 6 * total().
#[derive(Clone, Debug, Default)]
pub struct Field {
    pub width: f32,
    pub floor: f32,
    cells: Vec<f32>,
    reach_margin: f32,
}

impl Field {
    pub fn resize(&mut self, width: f32, floor: f32) {
        if !width.is_finite() || !floor.is_finite() {
            return;
        }
        self.width = width.clamp(1.0, 32_768.0);
        self.floor = floor.max(1.0);
        let count = ((self.width / MATERIAL_CELL_WIDTH).ceil() as usize).clamp(1, 5500);
        // A narrower work area does not silently discard its old coating.
        if count < self.cells.len() {
            let displaced: f64 = self.cells[count..].iter().map(|&v| f64::from(v)).sum();
            self.cells.truncate(count);
            self.cells[count - 1] += displaced as f32;
        } else {
            self.cells.resize(count, 0.0);
        }
    }
    pub fn clear(&mut self) {
        self.cells.fill(0.0);
    }
    pub fn cells(&self) -> &[f32] {
        &self.cells
    }
    pub fn profile(&self, left: f32, floor: f32) -> Option<SnowProfile> {
        if !left.is_finite() || !floor.is_finite() || self.cells.is_empty() {
            return None;
        }
        Some(SnowProfile {
            left,
            floor,
            width: self.width,
            cells: self.cells.clone(),
        })
    }
    pub fn total(&self) -> f32 {
        self.cells.iter().map(|&v| f64::from(v)).sum::<f64>() as f32
    }
    pub fn height_at(&self, x: f32) -> f32 {
        if !x.is_finite() || x < 0.0 || x > self.width || self.cells.is_empty() {
            return 0.0;
        }
        let position = x / MATERIAL_CELL_WIDTH - 0.5;
        if position <= 0.0 {
            return self.cells[0];
        }
        let index = position.floor() as usize;
        let Some(&left) = self.cells.get(index) else {
            return *self.cells.last().unwrap();
        };
        let right = self.cells.get(index + 1).copied().unwrap_or(left);
        let t = position.fract();
        // Equal-area, non-overshooting C1 interpolation rounds the crest and
        // joins every six-pixel interval without sharp vertical columns.
        let blend = t * t * (3.0 - 2.0 * t);
        left + (right - left) * blend
    }
    pub fn deposit(&mut self, x: f32, amount: f32) {
        if !x.is_finite() || !amount.is_finite() || amount <= 0.0 || self.cells.is_empty() {
            return;
        }
        let index = (x / MATERIAL_CELL_WIDTH)
            .floor()
            .clamp(0.0, (self.cells.len() - 1) as f32) as usize;
        // A raised-cosine footprint scales with incoming volume. Large shed
        // ledges spread into a rounded mound rather than one needle-like cell.
        let radius = (amount as f64 * 0.5).sqrt().max(2.5);
        let radius = radius.min(self.cells.len() as f64);
        let start = index.saturating_sub(radius.ceil() as usize);
        let end = (index + radius.ceil() as usize + 1).min(self.cells.len());
        let weight = |i: usize| {
            let distance = (i as f64 - index as f64).abs() / radius;
            if distance >= 1.0 {
                0.0
            } else {
                (1.0 + (std::f64::consts::PI * distance).cos()) * 0.5
            }
        };
        let normalizer: f64 = (start..end).map(weight).sum();
        let mut remaining = amount;
        for (offset, cell) in self.cells[start..end].iter_mut().enumerate() {
            let i = start + offset;
            if i == index {
                continue;
            }
            let add = (amount as f64 * weight(i) / normalizer) as f32;
            *cell += add;
            remaining -= add;
        }
        // Keep the rounding remainder in the centre; no material-height cap.
        self.cells[index] += remaining.max(0.0);
    }

    /// Slightly compact a footprint without removing any material. The small
    /// amount pushed out of the footprint is shared between two side bands.
    pub fn press(&mut self, x: f32, radius: f32, fraction: f32) -> f32 {
        if ![x, radius, fraction].iter().all(|v| v.is_finite())
            || radius <= 0.0
            || fraction <= 0.0
            || self.cells.is_empty()
        {
            return 0.0;
        }
        let center = (x / MATERIAL_CELL_WIDTH)
            .floor()
            .clamp(0.0, (self.cells.len() - 1) as f32) as isize;
        let reach = (radius / MATERIAL_CELL_WIDTH)
            .ceil()
            .clamp(1.0, self.cells.len() as f32) as isize;
        let start = (center - reach).max(0) as usize;
        let end = (center + reach + 1).min(self.cells.len() as isize) as usize;
        let mut displaced = 0.0_f64;
        for (offset, cell) in self.cells[start..end].iter_mut().enumerate() {
            let cell_x = (start + offset) as f32 * MATERIAL_CELL_WIDTH + MATERIAL_CELL_WIDTH * 0.5;
            let distance = ((cell_x - x).abs() / radius).min(1.0);
            let footprint = (1.0 - distance * distance).max(0.0);
            let fraction = fraction.clamp(0.0, 0.12);
            let take = (*cell * fraction).min(3.0 * fraction / 0.08) * footprint;
            *cell -= take;
            displaced += f64::from(take);
        }
        let displaced = displaced as f32;
        if displaced <= 0.0 {
            return 0.0;
        }
        let side_distance = (reach + 2).max(2);
        let left = (center - side_distance).clamp(0, self.cells.len() as isize - 1) as usize;
        let right = (center + side_distance).clamp(0, self.cells.len() as isize - 1) as usize;
        if left == right {
            self.cells[left] += displaced;
        } else {
            self.cells[left] += displaced * 0.5;
            self.cells[right] += displaced - displaced * 0.5;
        }
        displaced
    }

    /// Remove only coating inside a circular scoop. Returned units remain
    /// material depth, so dropping exactly this amount cannot duplicate snow.
    pub fn take_near(&mut self, x: f32, y: f32, radius: f32) -> f32 {
        if ![x, y, radius].iter().all(|v| v.is_finite()) || radius <= 0.0 {
            return 0.0;
        }
        let mut taken = 0.0;
        for (i, depth) in self.cells.iter_mut().enumerate() {
            if *depth <= 0.0 {
                continue;
            }
            let dx = (i as f32 + 0.5) * MATERIAL_CELL_WIDTH - x;
            if dx.abs() >= radius {
                continue;
            }
            let half = (radius * radius - dx * dx).sqrt();
            let overlap = (self.floor.min(y + half) - (self.floor - *depth).max(y - half)).max(0.0);
            let amount = overlap.min(*depth);
            *depth -= amount;
            taken += amount;
        }
        taken
    }

    /// Conservative local avalanches remove steep towers, while a small
    /// diffusion term rounds hilltops. Neighbour transfers never create mass.
    pub fn relax_snow(&mut self, dt: f32) {
        if self.cells.len() < 2 || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let blend = (1.0 - (-dt.min(0.05) * 16.0).exp()) * 0.5;
        for sweep in 0..8 {
            for offset in 0..self.cells.len() - 1 {
                let i = if sweep % 2 == 0 {
                    offset
                } else {
                    self.cells.len() - 2 - offset
                };
                let difference = self.cells[i] - self.cells[i + 1];
                let avalanche = (difference.abs() - 2.4).max(0.0) * 0.5;
                let round = difference.abs().min(2.4) * blend * 0.125;
                let amount = (avalanche + round) * difference.signum();
                self.cells[i] -= amount;
                self.cells[i + 1] += amount;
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

    /// Draw a crisp scanline disc, clipping rows to the viewport rather than
    /// imposing a radius limit on large accumulated mounds.
    pub fn detail_disc(&mut self, x: f32, y: f32, radius: f32, color: u32) {
        if self.stride == 0 || ![x, y, radius].iter().all(|value| value.is_finite()) {
            return;
        }
        let height = self.pixels.len() / self.stride;
        let radius = f64::from(radius.max(0.0));
        if height == 0 || radius == 0.0 {
            return;
        }
        let y = f64::from(y);
        let first = (y - radius - 0.5).ceil().clamp(0.0, height as f64) as usize;
        let last = (y + radius - 0.5).floor().clamp(-1.0, height as f64 - 1.0) as isize;
        if first as isize > last {
            return;
        }
        let radius_squared = radius * radius;
        for row in first..=last as usize {
            let dy = row as f64 + 0.5 - y;
            let remaining = radius_squared - dy * dy;
            if remaining <= 0.0 {
                continue;
            }
            let half = remaining.sqrt();
            let left = (f64::from(x) - half).clamp(0.0, self.stride as f64) as f32;
            let right = (f64::from(x) + half).clamp(0.0, self.stride as f64) as f32;
            self.detail_rect(left, row as f32, right - left, 1.0, color);
        }
    }

    pub fn disc(&mut self, x: f32, y: f32, radius: f32, color: u32) {
        if self.stride == 0 || ![x, y, radius].iter().all(|value| value.is_finite()) {
            return;
        }
        let height = self.pixels.len() / self.stride;
        let radius = f64::from(radius.max(0.0));
        if height == 0 || radius == 0.0 {
            return;
        }
        let y = f64::from(y);
        let first = (y - radius - 0.5).ceil().clamp(0.0, height as f64) as usize;
        let last = (y + radius - 0.5).floor().clamp(-1.0, height as f64 - 1.0) as isize;
        if first as isize > last {
            return;
        }
        let radius_squared = radius * radius;
        for row in first..=last as usize {
            let dy = row as f64 + 0.5 - y;
            let remaining = radius_squared - dy * dy;
            if remaining <= 0.0 {
                continue;
            }
            let half = remaining.sqrt();
            let left = (f64::from(x) - half).clamp(0.0, self.stride as f64) as f32;
            let right = (f64::from(x) + half).clamp(0.0, self.stride as f64) as f32;
            self.rect(left, row as f32, right - left, 1.0, color);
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

/// Height of a compact rounded snow mound at `offset_x` from its centre.
/// The exact continuous integral is 6 * amount, matching Field material units.
pub fn snow_mound_height(offset_x: f32, amount: f32) -> f32 {
    if !offset_x.is_finite() || !amount.is_finite() || amount <= 0.0 {
        return 0.0;
    }
    let radius = (f64::from(amount) * f64::from(MATERIAL_CELL_WIDTH) / 0.55).sqrt();
    let relative = f64::from(offset_x).abs() / radius;
    if relative >= 1.0 {
        return 0.0;
    }
    (radius * 0.55 * (1.0 + (std::f64::consts::PI * relative).cos()) * 0.5) as f32
}

/// Draw one conserved snow aggregate. Adjacent independent deposits should add
/// their `snow_mound_height` values before drawing, rather than overpainting.
pub fn draw_snow_mound(canvas: &mut Canvas<'_>, x: f32, base_y: f32, amount: f32) {
    if ![x, base_y, amount].iter().all(|v| v.is_finite()) || amount <= 0.0 {
        return;
    }
    let radius = (f64::from(amount) * f64::from(MATERIAL_CELL_WIDTH) / 0.55).sqrt();
    let left = (f64::from(x) - radius).floor().max(0.0) as usize;
    let right = (f64::from(x) + radius)
        .ceil()
        .max(0.0)
        .min(canvas.stride as f64) as usize;
    for column in left..right {
        let depth = snow_mound_height(column as f32 + 0.5 - x, amount);
        canvas.detail_rect(column as f32, base_y - depth, 1.0, depth, 0xffeef9ff);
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
        (self.material * 6.0 / std::f32::consts::PI).sqrt()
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
    shared_snow: bool,
    pub easter: easter::EasterEggs,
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
            shared_snow: false,
            easter: easter::EasterEggs::new(seed),
        }
    }
    pub fn set_season(&mut self, season: Season) {
        if self.season == season {
            return;
        }
        self.season = season;
        self.easter.cancel(&mut self.field);
        self.easter = easter::EasterEggs::new(self.seed ^ season as u64);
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

    /// Enable native-host handoffs at horizontal monitor boundaries.
    pub fn set_shared_snow(&mut self, enabled: bool) {
        self.shared_snow = enabled;
    }

    /// Remove outgoing loose snow exactly once. Call after tick, then translate
    /// coordinates and receive it on the destination (or reflect into source).
    pub fn take_crossing_snow(&mut self) -> Vec<SnowTransfer> {
        if !self.shared_snow || self.season != Season::Winter {
            return Vec::new();
        }
        let mut outgoing = Vec::new();
        self.grains.retain(|grain| {
            if grain.x < 0.0 || grain.x >= self.field.width {
                outgoing.push(SnowTransfer {
                    x: grain.x,
                    y: grain.y,
                    vx: grain.vx,
                    vy: grain.vy,
                    amount: grain.material,
                });
                false
            } else {
                true
            }
        });
        outgoing
    }

    /// Receive an already-accounted snow aggregate without adding precipitation.
    pub fn receive_snow(&mut self, snow: SnowTransfer) {
        if self.season != Season::Winter || !snow.is_valid() {
            return;
        }
        if self.grains.len() < 192 {
            self.grains.push(Grain {
                x: snow.x,
                y: snow.y,
                vx: snow.vx,
                vy: snow.vy,
                material: snow.amount,
                angle: 0.0,
            });
        } else if let Some(grain) = self.grains.iter_mut().min_by(|a, b| {
            (a.x - snow.x)
                .hypot(a.y - snow.y)
                .total_cmp(&(b.x - snow.x).hypot(b.y - snow.y))
        }) {
            let total = grain.material + snow.amount;
            let weight = snow.amount / total;
            grain.x += (snow.x - grain.x) * weight;
            grain.y += (snow.y - grain.y) * weight;
            grain.vx += (snow.vx - grain.vx) * weight;
            grain.vy += (snow.vy - grain.vy) * weight;
            grain.material = total;
        }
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
        self.field.relax_snow(dt);
        let floor = input.floor;
        let winter = self.season == Season::Winter;
        let shared = self.shared_snow && winter;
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
            grain.x += (grain.vx + flutter) * dt;
            if !shared {
                grain.x = grain.x.clamp(0.0, input.width.max(1.0));
            }
            grain.y += grain.vy * dt;
            grain.angle += (grain.vx * 0.02 + 2.0) * dt;
            if shared && (grain.x < 0.0 || grain.x >= input.width) {
                return true;
            }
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
            if !winter && pet.grounded && (pet.y - floor).abs() <= 12.0 && dt > 0.0 {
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
            if winter && pet.grounded && dt > 0.0 {
                let snow_surface = floor - self.field.height_at(pet.x);
                if (pet.y - snow_surface).abs() <= 12.0 {
                    let pressure = if landed || previous.is_none() {
                        0.08
                    } else if dx.abs() > 0.15 {
                        (dt * 0.04).min(0.004)
                    } else {
                        0.0
                    };
                    if pressure > 0.0 {
                        self.field.press(pet.x, pet.width * 0.34, pressure);
                    }
                }
            }
            self.last_pet = Some(pet);
        } else {
            self.last_pet = None;
        }
        let egg_request = self.easter.tick(dt, self.season, input, &mut self.field);
        let mut ordinary_input = input;
        if self.easter.active().is_some() {
            ordinary_input.pet = None;
            self.pending_request = None;
            self.request_left = 0.0;
        }
        if self.cleaner_reaction && egg_request.is_none() {
            self.cleaner_reaction = false;
            if let Some(pet) = input.pet.filter(|pet| pet.available && pet.grounded) {
                return Some(PetRequest::at(pet.x, floor, PetAction::Sad));
            }
        }
        let request = match self.season {
            Season::Winter => {
                self.winter
                    .tick(dt, &mut self.field, ordinary_input)
                    .map(|mut request| {
                        request.y = floor - self.field.height_at(request.x);
                        request
                    })
            }
            Season::Spring => self.spring.tick(dt, &mut self.field, ordinary_input),
            Season::Summer => self.summer.tick(dt, &mut self.field, ordinary_input),
            Season::Autumn => self.autumn.tick(dt, &mut self.field, ordinary_input),
            Season::Off => None,
        };
        let encounter = if !self.cleaner_managed {
            let cleaner = match self.season {
                Season::Winter => &mut self.winter.cleaner,
                Season::Spring => &mut self.spring.cleaner,
                Season::Summer => &mut self.summer.cleaner,
                Season::Autumn => &mut self.autumn.cleaner,
                Season::Off => unreachable!(),
            };
            let x = cleaner.x;
            self.easter.encounter(
                self.season,
                self.last_pet,
                self.field.width,
                self.field.floor,
                cleaner,
                x,
            )
        } else {
            None
        };
        if let Some(request) = encounter.or(egg_request) {
            return Some(request);
        }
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
    /// Hidden/fullscreen screens cannot retain an old handle on the pet.
    pub fn cancel_easter(&mut self) {
        self.easter.cancel(&mut self.field);
        self.last_pet = None;
    }

    /// The native host calls this after its single desktop cleaner has swept.
    pub fn cleaner_encounter(&mut self, cleaner: &mut Cleaner, local_x: f32) -> Option<PetRequest> {
        self.easter.encounter(
            self.season,
            self.last_pet,
            self.field.width,
            self.field.floor,
            cleaner,
            local_x,
        )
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
        if winter {
            let floor = self.field.floor;
            let width = (self.field.width.ceil() as usize).min(stride);
            for x in 0..width {
                let depth = self.field.height_at(x as f32 + 0.5);
                if depth <= 0.0 {
                    continue;
                }
                // Only the viewport clips height; no material-height cap or
                // upward block rounding can turn a small transfer into a heap.
                canvas.detail_rect(x as f32, floor - depth, 1.0, depth, 0xfffaffff);
                if depth > 3.0 {
                    canvas.detail_rect(x as f32, floor - 2.0, 1.0, 2.0, 0xffbddae8);
                }
            }
        } else {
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
        }
        for grain in &self.grains {
            if winter {
                material::draw_loose_material(
                    canvas.pixels,
                    canvas.stride,
                    &crate::seasons::Particle {
                        x: grain.x,
                        y: grain.y,
                        vx: grain.vx,
                        vy: grain.vy,
                        size: 4.0,
                        angle: grain.angle,
                        spin: 0.0,
                        phase: grain.angle,
                        kind: crate::seasons::ParticleKind::Snowflake,
                    },
                    grain.material,
                );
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
        self.easter.draw(&mut canvas);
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
        let remainder = field.total();
        field.deposit(f32::NAN, 100.0);
        assert_eq!(field.total(), remainder);
        let removed = field.gather(8.0, 100.0, 120.0);
        assert!((removed - remainder).abs() < 0.001);
        assert_eq!(field.total(), 0.0);
    }
    #[test]
    fn large_snow_accumulation_has_no_height_cap_and_smoothing_conserves_volume() {
        let mut field = Field::default();
        field.resize(600.0, 500.0);
        for _ in 0..20 {
            field.deposit(300.0, 5000.0);
        }
        let before = field.total();
        assert!((before - 100_000.0).abs() < 0.1);
        for _ in 0..300 {
            field.relax_snow(0.02);
        }
        assert!((field.total() - before).abs() < 0.5);
        assert!(field.cells().iter().all(|v| v.is_finite() && *v >= 0.0));
        assert!(field.cells().iter().copied().fold(0.0_f32, f32::max) > 64.0);
        let max_step = field
            .cells()
            .windows(2)
            .map(|v| (v[0] - v[1]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 3.0, "unsettled column: {max_step}");
        let area: f32 = (0..600).map(|x| field.height_at(x as f32 + 0.5)).sum();
        assert!((area - before * MATERIAL_CELL_WIDTH).abs() < 5.0);
        field.resize(300.0, 500.0);
        assert!(
            (field.total() - before).abs() < 0.5,
            "resizing must not delete overflow"
        );
    }

    #[test]
    fn all_seasons_grow_without_height_caps_or_lost_overflow() {
        for season in [
            Season::Winter,
            Season::Spring,
            Season::Summer,
            Season::Autumn,
        ] {
            let mut scene = Scene::new(1);
            scene.set_season(season);
            scene.field.resize(600.0, 500.0);
            scene.field.deposit(300.0, 50_000.0);
            assert!((scene.field.total() - 50_000.0).abs() < 0.1, "{season:?}");
            let maximum = scene.field.cells().iter().copied().fold(0.0_f32, f32::max);
            assert!(maximum > 64.0, "{season:?}: {maximum}");
            scene.field.relax_snow(0.02);
            assert!((scene.field.total() - 50_000.0).abs() < 0.1, "{season:?}");
        }
    }

    #[test]
    fn a_small_window_mound_and_ground_deposit_represent_the_same_visible_volume() {
        for amount in [3.5, 7.0, 112.0, 10_000.0] {
            let radius = (amount * MATERIAL_CELL_WIDTH / 0.55_f32).sqrt();
            let step = 0.05;
            let count = (radius * 2.0 / step).ceil() as usize;
            let area: f32 = (0..count)
                .map(|i| snow_mound_height(-radius + (i as f32 + 0.5) * step, amount) * step)
                .sum();
            assert!((area - amount * MATERIAL_CELL_WIDTH).abs() < amount * 0.001 + 0.05);
        }
    }

    #[test]
    fn scooping_ground_takes_only_intersected_material_and_never_duplicates_it() {
        let mut field = Field::default();
        field.resize(600.0, 500.0);
        field.deposit(300.0, 500.0);
        let total = field.total();
        assert_eq!(field.take_near(300.0, 100.0, 20.0), 0.0);
        let taken = field.take_near(300.0, 490.0, 20.0);
        assert!(taken > 0.0 && taken < total);
        assert!((field.total() + taken - total).abs() < 0.001);
        field.deposit(500.0, taken);
        assert!((field.total() - total).abs() < 0.001);
    }

    #[test]
    fn loose_ground_snow_crosses_monitors_once_without_mass_or_velocity_changes() {
        let mut source = Scene::new(1);
        source.set_season(Season::Winter);
        source.set_shared_snow(true);
        source.field.resize(800.0, 560.0);
        source.receive_snow(SnowTransfer {
            x: 799.0,
            y: 300.0,
            vx: 400.0,
            vy: 10.0,
            amount: 12.5,
        });
        source.tick(0.02, input(None));
        let crossing = source.take_crossing_snow();
        assert_eq!(crossing.len(), 1);
        assert!(source.take_crossing_snow().is_empty());
        assert!(source.grains.is_empty());
        assert_eq!(crossing[0].amount, 12.5);
        let mut target = Scene::new(2);
        target.set_season(Season::Winter);
        target.field.resize(800.0, 560.0);
        target.receive_snow(SnowTransfer {
            x: crossing[0].x - 800.0,
            ..crossing[0]
        });
        assert_eq!(target.grains.len(), 1);
        assert_eq!(target.grains[0].material, 12.5);
        assert_eq!(target.grains[0].vx, crossing[0].vx);
        assert_eq!(target.grains[0].vy, crossing[0].vy);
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
                throw_velocity: None,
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
    fn paws_kick_dry_material_in_the_warm_seasons() {
        for season in [Season::Autumn, Season::Spring, Season::Summer] {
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
                on_ledge: false,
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
    fn standing_pet_only_dents_snow_slightly_without_digging_to_the_floor() {
        let mut scene = Scene::new(72);
        scene.set_season(Season::Winter);
        scene.set_cleaner_managed(true);
        scene.field.resize(800.0, 560.0);
        for x in (0..800).step_by(6) {
            scene.field.deposit(x as f32, 28.0);
        }
        let total = scene.field.total();
        let initial = scene.field.height_at(400.0);
        let mut pet = Pet {
            x: 400.0,
            y: 560.0 - initial,
            width: 64.0,
            height: 64.0,
            facing: 1,
            available: false,
            grounded: true,
            on_ledge: false,
        };
        scene.tick(
            0.02,
            Input {
                pet: Some(pet),
                ..input(None)
            },
        );
        let pressed = scene.field.height_at(400.0);
        assert!(pressed < initial && pressed > initial * 0.88);
        for _ in 0..600 {
            pet.y = 560.0 - scene.field.height_at(pet.x);
            scene.tick(
                0.02,
                Input {
                    pet: Some(pet),
                    ..input(None)
                },
            );
        }
        assert!(scene.field.height_at(400.0) > initial * 0.88);
        assert!((scene.field.total() - total).abs() < 0.03);
        assert!(scene.grains.is_empty());
    }

    #[test]
    fn pressing_snow_keeps_mass_and_profiles_use_desktop_offsets() {
        let mut field = Field::default();
        field.resize(600.0, 500.0);
        field.deposit(300.0, 2000.0);
        let total = field.total();
        let before = field.height_at(300.0);
        let snapshot = field.profile(-900.0, 740.0).unwrap();
        assert_eq!(snapshot.depth_at(-600.0), Some(before));
        assert_eq!(snapshot.surface_at(-600.0), Some(740.0 - before));
        assert_eq!(snapshot.depth_at(10.0), None);
        assert!(field.press(300.0, 40.0, 0.08) > 0.0);
        assert!(field.height_at(300.0) < before);
        assert!(field.height_at(300.0) > before * 0.9);
        assert!((field.total() - total).abs() < 0.005);
        assert_eq!(snapshot.depth_at(-600.0), Some(before));
        assert_eq!(field.press(f32::NAN, 40.0, 0.08), 0.0);
        field.press(0.0, 25.0, 0.08);
        field.press(599.0, 25.0, 0.08);
        assert!((field.total() - total).abs() < 0.005);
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
        for radius in [2.0_f32, 10.0, 25.0, 60.0, 100.0, 130.0, 260.0, 800.0] {
            cleaner.material = radius * radius * std::f32::consts::PI / 6.0;
            let center = (cleaner.mound_center_offset(), -cleaner.mound_radius());
            let distance = segment_distance(center, (29.0, -28.0), (49.0, -2.0));
            assert!((distance - radius).abs() < 0.01, "radius={radius}");
        }
    }
    #[test]
    fn large_discs_clip_to_the_viewport_without_a_radius_limit() {
        let mut pixels = vec![0; 128 * 96];
        let mut canvas = Canvas {
            pixels: &mut pixels,
            stride: 128,
        };
        canvas.detail_disc(64.0, 48.0, 500.0, 0xffabcdef);
        assert!(canvas.pixels.iter().all(|&pixel| pixel == 0xffabcdef));
        canvas.pixels.fill(0);
        canvas.disc(64.0, 48.0, 500.0, 0xfffedcba);
        assert!(canvas.pixels.iter().all(|&pixel| pixel == 0xfffedcba));
        canvas.detail_disc(0.0, 0.0, f32::MAX, 0xffffffff);
        assert!(canvas.pixels.iter().all(|&pixel| pixel == 0xffffffff));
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

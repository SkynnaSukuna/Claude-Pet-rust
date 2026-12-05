//! Rare, deterministic Christmas deliveries, with no platform or renderer dependencies.
//!
//! Pass only the currently available screen/work-area rectangles to [`SantaFlight::tick`].
//! Coordinates are desktop pixels; each gift's `screen` indexes that exact input slice.
//! A scheduled pass travels from the desktop's right edge to its left edge, visiting
//! usable rectangles by geometry rather than enumeration. Reordering preserves the
//! pass; adding, removing or changing a usable route display cancels it.
//!
//! [`SantaFlight::frame`] is the convenient allocating renderer. Keep a default
//! [`FlightFrame`] and call [`SantaFlight::frame_into`] to reuse its pixel storage.

use crate::shell::Rect;
use std::f64::consts::TAU;

/// Delay after Christmas mode is enabled, in seconds.
pub const FIRST_FLIGHT_DELAY: (f32, f32) = (25.0, 65.0);
/// Quiet time after a flight leaves the screen (or loses its screen), in seconds.
pub const REPEAT_FLIGHT_DELAY: (f32, f32) = (90.0, 210.0);

const WIDTH: usize = 160;
const HEIGHT: usize = 64;
const BAG_X: f64 = 21.0;
const BAG_Y: f64 = 39.0;

/// One actual release, emitted exactly once, even when a tick crosses several releases.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GiftDrop {
    /// Index into the `screens` supplied to the tick that emitted this gift.
    pub screen: usize,
    /// Release point in desktop pixels, at the sack rather than at the lead deer.
    pub x: f32,
    pub y: f32,
    /// Initial momentum in desktop pixels per second; positive y points down.
    pub vx: f32,
    pub vy: f32,
}

/// A transparent, nearest-neighbour pixel-art window, in premultiplied ARGB.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlightFrame {
    pub x: i32,
    pub y: i32,
    pub width: usize,
    pub height: usize,
    /// Row-major `0xAARRGGBB`; empty pixels are zero. Painted pixels are opaque.
    pub pixels: Vec<u32>,
}

pub struct SantaFlight {
    rng: Rng,
    enabled: bool,
    wait: f64,
    flight: Option<Flight>,
    route: Vec<Rect>,
}

impl SantaFlight {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            enabled: false,
            wait: 0.0,
            flight: None,
            route: Vec::new(),
        }
    }

    /// Advances the schedule and emits real gift releases, not animation markers.
    ///
    /// Disabling immediately removes the flight and resets the first-flight delay.
    /// No screens means no launches. An expired timer waits for a usable screen;
    /// zero/negative/NaN/infinite dt never advances time. Large finite dt can finish
    /// one flight and emits all of its releases once, without replaying a backlog
    /// of flights after a suspend. The next quiet interval begins at that tick.
    pub fn tick(&mut self, dt: f32, screens: &[Rect], enabled: bool) -> Vec<GiftDrop> {
        if !enabled {
            self.enabled = false;
            self.flight = None;
            self.route.clear();
            self.wait = 0.0;
            return Vec::new();
        }
        if !self.enabled {
            self.enabled = true;
            self.wait = self.delay(FIRST_FLIGHT_DELAY);
        }

        // A route is a geometry snapshot, not an enumeration snapshot. Invalid
        // and duplicate rectangles do not add destinations; any actual change
        // to the usable set cancels it, including a newly available display.
        if self.flight.is_some()
            && (!self.route.iter().all(|area| screens.contains(area))
                || screens
                    .iter()
                    .any(|&area| usable(area) && !self.route.contains(&area)))
        {
            self.flight = None;
            self.route.clear();
            self.wait = self.delay(REPEAT_FLIGHT_DELAY);
            return Vec::new();
        }

        let mut elapsed = if dt.is_finite() && dt > 0.0 {
            f64::from(dt)
        } else {
            0.0
        };
        if self.flight.is_none() {
            let waiting = self.wait;
            self.wait = (waiting - elapsed).max(0.0);
            if self.wait > 0.0 {
                return Vec::new();
            }
            self.route = route(screens);
            if self.route.is_empty() {
                return Vec::new();
            }
            self.flight = Some(Flight::new(&self.route, &mut self.rng));
            elapsed = (elapsed - waiting).max(0.0);
        }

        let flight = self.flight.as_mut().unwrap();
        flight.age = (flight.age + elapsed).min(flight.duration);
        let mut gifts = Vec::new();
        while let Some(release) = flight.releases.get(flight.released) {
            if release.at > flight.age {
                break;
            }
            let screen = screens
                .iter()
                .position(|&area| area == self.route[release.screen])
                .expect("every route monitor was validated above");
            let (x, y) = flight.position(release.at);
            gifts.push(GiftDrop {
                screen,
                x: (x + flight.bag_x()) as f32,
                y: (y + BAG_Y * flight.scale as f64) as f32,
                vx: (flight.velocity_x(release.at) * 0.25) as f32,
                vy: (30.0 * flight.scale as f64 + flight.velocity_y(release.at) * 0.25).max(8.0)
                    as f32,
            });
            flight.released += 1;
        }
        if flight.age >= flight.duration {
            self.flight = None;
            self.route.clear();
            self.wait = self.delay(REPEAT_FLIGHT_DELAY);
        }
        gifts
    }

    /// Whether a flight window should exist; does not draw or allocate.
    pub fn is_flying(&self) -> bool {
        self.flight.is_some()
    }

    pub fn frame(&self) -> Option<FlightFrame> {
        let mut frame = FlightFrame::default();
        self.frame_into(&mut frame).then_some(frame)
    }

    /// Draws into a reusable buffer. Returns false and clears its dimensions and
    /// length when idle, retaining the Vec capacity for the next flight.
    pub fn frame_into(&self, frame: &mut FlightFrame) -> bool {
        let Some(flight) = &self.flight else {
            frame.x = 0;
            frame.y = 0;
            frame.width = 0;
            frame.height = 0;
            frame.pixels.clear();
            return false;
        };
        let (x, y) = flight.position(flight.age);
        frame.x = x.round() as i32;
        frame.y = y.round() as i32;
        frame.width = WIDTH * flight.scale;
        frame.height = HEIGHT * flight.scale;
        frame.pixels.resize(frame.width * frame.height, 0);
        frame.pixels.fill(0);
        let mut art = Art {
            pixels: &mut frame.pixels,
            stride: frame.width,
            scale: flight.scale,
            mirror: true,
        };
        let phase = (flight.age * 7.0) as usize % 4;
        draw_sleigh(&mut art, phase, flight.releases.len() - flight.released);
        true
    }

    fn delay(&mut self, range: (f32, f32)) -> f64 {
        self.rng.range(f64::from(range.0), f64::from(range.1))
    }
}

#[derive(Clone, Copy)]
struct PathPoint {
    at: f64,
    x: f64,
    y: f64,
}

struct Release {
    at: f64,
    screen: usize,
}

struct Flight {
    scale: usize,
    path: Vec<PathPoint>,
    amplitude: f64,
    wave_phase: f64,
    wave_period: f64,
    age: f64,
    duration: f64,
    released: usize,
    /// One ordered timeline for the entire route, including monitor transitions.
    releases: Vec<Release>,
}

impl Flight {
    fn new(route: &[Rect], rng: &mut Rng) -> Self {
        // Use the smallest suitable integer scale for the whole pass. Crossing a
        // seam never changes the window size, the art or the sack's offset.
        let scale = route.iter().map(|&area| screen_scale(area)).min().unwrap();
        let width = route
            .iter()
            .map(|area| f64::from(area.right) - f64::from(area.left))
            .sum::<f64>()
            / route.len() as f64;
        let margin = 8.0 * scale as f64;
        let speed = (width + WIDTH as f64 * scale as f64 + 2.0 * margin) / rng.range(11.0, 15.0);
        let altitude = rng.range(0.15, 0.27);
        let base_y = |area: Rect| {
            f64::from(area.top)
                + (f64::from(area.bottom) - f64::from(area.top) - HEIGHT as f64 * scale as f64)
                    * altitude
        };
        let spare_height = route
            .iter()
            .map(|area| f64::from(area.bottom) - f64::from(area.top) - HEIGHT as f64 * scale as f64)
            .fold(f64::INFINITY, f64::min);
        let mut flight = Self {
            scale,
            path: vec![PathPoint {
                at: 0.0,
                x: f64::from(route[0].right) + margin,
                y: base_y(route[0]),
            }],
            amplitude: (10.0 * scale as f64).min(spare_height * 0.1),
            wave_phase: rng.range(0.0, TAU),
            wave_period: rng.range(3.4, 4.6),
            age: 0.0,
            duration: 0.0,
            released: 0,
            releases: Vec::with_capacity(route.len() * 3),
        };
        let inset = route
            .iter()
            .map(|area| f64::from(area.right) - f64::from(area.left))
            .fold(f64::INFINITY, f64::min)
            * 0.16;
        let bag_x = flight.bag_x();
        let mut first = 0;
        while first < route.len() {
            let mut end = first + 1;
            while end < route.len() && route[end].right == route[first].right {
                end += 1;
            }
            // Overlapping horizontal ranges need disjoint delivery bands: the
            // next screen must never send Santa back to the right. Displays
            // sharing a right edge split their common band, top to bottom.
            let right = f64::from(route[first].right) - inset;
            let left = route[first..end]
                .iter()
                .map(|area| f64::from(area.left) + inset)
                .fold(f64::NEG_INFINITY, f64::max)
                .max(if end < route.len() {
                    f64::from(route[end].right) - inset
                } else {
                    f64::NEG_INFINITY
                });
            let band = (right - left) / (end - first) as f64;
            for (offset, &area) in route[first..end].iter().enumerate() {
                let high = right - band * offset as f64;
                let low = right - band * (offset + 1) as f64;
                let y = base_y(area);
                flight.extend(high - bag_x, y, speed);
                let began = flight.duration;
                flight.extend(low - bag_x, y, speed);
                let travel = flight.duration - began;
                let count = 1 + rng.below(3);
                for i in 0..count {
                    let fraction = (i as f64 + rng.range(0.35, 0.65)) / count as f64;
                    flight.releases.push(Release {
                        at: began + travel * fraction,
                        screen: first + offset,
                    });
                }
            }
            first = end;
        }
        let left = route.iter().map(|area| area.left).min().unwrap();
        flight.extend(
            f64::from(left) - WIDTH as f64 * scale as f64 - margin,
            flight.path.last().unwrap().y,
            speed,
        );
        flight
    }

    fn extend(&mut self, x: f64, y: f64, speed: f64) {
        let previous = self.path.last().unwrap();
        let distance = (x - previous.x).hypot(y - previous.y);
        if distance > 0.0 {
            self.duration += distance / speed;
            self.path.push(PathPoint {
                at: self.duration,
                x,
                y,
            });
        }
    }

    fn bag_x(&self) -> f64 {
        (WIDTH as f64 - BAG_X) * self.scale as f64
    }

    fn leg(&self, age: f64) -> (PathPoint, PathPoint, f64) {
        let index = self.path[1..]
            .partition_point(|point| point.at < age)
            .min(self.path.len() - 2);
        let (start, end) = (self.path[index], self.path[index + 1]);
        let fraction = ((age - start.at) / (end.at - start.at)).clamp(0.0, 1.0);
        (start, end, fraction)
    }

    fn position(&self, age: f64) -> (f64, f64) {
        let (start, end, fraction) = self.leg(age);
        let smooth = fraction * fraction * (3.0 - 2.0 * fraction);
        (
            start.x + (end.x - start.x) * fraction,
            start.y
                + (end.y - start.y) * smooth
                + self.amplitude * (self.wave_phase + age * TAU / self.wave_period).sin(),
        )
    }

    fn velocity_x(&self, age: f64) -> f64 {
        let (start, end, _) = self.leg(age);
        (end.x - start.x) / (end.at - start.at)
    }

    fn velocity_y(&self, age: f64) -> f64 {
        let (start, end, fraction) = self.leg(age);
        (end.y - start.y) * 6.0 * fraction * (1.0 - fraction) / (end.at - start.at)
            + self.amplitude * TAU / self.wave_period
                * (self.wave_phase + age * TAU / self.wave_period).cos()
    }
}

fn screen_scale(area: Rect) -> usize {
    let width = f64::from(area.right) - f64::from(area.left);
    let height = f64::from(area.bottom) - f64::from(area.top);
    // 320 x 128 at 1080p; integer pixels stay crisp at every screen size.
    ((height / 480.0) as usize)
        .clamp(1, 3)
        .min((width / (WIDTH as f64 + 32.0)) as usize)
        .max(1)
}

fn route(screens: &[Rect]) -> Vec<Rect> {
    let mut route: Vec<_> = screens
        .iter()
        .copied()
        .filter(|&area| usable(area))
        .collect();
    route.sort_unstable_by(|a, b| {
        b.right
            .cmp(&a.right)
            .then_with(|| a.top.cmp(&b.top))
            .then_with(|| b.left.cmp(&a.left))
            .then_with(|| a.bottom.cmp(&b.bottom))
    });
    route.dedup();
    route
}

fn usable(area: Rect) -> bool {
    // Reject inverted/empty rectangles without i32 subtraction overflow. Tiny
    // areas cannot fit a readable sleigh and a safely separated delivery zone.
    i64::from(area.right) - i64::from(area.left) >= WIDTH as i64 + 32
        && i64::from(area.bottom) - i64::from(area.top) >= HEIGHT as i64 + 64
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        // SplitMix64 handles seed zero without a special state or dependencies.
        Self(seed ^ 0xA076_1D64_78BD_642F)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    fn range(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * ((self.next() >> 11) as f64 / 9_007_199_254_740_992.0)
    }

    fn below(&mut self, count: usize) -> usize {
        (self.next() % count as u64) as usize
    }
}

// ---- Pixel art -------------------------------------------------------------
// Draw at 160 x 64, then expand each cell to an integer square. No antialiasing,
// snow, trails or other particles: the transparent window contains only Santa,
// his cargo, the sleigh, its reins and two independently trotting reindeer.

const INK: u32 = 0xFF3A_2535;
const RED_DARK: u32 = 0xFF88_243B;
const RED: u32 = 0xFFC7_354B;
const RED_LIGHT: u32 = 0xFFF0_6270;
const GOLD_DARK: u32 = 0xFFA2_663A;
const GOLD: u32 = 0xFFE8_B85A;
const GOLD_LIGHT: u32 = 0xFFFF_E7A0;
const WHITE: u32 = 0xFFFF_F4DE;
const WHITE_SHADOW: u32 = 0xFFD8_CCC8;
const BROWN_DARK: u32 = 0xFF74_493D;
const BROWN: u32 = 0xFFB9_784A;
const BROWN_LIGHT: u32 = 0xFFE0_A66A;
const FUR: u32 = 0xFFF5_D5A0;

struct Art<'a> {
    pixels: &'a mut [u32],
    stride: usize,
    scale: usize,
    mirror: bool,
}

impl Art<'_> {
    fn pixel(&mut self, x: i32, y: i32, color: u32) {
        if !(0..WIDTH as i32).contains(&x) || !(0..HEIGHT as i32).contains(&y) {
            return;
        }
        let x = if self.mirror {
            WIDTH - 1 - x as usize
        } else {
            x as usize
        };
        for dy in 0..self.scale {
            let start = (y as usize * self.scale + dy) * self.stride + x * self.scale;
            self.pixels[start..start + self.scale].fill(color);
        }
    }

    fn rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        for row in y..y + height {
            for col in x..x + width {
                self.pixel(col, row, color);
            }
        }
    }

    fn line(&mut self, a: (i32, i32), b: (i32, i32), color: u32) {
        let (mut x, mut y) = a;
        let dx = (b.0 - x).abs();
        let dy = -(b.1 - y).abs();
        let sx = if x < b.0 { 1 } else { -1 };
        let sy = if y < b.1 { 1 } else { -1 };
        let mut error = dx + dy;
        loop {
            self.pixel(x, y, color);
            if (x, y) == b {
                break;
            }
            let twice = 2 * error;
            if twice >= dy {
                error += dy;
                x += sx;
            }
            if twice <= dx {
                error += dx;
                y += sy;
            }
        }
    }

    fn stroke(&mut self, a: (i32, i32), b: (i32, i32), width: i32, color: u32) {
        let half = width / 2;
        for dy in -half..=half {
            for dx in -half..=half {
                self.line((a.0 + dx, a.1 + dy), (b.0 + dx, b.1 + dy), color);
            }
        }
    }

    fn ellipse(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        for row in 0..height {
            for col in 0..width {
                let dx = 2 * col + 1 - width;
                let dy = 2 * row + 1 - height;
                if dx * dx * height * height + dy * dy * width * width
                    <= width * width * height * height
                {
                    self.pixel(x + col, y + row, color);
                }
            }
        }
    }

    fn polygon(&mut self, points: &[(i32, i32)], color: u32) {
        let min_x = points.iter().map(|p| p.0).min().unwrap();
        let max_x = points.iter().map(|p| p.0).max().unwrap();
        let min_y = points.iter().map(|p| p.1).min().unwrap();
        let max_y = points.iter().map(|p| p.1).max().unwrap();
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let mut inside = false;
                for i in 0..points.len() {
                    let (a, b) = (points[i], points[(i + 1) % points.len()]);
                    if (a.1 as f64 > py) != (b.1 as f64 > py)
                        && px
                            < (b.0 - a.0) as f64 * (py - a.1 as f64) / (b.1 - a.1) as f64
                                + a.0 as f64
                    {
                        inside = !inside;
                    }
                }
                if inside {
                    self.pixel(x, y, color);
                }
            }
        }
        for i in 0..points.len() {
            self.line(points[i], points[(i + 1) % points.len()], INK);
        }
    }
}

fn draw_sleigh(art: &mut Art<'_>, phase: usize, presents: usize) {
    // Two reins, slightly bowed, held in Santa's front mitten.
    for dy in [0, 2] {
        art.line((49, 33 + dy), (70, 39 + dy), GOLD_DARK);
        art.line((70, 39 + dy), (104, 36 + dy), GOLD_DARK);
        art.line((104, 36 + dy), (134, 30 + dy), GOLD);
    }
    draw_deer(art, 77, 31, phase, false);
    draw_deer(art, 116, 27, (phase + 2) % 4, true);

    // Runner, upturned polished toe and the three struts underneath the boat.
    art.stroke((9, 55), (55, 55), 3, INK);
    art.stroke((55, 55), (64, 49), 3, INK);
    art.stroke((64, 49), (64, 46), 3, INK);
    art.line((9, 55), (55, 55), GOLD);
    art.line((10, 54), (55, 54), GOLD_LIGHT);
    art.line((55, 54), (63, 49), GOLD_LIGHT);
    art.line((63, 49), (63, 46), GOLD);
    art.line((7, 53), (9, 55), GOLD_LIGHT);
    for x in [16, 30, 47] {
        art.stroke((x, 47), (x + 2, 53), 3, INK);
        art.line((x, 48), (x + 2, 53), GOLD_DARK);
    }

    // Sack: folded opening, warm fabric, a tied neck and visible stitching.
    art.ellipse(7, 20, 27, 23, INK);
    art.ellipse(8, 21, 25, 21, GOLD_DARK);
    art.ellipse(10, 21, 20, 18, 0xFFBD_9058);
    art.ellipse(12, 23, 9, 12, 0xFFD5_AC70);
    art.polygon(
        &[(16, 22), (13, 17), (18, 18), (23, 16), (25, 21)],
        0xFFBD_9058,
    );
    art.rect(16, 21, 9, 2, RED_DARK);
    art.line((21, 22), (26, 27), RED);
    art.line((21, 22), (18, 28), RED);
    for y in [30, 33, 36] {
        art.pixel(28, y, GOLD_DARK);
    }
    // Show up to three of the remaining gifts; the cargo never refills at a seam.
    for (i, &(x, y, color)) in [
        (8, 25, 0xFF46_9986),
        (21, 23, 0xFF5E_91BE),
        (15, 13, 0xFF9A_6DB0),
    ]
    .iter()
    .enumerate()
    {
        if i < presents {
            draw_present(art, x, y, color);
        }
    }

    // Santa's boots, round coat, fur hem, belt, reaching sleeve and mitten.
    art.rect(33, 38, 16, 6, INK);
    art.ellipse(30, 26, 21, 18, INK);
    art.ellipse(31, 27, 19, 16, RED_DARK);
    art.ellipse(32, 27, 15, 13, RED);
    art.rect(32, 39, 17, 3, WHITE_SHADOW);
    art.rect(33, 39, 15, 1, WHITE);
    art.rect(32, 35, 17, 3, INK);
    art.rect(40, 35, 4, 3, GOLD);
    art.pixel(41, 36, INK);
    art.stroke((43, 29), (48, 32), 5, INK);
    art.stroke((43, 29), (48, 32), 3, RED);
    art.rect(47, 30, 3, 5, WHITE);
    art.ellipse(49, 31, 5, 4, INK);
    art.ellipse(49, 31, 4, 3, GOLD_LIGHT);

    // Head in profile: hat with a hanging pompom, rosy nose, moustache and beard.
    art.ellipse(34, 17, 15, 15, INK);
    art.ellipse(35, 18, 13, 13, 0xFFF3_B98C);
    art.ellipse(34, 23, 5, 5, 0xFFD9_8E75);
    art.polygon(
        &[(32, 18), (34, 12), (40, 8), (44, 10), (39, 12), (47, 18)],
        RED,
    );
    art.line((35, 13), (39, 10), RED_LIGHT);
    art.line((34, 12), (30, 15), RED_DARK);
    art.ellipse(27, 13, 6, 6, WHITE_SHADOW);
    art.ellipse(28, 13, 4, 4, WHITE);
    art.rect(33, 18, 15, 4, INK);
    art.rect(33, 18, 15, 3, WHITE_SHADOW);
    art.rect(34, 18, 13, 2, WHITE);
    art.ellipse(34, 26, 15, 11, WHITE_SHADOW);
    art.ellipse(35, 25, 13, 9, WHITE);
    art.rect(36, 24, 4, 4, WHITE);
    art.pixel(44, 23, INK);
    art.rect(47, 25, 3, 2, 0xFFEB_967E);
    art.line((40, 27), (48, 27), WHITE);
    art.pixel(45, 29, 0xFFB1_7C75);

    // High-sided lacquered sleigh, gold rim, curled prow and inlaid flourish.
    art.polygon(
        &[
            (5, 34),
            (10, 39),
            (49, 39),
            (57, 32),
            (63, 32),
            (61, 42),
            (54, 49),
            (15, 49),
            (8, 44),
        ],
        RED_DARK,
    );
    art.polygon(
        &[
            (9, 39),
            (49, 41),
            (58, 36),
            (56, 43),
            (51, 46),
            (16, 46),
            (11, 43),
        ],
        RED,
    );
    art.line((10, 39), (49, 39), GOLD_LIGHT);
    art.line((49, 39), (58, 33), GOLD_LIGHT);
    art.line((58, 33), (62, 33), GOLD);
    art.line((16, 47), (51, 47), GOLD_DARK);
    art.line((21, 43), (25, 42), GOLD);
    art.line((25, 42), (29, 44), GOLD);
    art.line((29, 44), (38, 44), GOLD);
    art.line((38, 44), (42, 42), GOLD);
    art.pixel(32, 42, GOLD_LIGHT);
}

fn draw_present(art: &mut Art<'_>, x: i32, y: i32, color: u32) {
    art.rect(x, y, 11, 10, INK);
    art.rect(x + 1, y + 1, 9, 8, color);
    art.rect(x + 4, y + 1, 2, 8, GOLD_LIGHT);
    art.rect(x + 1, y + 3, 9, 2, GOLD);
    art.line((x + 5, y), (x + 2, y - 2), GOLD_LIGHT);
    art.line((x + 2, y - 2), (x + 2, y), GOLD);
    art.line((x + 5, y), (x + 8, y - 2), GOLD_LIGHT);
    art.pixel(x + 8, y - 1, GOLD);
}

fn draw_deer(art: &mut Art<'_>, x: i32, y: i32, phase: usize, lead: bool) {
    let y = y + [0, -1, 0, 1][phase];
    // Far legs stay darker; bent knees and alternating hooves read as a trot.
    for (hip, offset) in [(5, 0), (17, 2)] {
        draw_leg(art, x + hip, y + 8, (phase + offset + 2) % 4, BROWN_DARK);
    }
    art.stroke((x + 1, y + 4), (x - 3, y), 3, INK);
    art.line((x + 1, y + 3), (x - 3, y), FUR);
    art.ellipse(x - 1, y - 1, 24, 14, INK);
    art.ellipse(x, y, 22, 12, BROWN);
    art.ellipse(x + 2, y, 17, 6, BROWN_LIGHT);
    art.ellipse(x + 6, y + 7, 14, 4, FUR);
    art.stroke((x + 17, y + 4), (x + 21, y - 7), 7, INK);
    art.stroke((x + 17, y + 4), (x + 21, y - 7), 5, BROWN);
    art.line((x + 20, y + 2), (x + 23, y - 5), FUR);
    for (hip, offset) in [(3, 0), (16, 2)] {
        draw_leg(art, x + hip, y + 9, (phase + offset) % 4, BROWN);
    }
    // Branched antlers and two ears, separated from the face silhouette.
    for (dx, dy) in [(19, 0), (24, 1)] {
        art.stroke((x + dx, y - 9), (x + dx - 1, y - 19 + dy), 3, INK);
        art.line((x + dx, y - 9), (x + dx - 1, y - 19 + dy), GOLD);
        art.line((x + dx - 1, y - 14), (x + dx - 5, y - 17), GOLD);
        art.line((x + dx - 1, y - 16), (x + dx + 2, y - 19 + dy), GOLD_LIGHT);
    }
    art.polygon(
        &[(x + 18, y - 8), (x + 14, y - 13), (x + 20, y - 11)],
        BROWN_LIGHT,
    );
    art.ellipse(x + 19, y - 12, 13, 10, INK);
    art.ellipse(x + 20, y - 11, 11, 8, BROWN_LIGHT);
    art.ellipse(x + 26, y - 7, 8, 5, INK);
    art.ellipse(x + 27, y - 6, 6, 3, FUR);
    art.pixel(x + 26, y - 9, INK);
    art.pixel(x + 25, y - 10, WHITE);
    if lead {
        art.ellipse(x + 31, y - 7, 4, 4, RED);
        art.pixel(x + 32, y - 7, RED_LIGHT);
    } else {
        art.rect(x + 32, y - 6, 2, 2, INK);
    }
    // Harness crossing the chest, with a tiny brass bell.
    art.stroke((x + 16, y), (x + 19, y + 9), 3, RED_DARK);
    art.line((x + 16, y), (x + 19, y + 9), RED_LIGHT);
    art.rect(x + 18, y + 5, 3, 3, GOLD);
    art.pixel(x + 19, y + 5, GOLD_LIGHT);
    art.pixel(x + 19, y + 8, INK);
}

fn draw_leg(art: &mut Art<'_>, x: i32, y: i32, phase: usize, color: u32) {
    let (knee_dx, hoof_dx, lift) = [(3, 8, 1), (-2, -6, 4), (-4, -8, 0), (2, 6, 5)][phase];
    let knee = (x + knee_dx, y + 6 - lift / 2);
    let hoof = (x + hoof_dx, y + 13 - lift);
    art.stroke((x, y), knee, 3, INK);
    art.stroke(knee, hoof, 3, INK);
    art.line((x, y), knee, color);
    art.line(knee, hoof, color);
    art.rect(hoof.0 - 1, hoof.1, 4, 2, INK);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Rect {
        Rect {
            left: -1920,
            top: -120,
            right: 0,
            bottom: 960,
        }
    }

    fn start(flight: &mut SantaFlight, screens: &[Rect]) {
        assert!(flight.tick(0.0, screens, true).is_empty());
        let wait = flight.wait;
        // f32 rounds some delays downward; the small extra also keeps this
        // helper independent of such rounding, before the first release.
        assert!(flight.tick(wait as f32 + 0.001, screens, true).is_empty());
        assert!(flight.is_flying());
    }

    #[test]
    fn one_scheduled_flight_visits_every_available_monitor() {
        let screens = [
            screen(),
            Rect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            Rect {
                left: 1920,
                top: -120,
                right: 3840,
                bottom: 960,
            },
        ];
        let mut santa = SantaFlight::new(77);
        start(&mut santa, &screens);
        let gifts = santa.tick(1000.0, &screens, true);
        assert!(!santa.is_flying());
        assert!(santa.route.is_empty());
        for screen in 0..screens.len() {
            assert!(
                gifts.iter().any(|gift| gift.screen == screen),
                "the route must deliver on screen {screen}: {gifts:?}"
            );
        }
        assert!(gifts
            .iter()
            .all(|gift| gift.vx.is_finite() && gift.vy.is_finite()));
    }

    fn route_screens() -> [Rect; 3] {
        [
            Rect {
                left: 1600,
                top: -240,
                right: 3520,
                bottom: 840,
            },
            Rect {
                left: 0,
                top: 120,
                right: 1600,
                bottom: 1020,
            },
            screen(),
        ]
    }

    #[test]
    fn geometry_orders_the_pass_and_keeps_original_input_gift_indices() {
        let ordered = route_screens();
        let invalid = Rect {
            right: ordered[0].left,
            ..ordered[0]
        };
        let shuffled = [ordered[1], invalid, ordered[2], ordered[0], ordered[1]];
        let mut a = SantaFlight::new(85);
        let mut b = SantaFlight::new(85);
        start(&mut a, &ordered);
        start(&mut b, &shuffled);
        assert_eq!(a.route, ordered);
        assert_eq!(b.route, ordered);
        assert_eq!(a.frame(), b.frame());
        let expected = a.tick(1000.0, &ordered, true);
        let actual = b.tick(1000.0, &shuffled, true);
        assert_eq!(expected.len(), actual.len());
        for (left, right) in expected.iter().zip(&actual) {
            assert_eq!(ordered[left.screen], shuffled[right.screen]);
            assert_eq!(
                (left.x, left.y, left.vx, left.vy),
                (right.x, right.y, right.vx, right.vy)
            );
        }
        for index in [0, 2, 3] {
            let count = actual.iter().filter(|gift| gift.screen == index).count();
            assert!((1..=3).contains(&count));
        }
        assert!(actual
            .iter()
            .all(|gift| gift.screen != 1 && gift.screen != 4));
        assert!(actual.windows(2).all(|pair| pair[0].x > pair[1].x));
        assert!(actual.windows(2).all(|pair| ordered
            .iter()
            .position(|area| *area == shuffled[pair[0].screen])
            <= ordered
                .iter()
                .position(|area| *area == shuffled[pair[1].screen])));
    }

    #[test]
    fn one_leftward_pass_crosses_seams_and_gaps_without_resetting_position_or_art() {
        for gap in [0, 700] {
            let mut screens = route_screens();
            screens[0].left += gap;
            screens[0].right += gap;
            let mut santa = SantaFlight::new(49);
            start(&mut santa, &screens);
            let initial = santa.frame().unwrap();
            assert!(initial.x >= screens[0].right);
            assert_eq!(
                santa.flight.as_ref().unwrap().scale,
                1,
                "the smallest display sets one route-wide scale"
            );
            let points = santa.flight.as_ref().unwrap().path.clone();
            for point in &points[1..points.len() - 1] {
                let flight = santa.flight.as_ref().unwrap();
                let before = flight.position(point.at - 1e-6);
                let at = flight.position(point.at);
                let after = flight.position(point.at + 1e-6);
                assert!(before.0 >= at.0 && at.0 >= after.0);
                assert!((after.0 - before.0).abs() < 0.01);
                assert!((after.1 - before.1).abs() < 0.01);
                santa.flight.as_mut().unwrap().age = point.at;
                let frame = santa.frame().unwrap();
                assert_eq!((frame.width, frame.height), (initial.width, initial.height));
                let current = santa.flight.as_ref().unwrap();
                let mut expected = vec![0; frame.pixels.len()];
                draw_sleigh(
                    &mut Art {
                        pixels: &mut expected,
                        stride: frame.width,
                        scale: current.scale,
                        mirror: true,
                    },
                    (point.at * 7.0) as usize % 4,
                    current.releases.len(),
                );
                assert_eq!(frame.pixels, expected);
            }
            santa.flight.as_mut().unwrap().age = 0.0;
            let mut previous = santa.flight.as_ref().unwrap().position(0.0);
            let mut crossed = [false; 2];
            while santa.is_flying() {
                santa.tick(0.037, &screens, true);
                if let Some(flight) = &santa.flight {
                    let position = flight.position(flight.age);
                    assert!(position.0 <= previous.0);
                    assert!(
                        (position.0 - previous.0).abs() < 30.0,
                        "seam teleported: {previous:?} -> {position:?}"
                    );
                    assert!((position.1 - previous.1).abs() < 30.0);
                    for (index, edge) in [screens[0].left, screens[1].left].into_iter().enumerate()
                    {
                        crossed[index] |=
                            previous.0 > f64::from(edge) && position.0 <= f64::from(edge);
                    }
                    previous = position;
                }
            }
            assert_eq!(crossed, [true; 2]);
            assert!(previous.0 + initial.width as f64 <= f64::from(screen().left));
        }
    }

    #[test]
    fn stacked_and_overlapping_horizontal_ranges_keep_their_own_delivery_zones() {
        let screens = [
            Rect {
                left: -800,
                top: -1000,
                right: 200,
                bottom: -200,
            },
            Rect {
                left: -1000,
                top: 0,
                right: 200,
                bottom: 900,
            },
            Rect {
                left: -1400,
                top: 1000,
                right: -600,
                bottom: 1700,
            },
        ];
        let mut santa = SantaFlight::new(70);
        start(&mut santa, &screens);
        let flight = santa.flight.as_ref().unwrap();
        assert!(flight.path.windows(2).all(|pair| pair[0].x >= pair[1].x));
        assert!(flight
            .path
            .windows(2)
            .any(|pair| pair[0].x == pair[1].x && pair[0].y != pair[1].y));
        for release in &flight.releases {
            let area = santa.route[release.screen];
            let (x, y) = flight.position(release.at);
            assert!(x + flight.bag_x() >= f64::from(area.left));
            assert!(x + flight.bag_x() < f64::from(area.right));
            assert!(y >= f64::from(area.top));
            assert!(y + (HEIGHT * flight.scale) as f64 <= f64::from(area.bottom));
        }
        let gifts = santa.tick(f32::MAX, &screens, true);
        for index in 0..screens.len() {
            assert!((1..=3).contains(&gifts.iter().filter(|gift| gift.screen == index).count()));
        }
        assert!(gifts.windows(2).all(|pair| pair[0].x > pair[1].x));
        assert!(gifts
            .iter()
            .all(|gift| gift.vx < 0.0 && gift.vy.is_finite()));
    }

    #[test]
    fn enumeration_changes_preserve_the_pass_and_route_geometry_changes_cancel_it() {
        let screens = route_screens();
        let reordered = [screens[2], screens[0], screens[1]];
        let mut santa = SantaFlight::new(33);
        start(&mut santa, &screens);
        santa.tick(2.0, &screens, true);
        let before = santa.frame().unwrap();
        let age = santa.flight.as_ref().unwrap().age;
        santa.tick(0.0, &reordered, true);
        assert_eq!(santa.frame().unwrap(), before);
        assert_eq!(santa.flight.as_ref().unwrap().age, age);
        let gifts = santa.tick(1000.0, &reordered, true);
        let mut last = 0;
        for gift in gifts {
            let route_index = screens
                .iter()
                .position(|&area| area == reordered[gift.screen])
                .unwrap();
            assert!(route_index >= last);
            last = route_index;
        }
        for changed in [
            vec![screens[0], screens[1]],
            vec![
                screens[0],
                screens[1],
                Rect {
                    top: screens[2].top + 1,
                    ..screens[2]
                },
            ],
            vec![
                screens[0],
                screens[1],
                screens[2],
                Rect {
                    left: -2900,
                    top: 0,
                    right: -2000,
                    bottom: 800,
                },
            ],
        ] {
            let mut santa = SantaFlight::new(33);
            start(&mut santa, &screens);
            assert!(santa.tick(f32::NAN, &changed, true).is_empty());
            assert!(!santa.is_flying());
            assert!(santa.route.is_empty());
            assert!((90.0..210.0).contains(&santa.wait));
        }
    }

    #[test]
    fn first_and_repeat_delays_stay_in_range_and_exit_is_beyond_the_edge() {
        for seed in 0..100 {
            let mut santa = SantaFlight::new(seed);
            let screens = [screen()];
            santa.tick(0.0, &screens, true);
            assert!((25.0..65.0).contains(&santa.wait));
            santa.tick(24.999, &screens, true);
            assert!(!santa.is_flying());
            santa.tick((santa.wait + 0.001) as f32, &screens, true);
            let flight = santa.flight.as_ref().unwrap();
            let frame = santa.frame().unwrap();
            assert!(frame.x >= screen().right);
            let remaining = flight.duration - flight.age - 0.001;
            santa.tick(remaining as f32, &screens, true);
            let frame = santa.frame().unwrap();
            assert!(frame.x + frame.width as i32 <= screen().left);
            santa.tick(0.01, &screens, true);
            assert!(!santa.is_flying());
            assert!((90.0..210.0).contains(&santa.wait));
            santa.tick((santa.wait - 0.01) as f32, &screens, true);
            assert!(!santa.is_flying());
            santa.tick(0.02, &screens, true);
            assert!(santa.is_flying());
        }
    }

    #[test]
    fn every_flight_releases_one_to_three_unique_separated_real_gifts() {
        let mut counts = [false; 3];
        for seed in 0..180 {
            let mut santa = SantaFlight::new(seed);
            start(&mut santa, &[screen()]);
            let count = santa.flight.as_ref().unwrap().releases.len();
            counts[count - 1] = true;
            let mut gifts = Vec::new();
            while santa.is_flying() {
                gifts.extend(santa.tick(0.071, &[screen()], true));
            }
            assert_eq!(gifts.len(), count);
            assert!((1..=3).contains(&gifts.len()));
            for gift in &gifts {
                assert_eq!(gift.screen, 0);
                assert!(gift.x >= screen().left as f32 + 1920.0 * 0.16);
                assert!(gift.x <= screen().right as f32 - 1920.0 * 0.16);
                assert!((screen().top as f32..screen().bottom as f32).contains(&gift.y));
                assert!(gift.vx.is_finite() && gift.vy.is_finite());
                assert!(gift.vx < 0.0);
                assert!((8.0..200.0).contains(&gift.vy));
            }
            for pair in gifts.windows(2) {
                assert!((pair[1].x - pair[0].x).abs() > 1920.0 * 0.15);
                assert!(pair[1].x < pair[0].x);
            }
            assert!(santa.tick(0.0, &[screen()], true).is_empty());
            assert!(santa.tick(1.0, &[screen()], true).is_empty());
        }
        assert_eq!(counts, [true; 3]);
    }

    #[test]
    fn coarse_ticks_emit_the_same_releases_once_without_a_catchup_storm() {
        let screens = route_screens();
        for seed in 0..30 {
            let mut fine = SantaFlight::new(seed);
            let mut coarse = SantaFlight::new(seed);
            start(&mut fine, &screens);
            start(&mut coarse, &screens);
            let mut expected = Vec::new();
            while fine.is_flying() {
                expected.extend(fine.tick(0.016, &screens, true));
            }
            assert_eq!(coarse.tick(10_000.0, &screens, true), expected);
            assert!(!coarse.is_flying());
            assert!(coarse.tick(0.0, &screens, true).is_empty());
            assert!((90.0..210.0).contains(&coarse.wait));
        }
    }

    #[test]
    fn disabling_cancels_immediately_and_reenabling_gets_a_fresh_first_delay() {
        let mut santa = SantaFlight::new(19);
        assert!(santa.tick(1000.0, &[screen()], false).is_empty());
        assert!(!santa.is_flying());
        start(&mut santa, &[screen()]);
        assert!(santa.tick(1000.0, &[screen()], false).is_empty());
        assert!(!santa.is_flying());
        assert!(santa.frame().is_none());
        assert!(santa.tick(1000.0, &[screen()], false).is_empty());
        santa.tick(0.0, &[screen()], true);
        assert!((25.0..65.0).contains(&santa.wait));
        santa.tick(24.999, &[screen()], true);
        assert!(!santa.is_flying());
        santa.tick((santa.wait + 0.001) as f32, &[screen()], true);
        assert!(santa.is_flying());
        // Cancellation is also independent of whether dt itself is usable.
        santa.tick(f32::NAN, &[screen()], false);
        assert!(!santa.is_flying());
    }

    #[test]
    fn screen_indices_follow_the_passed_slice_and_missing_geometry_cancels() {
        let other = Rect {
            left: 50,
            top: 0,
            right: 1970,
            bottom: 1080,
        };
        let invalid = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut santa = SantaFlight::new(7);
        start(&mut santa, &[screen()]);
        let gifts = santa.tick(20.0, &[invalid, invalid, screen()], true);
        assert!(!gifts.is_empty());
        assert!(gifts.iter().all(|gift| gift.screen == 2));

        for replacement in [
            vec![],
            vec![other],
            vec![screen(), other],
            vec![Rect {
                right: 1,
                ..screen()
            }],
        ] {
            let mut santa = SantaFlight::new(8);
            start(&mut santa, &[screen()]);
            assert!(santa.tick(30.0, &replacement, true).is_empty());
            assert!(!santa.is_flying());
            assert!(santa.frame().is_none());
            assert!((90.0..210.0).contains(&santa.wait));
        }
    }

    #[test]
    fn unavailable_screens_and_invalid_time_never_create_phantom_deliveries() {
        let mut santa = SantaFlight::new(0);
        assert!(santa.tick(1000.0, &[], true).is_empty());
        assert!(!santa.is_flying());
        let invalid = Rect {
            left: i32::MAX,
            top: 0,
            right: i32::MIN,
            bottom: 1080,
        };
        assert!(santa.tick(1000.0, &[invalid], true).is_empty());
        assert!(!santa.is_flying());
        assert!(santa.tick(0.0, &[invalid, screen()], true).is_empty());
        assert!(santa.is_flying());
        let before = santa.frame().unwrap();
        for dt in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(santa.tick(dt, &[invalid, screen()], true).is_empty());
            assert_eq!(santa.frame().unwrap(), before);
        }
        let gifts = santa.tick(f32::MAX, &[invalid, screen()], true);
        assert!((1..=3).contains(&gifts.len()));
        assert!(gifts.iter().all(|gift| gift.screen == 1));
    }

    #[test]
    fn art_is_premultiplied_crisp_mirrored_and_the_reindeer_animate() {
        let mut santa = SantaFlight::new(55);
        start(&mut santa, &[screen()]);
        let mut frame = FlightFrame::default();
        assert!(santa.frame_into(&mut frame));
        assert_eq!((frame.width, frame.height), (320, 128));
        assert_eq!(frame.pixels.len(), frame.width * frame.height);
        assert!(frame.pixels.contains(&0));
        for color in [INK, RED, GOLD, WHITE, BROWN] {
            assert!(frame.pixels.iter().filter(|&&pixel| pixel == color).count() > 20);
        }
        for &pixel in &frame.pixels {
            let alpha = pixel >> 24;
            assert!((pixel >> 16 & 255) <= alpha);
            assert!((pixel >> 8 & 255) <= alpha);
            assert!((pixel & 255) <= alpha);
        }
        let mut unmirrored = vec![0; frame.pixels.len()];
        let flight = santa.flight.as_ref().unwrap();
        draw_sleigh(
            &mut Art {
                pixels: &mut unmirrored,
                stride: frame.width,
                scale: flight.scale,
                mirror: false,
            },
            (flight.age * 7.0) as usize % 4,
            flight.releases.len() - flight.released,
        );
        for y in 0..frame.height {
            for x in 0..frame.width {
                assert_eq!(
                    frame.pixels[y * frame.width + x],
                    unmirrored[y * frame.width + frame.width - 1 - x]
                );
            }
        }
        santa.flight.as_mut().unwrap().age += 1.0 / 7.0;
        let moving = santa.frame().unwrap();
        assert_ne!(moving.pixels, frame.pixels);
        let capacity = frame.pixels.capacity();
        santa.tick(0.0, &[screen()], false);
        assert!(!santa.frame_into(&mut frame));
        assert_eq!((frame.width, frame.height), (0, 0));
        assert!(frame.pixels.is_empty());
        assert_eq!(frame.pixels.capacity(), capacity);
    }
}

//! Seasonal particle simulation shared by the desktop overlay.
//!
//! This module has no platform dependencies. Its bounded, seeded simulation can
//! be tested independently of the native renderer.

/// The seasonal particle effect shown above the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Season {
    /// No seasonal particles.
    #[default]
    Off,
    Winter,
    Autumn,
    Summer,
    Spring,
}

impl Season {
    /// Stable lowercase name suitable for settings and menu identifiers.
    pub const fn key(self) -> &'static str {
        match self {
            Season::Off => "off",
            Season::Winter => "winter",
            Season::Autumn => "autumn",
            Season::Summer => "summer",
            Season::Spring => "spring",
        }
    }

    /// Parse a season key, accepting surrounding whitespace and ASCII case.
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if value.eq_ignore_ascii_case("off") {
            Some(Season::Off)
        } else if value.eq_ignore_ascii_case("winter") {
            Some(Season::Winter)
        } else if value.eq_ignore_ascii_case("autumn") {
            Some(Season::Autumn)
        } else if value.eq_ignore_ascii_case("summer") {
            Some(Season::Summer)
        } else if value.eq_ignore_ascii_case("spring") {
            Some(Season::Spring)
        } else {
            None
        }
    }
}

/// A visual particle type. These are simple shapes, never interactive objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleKind {
    Snowflake,
    AutumnLeaf,
    SummerLeaf,
    Fluff,
    Petal,
    SpringLeaf,
}

/// One screen-local particle in logical pixel coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    /// Radius used by the pixel renderer.
    pub size: f32,
    pub angle: f32,
    pub spin: f32,
    pub phase: f32,
    pub kind: ParticleKind,
}

/// Maximum simulation population per screen.
pub const MAX_PARTICLES: usize = 96;
const MIN_PARTICLES: usize = 12;
const PARTICLES_PER_AREA: f64 = 72_000.0;
/// Maximum persistent material cells per monitor. Full cells spill into debris.
pub const MAX_WINDOW_MATERIAL: usize = 160;
/// Detached material is coalesced conservatively when this population is full.
pub const MAX_MATERIAL_DEBRIS: usize = 384;
const MAX_DIMENSION: u32 = 32_768;
const MAX_DT: f32 = 0.05;
const ORIGIN_EPSILON: f32 = 0.25;

/// An exposed horizontal window top, in screen-local coordinates.
///
/// `key` identifies the host HWND, not an exposed fragment. `host_left` and
/// `host_top` are the unclipped full window origin. Occlusion or a right/bottom
/// resize may change `left`/`right` without moving that origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LandingSurface {
    pub key: usize,
    pub host_left: f32,
    pub host_top: f32,
    pub left: f32,
    pub right: f32,
    pub y: f32,
}

/// Persistent seasonal material on a visible window edge.
///
/// `amount` uses the same units as Field: six square pixels per unit.
/// `blocks` is a legacy bounded decorative hint, never the snow volume or height.
/// Leaves, petals and fluff also settle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowSnow {
    pub x: f32,
    pub y: f32,
    pub blocks: u8,
    pub kind: ParticleKind,
    pub amount: f32,
}

/// A conservative transfer to the desktop floor. Consume this instead of
/// multiplying `landings()` by the normal precipitation amount.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialLanding {
    pub x: f32,
    pub amount: f32,
    pub kind: ParticleKind,
}

/// Detached real material. Its visual particle retains its kind and velocity;
/// `amount` can represent multiple grains after conservative coalescing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialDebris {
    pub particle: Particle,
    pub amount: f32,
    ignore_key: Option<usize>,
    ignore_for: f32,
}

#[derive(Clone, Copy, Debug)]
struct Support {
    key: usize,
    host_left: f32,
    host_top: f32,
}

/// A deterministic screen-local particle simulation.
#[derive(Clone, Debug)]
pub struct Weather {
    season: Season,
    seed: u64,
    rng: u64,
    width: u32,
    height: u32,
    elapsed: f32,
    wind_phase: f32,
    particles: Vec<Particle>,
    landings: Vec<f32>,
    landing_amounts: Vec<MaterialLanding>,
    window_snow: Vec<WindowSnow>,
    supports: Vec<Support>,
    debris: Vec<MaterialDebris>,
    debris_scratch: Vec<MaterialDebris>,
    last_pet: Option<crate::seasonal::Pet>,
    shared_snow: bool,
}

impl Weather {
    /// Create a simulation with a stable seed. Each monitor should use its own seed.
    pub fn new(seed: u64) -> Self {
        let seed = if seed == 0 {
            0x9e37_79b9_7f4a_7c15
        } else {
            seed
        };
        Self {
            season: Season::Off,
            seed,
            rng: seed,
            width: 0,
            height: 0,
            elapsed: 0.0,
            wind_phase: 0.0,
            particles: Vec::new(),
            landings: Vec::new(),
            landing_amounts: Vec::new(),
            window_snow: Vec::with_capacity(MAX_WINDOW_MATERIAL),
            supports: Vec::with_capacity(MAX_WINDOW_MATERIAL),
            debris: Vec::with_capacity(MAX_MATERIAL_DEBRIS),
            debris_scratch: Vec::with_capacity(MAX_MATERIAL_DEBRIS),
            last_pet: None,
            shared_snow: false,
        }
    }

    pub fn season(&self) -> Season {
        self.season
    }

    /// Change effects and reset the local population using the original seed.
    pub fn set_season(&mut self, season: Season) {
        if self.season == season {
            return;
        }
        self.season = season;
        self.rng = self.seed;
        self.elapsed = 0.0;
        self.wind_phase = 0.0;
        self.particles.clear();
        self.landings.clear();
        self.landing_amounts.clear();
        self.window_snow.clear();
        self.supports.clear();
        self.debris.clear();
        self.last_pet = None;
        if season != Season::Off && self.valid_dimensions() {
            self.populate();
        }
    }

    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }

    /// Legacy precipitation-only floor positions. Prefer `landing_amounts()`
    /// when receiving detached material, whose amount is not one whole flake.
    pub fn landings(&self) -> &[f32] {
        &self.landings
    }

    /// All floor transfers from the last tick, already expressed in Field units.
    pub fn landing_amounts(&self) -> &[MaterialLanding] {
        &self.landing_amounts
    }

    pub fn window_snow(&self) -> &[WindowSnow] {
        &self.window_snow
    }

    pub fn debris(&self) -> &[MaterialDebris] {
        &self.debris
    }

    pub fn set_shared_snow(&mut self, enabled: bool) {
        self.shared_snow = enabled;
    }

    pub fn take_crossing_snow(&mut self) -> Vec<crate::seasonal::SnowTransfer> {
        if !self.shared_snow || self.season != Season::Winter {
            return Vec::new();
        }
        let mut outgoing = Vec::new();
        self.debris.retain(|snow| {
            let p = snow.particle;
            if p.kind == ParticleKind::Snowflake && (p.x < 0.0 || p.x >= self.width as f32) {
                outgoing.push(crate::seasonal::SnowTransfer {
                    x: p.x,
                    y: p.y,
                    vx: p.vx,
                    vy: p.vy,
                    amount: snow.amount,
                });
                false
            } else {
                true
            }
        });
        outgoing
    }

    pub fn receive_snow(&mut self, snow: crate::seasonal::SnowTransfer) {
        if self.season != Season::Winter || !snow.is_valid() {
            return;
        }
        self.push_debris(MaterialDebris {
            particle: Particle {
                x: snow.x,
                y: snow.y,
                vx: snow.vx,
                vy: snow.vy,
                size: 4.0,
                angle: 0.0,
                spin: 0.0,
                phase: 0.0,
                kind: ParticleKind::Snowflake,
            },
            amount: snow.amount,
            ignore_key: None,
            ignore_for: 0.0,
        });
    }

    /// Scoop real window snow at a screen-local point. Leaves and other kinds
    /// are unaffected. Volume is integrated against the same mound profile
    /// used by the renderer, then removed exactly once from its host.
    pub fn take_window_snow(&mut self, x: f32, y: f32, radius: f32) -> f32 {
        if ![x, y, radius].iter().all(|v| v.is_finite()) || radius <= 0.0 {
            return 0.0;
        }
        let snapshot = self.window_snow.clone();
        let mut taken = 0.0;
        for index in (0..snapshot.len()).rev() {
            let pile = snapshot[index];
            if pile.kind != ParticleKind::Snowflake {
                continue;
            }
            let left = (x - radius).floor();
            let right = (x + radius).ceil();
            let mut area = 0.0;
            let step = ((right - left) / 512.0).max(1.0);
            let mut column = left + step * 0.5;
            while column < right {
                let dx = column - x;
                let circle = (radius * radius - dx * dx).max(0.0).sqrt();
                let height = crate::seasonal::snow_mound_height(column - pile.x, pile.amount);
                let total_height: f32 = snapshot
                    .iter()
                    .filter(|other| other.kind == ParticleKind::Snowflake && other.y == pile.y)
                    .map(|other| crate::seasonal::snow_mound_height(column - other.x, other.amount))
                    .sum();
                if total_height > 0.0 {
                    // Same-level piles add in the renderer. Share the scoop
                    // proportionally, so their visible common crest is pickable.
                    let overlap =
                        (pile.y.min(y + circle) - (pile.y - total_height).max(y - circle)).max(0.0);
                    area += overlap * height / total_height * step;
                }
                column += step;
            }
            let amount = (area / crate::seasonal::MATERIAL_CELL_WIDTH).min(pile.amount);
            if amount <= 0.0 {
                continue;
            }
            taken += amount;
            let remaining = pile.amount - amount;
            if remaining <= 0.00001 {
                self.window_snow.swap_remove(index);
                self.supports.swap_remove(index);
                taken += remaining;
            } else {
                self.window_snow[index].amount = remaining;
                self.window_snow[index].blocks = material_blocks(remaining, self.season);
            }
        }
        taken
    }

    /// Insert a released handful at the cursor, retaining its real volume in
    /// the bounded conservative debris pool until a ledge or floor receives it.
    pub fn drop_snow(&mut self, x: f32, y: f32, amount: f32) {
        if self.season != Season::Winter
            || ![x, y, amount].iter().all(|v| v.is_finite())
            || amount <= 0.0
        {
            return;
        }
        self.push_debris(MaterialDebris {
            particle: Particle {
                x,
                y,
                vx: 0.0,
                vy: 20.0,
                size: 4.0,
                angle: 0.0,
                spin: 0.0,
                phase: 0.0,
                kind: ParticleKind::Snowflake,
            },
            amount,
            ignore_key: None,
            ignore_for: 0.0,
        });
    }

    /// Push nearby airborne particles without capturing desktop mouse input.
    pub fn stir(&mut self, x: f32, y: f32, vx: f32, vy: f32, radius: f32) {
        if ![x, y, vx, vy, radius].iter().all(|value| value.is_finite()) || radius <= 0.0 {
            return;
        }
        for particle in &mut self.particles {
            stir_particle(particle, x, y, x, y, vx, vy, radius);
        }
        for debris in &mut self.debris {
            stir_particle(&mut debris.particle, x, y, x, y, vx, vy, radius);
        }
    }

    /// Interact after `tick_with_surfaces`, using monitor-local coordinates.
    /// Swept paths prevent a fast cursor or a walking pet from tunnelling over
    /// a pile. Only actual displaced material enters the bounded debris pool.
    pub fn interact(
        &mut self,
        pointer: Option<crate::seasonal::Pointer>,
        pet: Option<crate::seasonal::Pet>,
        dt: f32,
    ) {
        if !self.valid_dimensions() || self.season == Season::Off || !dt.is_finite() || dt <= 0.0 {
            self.last_pet = None;
            return;
        }
        let step = dt.clamp(0.008, MAX_DT);
        if let Some(pointer) = pointer.filter(|p| {
            [p.x, p.y, p.dx, p.dy].iter().all(|v| v.is_finite()) && p.dx.hypot(p.dy) > 0.1
        }) {
            let vx = (pointer.dx / step).clamp(-900.0, 900.0);
            let vy = (pointer.dy / step).clamp(-700.0, 700.0);
            let from = (pointer.x - pointer.dx, pointer.y - pointer.dy);
            for particle in &mut self.particles {
                stir_particle(particle, from.0, from.1, pointer.x, pointer.y, vx, vy, 75.0);
            }
            for debris in &mut self.debris {
                stir_particle(
                    &mut debris.particle,
                    from.0,
                    from.1,
                    pointer.x,
                    pointer.y,
                    vx,
                    vy,
                    75.0,
                );
            }
            let speed = vx.hypot(vy);
            for index in (0..self.window_snow.len()).rev() {
                let pile = self.window_snow[index];
                let height = if pile.kind == ParticleKind::Snowflake {
                    self.window_snow
                        .iter()
                        .filter(|other| other.kind == ParticleKind::Snowflake && other.y == pile.y)
                        .map(|other| {
                            crate::seasonal::snow_mound_height(pile.x - other.x, other.amount)
                        })
                        .sum()
                } else {
                    pile_height(pile)
                };
                let center_y = pile.y - height * 0.5;
                let distance =
                    segment_distance(pile.x, center_y, from.0, from.1, pointer.x, pointer.y);
                let radius = 14.0 + height * 0.5;
                if distance >= radius {
                    continue;
                }
                let strength = 1.0 - distance / radius;
                let fraction = ((0.20 + speed * 0.0012) * strength).clamp(0.0, 1.0);
                let amount = (pile.amount * fraction).min(pile.amount);
                self.lift_pile(
                    index,
                    amount,
                    vx * 0.35,
                    vy * 0.35 - if pointer.down { 95.0 } else { 40.0 },
                    false,
                );
            }
        }
        let pet = pet.filter(|p| {
            [p.x, p.y, p.width, p.height].iter().all(|v| v.is_finite())
                && p.width > 0.0
                && p.height > 0.0
        });
        if let Some(current) = pet {
            if let Some(previous) = self.last_pet {
                let dx = current.x - previous.x;
                let dy = current.y - previous.y;
                let vx = (dx / step).clamp(-600.0, 600.0);
                let vy = (dy / step).clamp(-500.0, 500.0);
                for particle in &mut self.particles {
                    stir_particle(
                        particle,
                        previous.x,
                        previous.y - previous.height * 0.4,
                        current.x,
                        current.y - current.height * 0.4,
                        vx,
                        vy,
                        current.width.max(60.0),
                    );
                }
                for debris in &mut self.debris {
                    stir_particle(
                        &mut debris.particle,
                        previous.x,
                        previous.y - previous.height * 0.4,
                        current.x,
                        current.y - current.height * 0.4,
                        vx,
                        vy,
                        current.width.max(60.0),
                    );
                }
                // A physical footprint still displaces material when the pet
                // is busy; availability only controls autonomous activities.
                if current.grounded && previous.grounded && dx.abs() > 0.1 {
                    let half_width = current.width.max(previous.width) * 0.5;
                    for index in (0..self.window_snow.len()).rev() {
                        let pile = self.window_snow[index];
                        let foot_x = pile
                            .x
                            .clamp(current.x.min(previous.x), current.x.max(previous.x));
                        let t = ((foot_x - previous.x) / dx).clamp(0.0, 1.0);
                        let foot_y = previous.y + dy * t;
                        let horizontal_gap = (pile.x - foot_x).abs();
                        if horizontal_gap > half_width + 5.0 || (foot_y - pile.y).abs() > 9.0 {
                            continue;
                        }
                        let amount = pile.amount * (0.25 + dx.abs() * 0.04).min(0.85);
                        self.lift_pile(index, amount, vx * 0.3 + dx.signum() * 35.0, -45.0, false);
                    }
                }
            }
        }
        self.last_pet = pet;
    }

    /// Advance with a clamped delta and keep the particle count bounded.
    ///
    /// Invalid or oversized dimensions disable the simulation rather than
    /// allowing unbounded allocations or arithmetic.
    pub fn tick(&mut self, dt: f32, width: u32, height: u32) {
        self.tick_with_surfaces(dt, width, height, &[]);
    }

    /// Advance particles against the desktop floor and any visible window tops.
    pub fn tick_with_surfaces(
        &mut self,
        dt: f32,
        width: u32,
        height: u32,
        surfaces: &[LandingSurface],
    ) {
        self.landings.clear();
        self.landing_amounts.clear();
        if width == 0
            || height == 0
            || width > MAX_DIMENSION
            || height > MAX_DIMENSION
            || (width as u64).saturating_mul(height as u64) > 32_000_000
        {
            self.width = 0;
            self.height = 0;
            self.particles.clear();
            self.window_snow.clear();
            self.supports.clear();
            self.debris.clear();
            self.last_pet = None;
            return;
        }

        let dimensions_changed = self.width != width || self.height != height;
        self.width = width;
        self.height = height;
        if self.season == Season::Off {
            self.particles.clear();
            self.window_snow.clear();
            self.supports.clear();
            self.debris.clear();
            self.last_pet = None;
            return;
        }

        if dimensions_changed {
            self.populate();
            self.last_pet = None;
        }
        let dt = if dt.is_finite() {
            dt.clamp(0.0, MAX_DT)
        } else {
            0.0
        };
        self.elapsed += dt;
        self.wind_phase = wrap_angle(self.wind_phase + dt * 0.31);
        let wind = self.wind_phase.sin() * 12.0 + (self.wind_phase * 0.43).sin() * 4.0;
        let width = width as f32;
        let height = height as f32;
        self.release_unsupported(surfaces, dt);
        self.advance_debris(dt, width, height, wind, surfaces);
        let mut rng = self.rng;

        let mut window_landings = Vec::with_capacity(self.particles.len());
        for particle in &mut self.particles {
            let gust = (self.elapsed * 0.47 + particle.phase).sin();
            let sway = match particle.kind {
                ParticleKind::Snowflake => 8.0,
                ParticleKind::AutumnLeaf => 17.0,
                ParticleKind::SummerLeaf | ParticleKind::SpringLeaf => 11.0,
                ParticleKind::Fluff => 14.0,
                ParticleKind::Petal => 13.0,
            };
            let speed_scale = match particle.kind {
                ParticleKind::Snowflake | ParticleKind::AutumnLeaf => 1.0,
                ParticleKind::SummerLeaf | ParticleKind::SpringLeaf => 0.9,
                ParticleKind::Fluff => 0.62,
                ParticleKind::Petal => 0.85,
            };

            particle.vx *= (-1.8 * dt).exp();
            let settle_speed = match particle.kind {
                ParticleKind::Snowflake => 64.0,
                ParticleKind::Fluff => 16.0,
                _ => 33.0,
            };
            particle.vy += (settle_speed - particle.vy) * (1.0 - (-0.8 * dt).exp());
            let previous_x = particle.x;
            let previous_y = particle.y;
            particle.x += (particle.vx + wind + gust * sway) * dt;
            particle.y += particle.vy * speed_scale * dt;
            particle.angle = wrap_angle(particle.angle + particle.spin * dt);
            particle.phase = wrap_angle(particle.phase + dt * (0.9 + particle.spin.abs() * 0.2));

            let window_landing = crossed_surface(
                previous_x, previous_y, particle.x, particle.y, height, surfaces, None,
            );
            if let Some((surface, x)) = window_landing {
                window_landings.push((surface, x, *particle));
            }
            let margin = particle.size + 8.0;
            let landed_on_floor = particle.y >= height - particle.size;
            if landed_on_floor && window_landing.is_none() {
                let x = particle.x.clamp(0.0, width);
                self.landings.push(x);
                self.landing_amounts.push(MaterialLanding {
                    x,
                    amount: precipitation_amount(self.season),
                    kind: particle.kind,
                });
            }
            if landed_on_floor
                || window_landing.is_some()
                || particle.x < -margin
                || particle.x > width + margin
            {
                particle.x = random_range(&mut rng, 0.0, width.max(1.0));
                particle.y = -random_range(&mut rng, 2.0, (height * 0.28).max(3.0));
                particle.phase = random_range(&mut rng, 0.0, std::f32::consts::TAU);
            }
        }
        self.rng = rng;
        for (surface, x, mut particle) in window_landings {
            let amount = precipitation_amount(self.season);
            let remaining = self.deposit_window_material(x, surface, particle.kind, amount);
            if remaining > 0.0 {
                particle.x = x;
                particle.y = surface.y + 0.5;
                self.push_debris(MaterialDebris {
                    particle,
                    amount: remaining,
                    ignore_key: Some(surface.key),
                    ignore_for: f32::INFINITY,
                });
            }
        }
    }

    /// Keep surviving fragments attached by HWND and full origin. A moving or
    /// missing host sheds at the previous position rather than translating or
    /// deleting its coating. Exposed segment clipping is not host movement.
    fn release_unsupported(&mut self, surfaces: &[LandingSurface], dt: f32) {
        for index in (0..self.window_snow.len()).rev() {
            let support = self.supports[index];
            let pile = self.window_snow[index];
            let host = surfaces
                .iter()
                .filter(|s| valid_surface(s))
                .find(|s| s.key == support.key);
            let moved = host.is_some_and(|s| {
                (s.host_left - support.host_left).abs() > ORIGIN_EPSILON
                    || (s.host_top - support.host_top).abs() > ORIGIN_EPSILON
            });
            let supported = !moved
                && surfaces.iter().any(|s| {
                    valid_surface(s)
                        && s.key == support.key
                        && (s.host_left - support.host_left).abs() <= ORIGIN_EPSILON
                        && (s.host_top - support.host_top).abs() <= ORIGIN_EPSILON
                        && pile.x >= s.left
                        && pile.x <= s.right
                        && (pile.y - s.y).abs() <= ORIGIN_EPSILON
                });
            if supported {
                continue;
            }
            let (vx, vy) = if let Some(host) = host.filter(|_| moved) {
                let step = dt.max(0.008);
                (
                    ((host.host_left - support.host_left) / step * 0.55).clamp(-240.0, 240.0),
                    ((host.host_top - support.host_top) / step * 0.25 + 25.0).clamp(-120.0, 180.0),
                )
            } else {
                (0.0, 25.0)
            };
            self.lift_pile(index, pile.amount, vx, vy, true);
        }
    }

    fn deposit_window_material(
        &mut self,
        x: f32,
        surface: LandingSurface,
        kind: ParticleKind,
        amount: f32,
    ) -> f32 {
        if !amount.is_finite() || amount <= 0.0 || !x.is_finite() || !valid_surface(&surface) {
            return amount;
        }
        let x = ((x / 8.0).floor() * 8.0 + 4.0).clamp(surface.left, surface.right);
        if let Some(index) = self
            .window_snow
            .iter()
            .enumerate()
            .position(|(index, pile)| {
                let support = self.supports[index];
                support.key == surface.key
                    && (support.host_left - surface.host_left).abs() <= ORIGIN_EPSILON
                    && (support.host_top - surface.host_top).abs() <= ORIGIN_EPSILON
                    && pile.kind == kind
                    && (pile.x - x).abs() < 7.9
                    && (pile.y - surface.y).abs() <= ORIGIN_EPSILON
            })
        {
            let pile = &mut self.window_snow[index];
            let accepted = if kind == ParticleKind::Snowflake {
                amount
            } else {
                amount.min((precipitation_amount(self.season) * 16.0 - pile.amount).max(0.0))
            };
            pile.amount += accepted;
            pile.blocks = material_blocks(pile.amount, self.season);
            amount - accepted
        } else if self.window_snow.len() < MAX_WINDOW_MATERIAL {
            let accepted = if kind == ParticleKind::Snowflake {
                amount
            } else {
                amount.min(precipitation_amount(self.season) * 16.0)
            };
            self.window_snow.push(WindowSnow {
                x,
                y: surface.y,
                blocks: material_blocks(accepted, self.season),
                kind,
                amount: accepted,
            });
            self.supports.push(Support {
                key: surface.key,
                host_left: surface.host_left,
                host_top: surface.host_top,
            });
            amount - accepted
        } else {
            // Full ledges are permeable: overflow remains physical debris,
            // rather than disappearing or turning into fresh full-size flakes.
            amount
        }
    }

    fn lift_pile(&mut self, index: usize, amount: f32, vx: f32, vy: f32, moved_host: bool) {
        let pile = self.window_snow[index];
        let support = self.supports[index];
        let take = amount.min(pile.amount).max(0.0);
        if take <= 0.0 {
            return;
        }
        let phase = random_range(&mut self.rng, 0.0, std::f32::consts::TAU);
        let particle = Particle {
            x: pile.x,
            y: pile.y - pile_height(pile) * 0.5,
            vx: vx.clamp(-300.0, 300.0),
            vy: vy.clamp(-240.0, 260.0),
            size: if pile.kind == ParticleKind::Snowflake {
                4.0
            } else {
                6.0
            },
            angle: phase,
            spin: phase.cos() * 2.0,
            phase,
            kind: pile.kind,
        };
        let remaining = pile.amount - take;
        if remaining <= 0.0 {
            self.window_snow.swap_remove(index);
            self.supports.swap_remove(index);
        } else {
            self.window_snow[index].amount = remaining;
            self.window_snow[index].blocks = material_blocks(remaining, self.season);
        }
        self.push_debris(MaterialDebris {
            particle,
            amount: take,
            ignore_key: Some(support.key),
            ignore_for: if moved_host { f32::INFINITY } else { 0.16 },
        });
    }

    fn push_debris(&mut self, debris: MaterialDebris) {
        if debris.amount <= 0.0 || !debris.amount.is_finite() {
            return;
        }
        if self.debris.len() < MAX_MATERIAL_DEBRIS {
            self.debris.push(debris);
            return;
        }
        // The pool is bounded, but material is not discarded at the cap. Merge
        // into the closest same-kind aggregate, retaining mass and momentum.
        let nearest = self
            .debris
            .iter()
            .enumerate()
            .filter(|(_, item)| item.particle.kind == debris.particle.kind)
            .min_by(|(_, a), (_, b)| {
                (a.particle.x - debris.particle.x)
                    .hypot(a.particle.y - debris.particle.y)
                    .total_cmp(
                        &(b.particle.x - debris.particle.x).hypot(b.particle.y - debris.particle.y),
                    )
            })
            .map(|(index, _)| index);
        if let Some(index) = nearest {
            merge_debris(&mut self.debris[index], debris);
        } else {
            // A first grain of a new kind must not become another kind at the
            // cap. Six kinds and 384 slots guarantee an existing equal pair.
            let (first, second) = (0..self.debris.len())
                .find_map(|first| {
                    (first + 1..self.debris.len())
                        .find(|&second| {
                            self.debris[first].particle.kind == self.debris[second].particle.kind
                        })
                        .map(|second| (first, second))
                })
                .expect("bounded pool contains duplicate material kinds");
            let other = self.debris.swap_remove(second);
            merge_debris(&mut self.debris[first], other);
            self.debris.push(debris);
        }
    }

    fn advance_debris(
        &mut self,
        dt: f32,
        width: f32,
        height: f32,
        wind: f32,
        surfaces: &[LandingSurface],
    ) {
        // Move the existing pool aside so collision overflow can safely return
        // to the bounded destination without invalidating the traversal.
        let mut pending = std::mem::take(&mut self.debris);
        self.debris = std::mem::take(&mut self.debris_scratch);
        for mut debris in pending.drain(..) {
            let p = &mut debris.particle;
            let (gravity, drag, flutter, frequency, terminal) = debris_profile(p.kind);
            let previous_x = p.x;
            let previous_y = p.y;
            p.phase = wrap_angle(p.phase + dt * frequency);
            p.vx = p.vx * (-drag * dt).exp() + (wind * 0.25 + p.phase.sin() * flutter) * dt;
            p.vy = ((p.vy + gravity * dt) * (-drag * 0.35 * dt).exp()).min(terminal);
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.angle = wrap_angle(p.angle + (p.spin + p.phase.cos() * flutter * 0.035) * dt);
            if self.shared_snow && p.kind == ParticleKind::Snowflake && (p.x < 0.0 || p.x >= width)
            {
                // The native host routes this aggregate before any local floor
                // can steal it. Standalone simulations retain wall reflection.
                self.push_debris(debris);
                continue;
            }
            if p.x < 0.0 {
                p.x = 0.0;
                p.vx = p.vx.abs() * 0.25;
            } else if p.x > width {
                p.x = width;
                p.vx = -p.vx.abs() * 0.25;
            }
            if debris.ignore_for.is_finite() {
                debris.ignore_for = (debris.ignore_for - dt).max(0.0);
            }
            let ignored = if debris.ignore_for > 0.0 {
                debris.ignore_key
            } else {
                None
            };
            let collision =
                crossed_surface(previous_x, previous_y, p.x, p.y, height, surfaces, ignored);
            if let Some((surface, x)) = collision {
                let remaining = self.deposit_window_material(x, surface, p.kind, debris.amount);
                if remaining > 0.0 {
                    debris.amount = remaining;
                    debris.particle.x = x;
                    debris.particle.y = surface.y + 0.5;
                    debris.ignore_key = Some(surface.key);
                    debris.ignore_for = f32::INFINITY;
                    self.push_debris(debris);
                }
            } else if p.y >= height {
                self.landing_amounts.push(MaterialLanding {
                    x: p.x.clamp(0.0, width),
                    amount: debris.amount,
                    kind: p.kind,
                });
            } else {
                self.push_debris(debris);
            }
        }
        self.debris_scratch = pending;
    }

    fn valid_dimensions(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.width <= MAX_DIMENSION
            && self.height <= MAX_DIMENSION
            && (self.width as u64).saturating_mul(self.height as u64) <= 32_000_000
    }

    fn populate(&mut self) {
        self.particles.clear();
        if self.season == Season::Off || !self.valid_dimensions() {
            return;
        }

        let area = self.width as f64 * self.height as f64;
        let base = (area / PARTICLES_PER_AREA).round() as usize;
        let count = match self.season {
            Season::Spring => ((base as f32 * 0.10).round() as usize).clamp(2, 8),
            Season::Summer => ((base as f32 * 0.55).round() as usize).clamp(7, 48),
            Season::Winter => {
                ((base as f32 * 1.8).round() as usize).clamp(MIN_PARTICLES, MAX_PARTICLES)
            }
            _ => base.clamp(MIN_PARTICLES, MAX_PARTICLES),
        };
        self.particles.reserve(count);
        let mut rng = self.rng;
        for index in 0..count {
            let kind = self.choose_kind(index);
            let (size, vy, spin) = match kind {
                ParticleKind::Snowflake => (
                    random_range(&mut rng, 4.0, 7.0),
                    random_range(&mut rng, 45.0, 82.0),
                    random_range(&mut rng, -0.7, 0.7),
                ),
                ParticleKind::AutumnLeaf => (
                    random_range(&mut rng, 7.0, 11.0),
                    random_range(&mut rng, 22.0, 43.0),
                    random_range(&mut rng, -1.7, 1.7),
                ),
                ParticleKind::SummerLeaf | ParticleKind::SpringLeaf => (
                    random_range(&mut rng, 5.0, 8.0),
                    random_range(&mut rng, 20.0, 39.0),
                    random_range(&mut rng, -1.2, 1.2),
                ),
                ParticleKind::Fluff => (
                    random_range(&mut rng, 4.0, 6.0),
                    random_range(&mut rng, 10.0, 22.0),
                    random_range(&mut rng, -0.25, 0.25),
                ),
                ParticleKind::Petal => (
                    random_range(&mut rng, 5.0, 8.0),
                    random_range(&mut rng, 20.0, 38.0),
                    random_range(&mut rng, -1.0, 1.0),
                ),
            };
            let particle = Particle {
                x: random_range(&mut rng, 0.0, self.width as f32),
                y: if kind == ParticleKind::Snowflake {
                    -random_range(&mut rng, 2.0, self.height as f32 * 0.5)
                } else {
                    random_range(&mut rng, 0.0, self.height as f32)
                },
                vx: random_range(&mut rng, -3.0, 3.0),
                vy,
                size,
                angle: random_range(&mut rng, 0.0, std::f32::consts::TAU),
                spin,
                phase: random_range(&mut rng, 0.0, std::f32::consts::TAU),
                kind,
            };
            self.particles.push(particle);
        }
        self.rng = rng;
    }

    fn choose_kind(&mut self, index: usize) -> ParticleKind {
        match self.season {
            Season::Off => ParticleKind::Snowflake,
            Season::Winter => ParticleKind::Snowflake,
            Season::Autumn => ParticleKind::AutumnLeaf,
            Season::Summer => {
                if index.is_multiple_of(6) {
                    ParticleKind::Fluff
                } else {
                    ParticleKind::SummerLeaf
                }
            }
            Season::Spring => {
                if index.is_multiple_of(4) {
                    ParticleKind::SpringLeaf
                } else {
                    ParticleKind::Petal
                }
            }
        }
    }
}

fn merge_debris(existing: &mut MaterialDebris, debris: MaterialDebris) {
    let total = existing.amount + debris.amount;
    let weight = debris.amount / total;
    existing.particle.x += (debris.particle.x - existing.particle.x) * weight;
    existing.particle.y += (debris.particle.y - existing.particle.y) * weight;
    existing.particle.vx += (debris.particle.vx - existing.particle.vx) * weight;
    existing.particle.vy += (debris.particle.vy - existing.particle.vy) * weight;
    existing.amount = total;
    if existing.ignore_key != debris.ignore_key {
        existing.ignore_key = None;
        existing.ignore_for = 0.0;
    } else {
        existing.ignore_for = existing.ignore_for.max(debris.ignore_for);
    }
}

/// Natural precipitation units, matching the ground scene's existing deposit.
fn precipitation_amount(season: Season) -> f32 {
    match season {
        Season::Winter => 7.0,
        Season::Autumn | Season::Spring => 12.0,
        Season::Summer => 9.0,
        Season::Off => 0.0,
    }
}

fn material_blocks(amount: f32, season: Season) -> u8 {
    (amount / precipitation_amount(season).max(1.0))
        .ceil()
        .clamp(1.0, 16.0) as u8
}

fn pile_height(pile: WindowSnow) -> f32 {
    if pile.kind == ParticleKind::Snowflake {
        crate::seasonal::snow_mound_height(0.0, pile.amount)
    } else {
        ((pile.blocks as f32 / 4.0).ceil() * 4.0).clamp(4.0, 16.0)
    }
}

fn valid_surface(surface: &LandingSurface) -> bool {
    [
        surface.left,
        surface.right,
        surface.y,
        surface.host_left,
        surface.host_top,
    ]
    .iter()
    .all(|v| v.is_finite())
        && surface.left < surface.right
        && surface.y >= 0.0
}

/// The first descending collision along the complete swept path. A later,
/// wider lower ledge cannot steal a hit from the first crossed upper ledge.
fn crossed_surface(
    previous_x: f32,
    previous_y: f32,
    x: f32,
    y: f32,
    floor: f32,
    surfaces: &[LandingSurface],
    ignored_key: Option<usize>,
) -> Option<(LandingSurface, f32)> {
    if y <= previous_y || ![previous_x, previous_y, x, y].iter().all(|v| v.is_finite()) {
        return None;
    }
    surfaces
        .iter()
        .filter(|surface| {
            valid_surface(surface)
                && Some(surface.key) != ignored_key
                && surface.y < floor
                && surface.y >= previous_y
                && surface.y <= y
        })
        .filter_map(|surface| {
            let t = (surface.y - previous_y) / (y - previous_y);
            let at_x = previous_x + (x - previous_x) * t;
            (at_x >= surface.left && at_x <= surface.right).then_some((*surface, at_x))
        })
        .min_by(|(a, _), (b, _)| a.y.total_cmp(&b.y).then(a.key.cmp(&b.key)))
}

fn segment_distance(x: f32, y: f32, from_x: f32, from_y: f32, to_x: f32, to_y: f32) -> f32 {
    let dx = to_x - from_x;
    let dy = to_y - from_y;
    let length_squared = dx * dx + dy * dy;
    let t = if length_squared > 0.0001 {
        (((x - from_x) * dx + (y - from_y) * dy) / length_squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (x - (from_x + dx * t)).hypot(y - (from_y + dy * t))
}

#[allow(clippy::too_many_arguments)]
fn stir_particle(
    particle: &mut Particle,
    from_x: f32,
    from_y: f32,
    to_x: f32,
    to_y: f32,
    vx: f32,
    vy: f32,
    radius: f32,
) {
    let distance = segment_distance(particle.x, particle.y, from_x, from_y, to_x, to_y);
    if distance < radius {
        let strength = (1.0 - distance / radius) * 0.22;
        particle.vx = (particle.vx + vx.clamp(-900.0, 900.0) * strength).clamp(-300.0, 300.0);
        particle.vy = (particle.vy + vy.clamp(-700.0, 700.0) * strength).clamp(-240.0, 260.0);
    }
}

/// Gravity, horizontal drag, flutter force/frequency and terminal fall speed.
/// Snow falls compactly; dry leaves tumble, petals rock and fluff drifts slowly.
fn debris_profile(kind: ParticleKind) -> (f32, f32, f32, f32, f32) {
    match kind {
        ParticleKind::Snowflake => (330.0, 0.45, 8.0, 1.7, 250.0),
        ParticleKind::AutumnLeaf => (125.0, 1.2, 90.0, 4.7, 110.0),
        ParticleKind::SummerLeaf => (110.0, 1.35, 65.0, 3.8, 95.0),
        ParticleKind::SpringLeaf => (95.0, 1.4, 75.0, 4.2, 90.0),
        ParticleKind::Petal => (75.0, 1.6, 48.0, 3.0, 70.0),
        ParticleKind::Fluff => (32.0, 1.9, 30.0, 2.1, 38.0),
    }
}

fn random_range(rng: &mut u64, low: f32, high: f32) -> f32 {
    // xorshift64*: tiny deterministic generator, no additional dependency.
    let mut value = *rng;
    value ^= value >> 12;
    value ^= value << 25;
    value ^= value >> 27;
    *rng = value;
    let next = (value.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32;
    let unit = next as f32 / u32::MAX as f32;
    low + (high - low) * unit
}

fn wrap_angle(angle: f32) -> f32 {
    if angle.is_finite() {
        angle.rem_euclid(std::f32::consts::TAU)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(weather: &Weather) -> [usize; 6] {
        let mut result = [0; 6];
        for particle in weather.particles() {
            let index = match particle.kind {
                ParticleKind::Snowflake => 0,
                ParticleKind::AutumnLeaf => 1,
                ParticleKind::SummerLeaf => 2,
                ParticleKind::Fluff => 3,
                ParticleKind::Petal => 4,
                ParticleKind::SpringLeaf => 5,
            };
            result[index] += 1;
        }
        result
    }

    #[test]
    fn season_keys_round_trip_and_default_is_off() {
        assert_eq!(Season::default(), Season::Off);
        for season in [
            Season::Off,
            Season::Winter,
            Season::Autumn,
            Season::Summer,
            Season::Spring,
        ] {
            assert_eq!(Season::parse(season.key()), Some(season));
        }
        assert_eq!(Season::parse("  SpRiNg "), Some(Season::Spring));
        assert_eq!(Season::parse("monsoon"), None);
    }

    #[test]
    fn seasons_create_only_their_expected_visual_particles() {
        let mut weather = Weather::new(0x1234);
        weather.tick(0.016, 1920, 1080);
        assert!(weather.particles().is_empty());

        weather.set_season(Season::Winter);
        weather.tick(0.016, 1920, 1080);
        let winter = counts(&weather);
        assert!(winter[0] > 0);
        assert_eq!(winter[1..], [0; 5]);

        weather.set_season(Season::Autumn);
        weather.tick(0.016, 1920, 1080);
        let autumn = counts(&weather);
        assert!(autumn[1] > 0);
        assert_eq!(autumn[0] + autumn[2..].iter().sum::<usize>(), 0);

        weather.set_season(Season::Summer);
        weather.tick(0.016, 1920, 1080);
        let summer = counts(&weather);
        assert!(summer[2] > 0);
        assert!(summer[3] > 0);
        assert_eq!(summer[0] + summer[1] + summer[4] + summer[5], 0);

        weather.set_season(Season::Spring);
        weather.tick(0.016, 1920, 1080);
        let spring = counts(&weather);
        assert!(spring[4] > 0);
        assert!(spring[5] > 0);
        assert_eq!(spring[0] + spring[1] + spring[2] + spring[3], 0);
    }

    #[test]
    fn population_is_bounded_and_deterministic() {
        let mut a = Weather::new(77);
        let mut b = Weather::new(77);
        a.set_season(Season::Winter);
        b.set_season(Season::Winter);
        a.tick(0.016, 7000, 4000);
        b.tick(0.016, 7000, 4000);
        assert_eq!(a.particles(), b.particles());
        assert!(a.particles().len() <= MAX_PARTICLES);
        assert_eq!(a.particles().len(), MAX_PARTICLES);
    }

    #[test]
    fn time_step_is_clamped_and_invalid_time_cannot_poison_particles() {
        let mut large_step = Weather::new(99);
        let mut capped_step = Weather::new(99);
        large_step.set_season(Season::Autumn);
        capped_step.set_season(Season::Autumn);
        large_step.tick(3.0, 1280, 720);
        capped_step.tick(MAX_DT, 1280, 720);
        assert_eq!(large_step.particles(), capped_step.particles());

        large_step.tick(f32::NAN, 1280, 720);
        assert!(large_step.particles().iter().all(|p| {
            p.x.is_finite() && p.y.is_finite() && p.angle.is_finite() && p.phase.is_finite()
        }));
    }

    #[test]
    fn particles_recycle_and_oversized_screens_disable_safely() {
        let mut weather = Weather::new(7);
        weather.set_season(Season::Winter);
        weather.tick(0.05, 640, 480);
        let initial_count = weather.particles().len();
        for _ in 0..10_000 {
            weather.tick(0.05, 640, 480);
        }
        assert_eq!(weather.particles().len(), initial_count);
        assert!(weather.particles().iter().all(|p| {
            p.x >= -p.size - 8.0
                && p.x <= 648.0 + p.size + 8.0
                && p.y >= -480.0
                && p.y <= 488.0 + p.size + 8.0
        }));

        weather.tick(0.016, 32_768, 32_768);
        assert!(weather.particles().is_empty());
    }

    #[test]
    fn spring_is_sparse_and_snow_reaches_the_ground_from_above() {
        let mut spring = Weather::new(3);
        spring.set_season(Season::Spring);
        spring.tick(0.02, 1920, 1080);
        assert!(spring.particles().len() <= 6);
        let mut snow = Weather::new(3);
        snow.set_season(Season::Winter);
        snow.tick(0.0, 800, 600);
        assert!(snow.particles().iter().all(|particle| particle.y < 0.0));
        let mut deposited = 0;
        for _ in 0..2000 {
            snow.tick(0.02, 800, 600);
            deposited += snow.landings().len();
        }
        assert!(deposited > 10);
        assert!(snow.particles().len() <= MAX_PARTICLES);
    }

    #[test]
    fn snow_lands_on_window_tops_accumulates_and_falls_when_surface_disappears() {
        let mut weather = Weather::new(31);
        weather.set_season(Season::Winter);
        weather.tick(0.0, 200, 200);
        let surface = LandingSurface {
            key: 71,
            host_left: 32.0,
            host_top: 42.0,
            left: 32.0,
            right: 80.0,
            y: 42.0,
        };
        let flake = |x| Particle {
            x,
            y: 40.0,
            vx: 0.0,
            vy: 80.0,
            size: 5.0,
            angle: 0.0,
            spin: 0.0,
            phase: 0.0,
            kind: ParticleKind::Snowflake,
        };
        weather.particles.clear();
        weather.particles.push(flake(40.0));
        weather.tick_with_surfaces(0.05, 200, 200, &[surface]);
        assert_eq!(weather.window_snow().len(), 1);
        assert_eq!(weather.window_snow()[0].blocks, 1);
        assert!(weather.landings().is_empty());

        weather.particles.clear();
        weather.particles.push(flake(42.0));
        weather.tick_with_surfaces(0.05, 200, 200, &[surface]);
        assert_eq!(weather.window_snow()[0].blocks, 2);

        weather.tick_with_surfaces(0.0, 200, 200, &[]);
        assert!(weather.window_snow().is_empty());
        assert_eq!(weather.debris().len(), 1);
        assert_eq!(weather.debris()[0].amount, 14.0);
        assert!(weather.debris()[0].particle.vy > 0.0);
    }

    #[test]
    fn every_season_uses_particles_large_enough_for_pixel_blocks() {
        for season in [
            Season::Winter,
            Season::Autumn,
            Season::Summer,
            Season::Spring,
        ] {
            let mut weather = Weather::new(43);
            weather.set_season(season);
            weather.tick(0.0, 1920, 1080);
            assert!(
                weather
                    .particles()
                    .iter()
                    .all(|particle| particle.size >= 4.0),
                "{season:?}"
            );
        }
    }

    fn surface(key: usize, y: f32) -> LandingSurface {
        LandingSurface {
            key,
            host_left: 20.0,
            host_top: y,
            left: 20.0,
            right: 150.0,
            y,
        }
    }

    fn resting_weather(
        season: Season,
        kind: ParticleKind,
        amount: f32,
    ) -> (Weather, LandingSurface) {
        let mut weather = Weather::new(31);
        weather.set_season(season);
        weather.tick(0.0, 300, 240);
        weather.particles.clear();
        let surface = surface(11, 60.0);
        assert_eq!(
            weather.deposit_window_material(84.0, surface, kind, amount),
            0.0
        );
        (weather, surface)
    }

    fn mass(weather: &Weather) -> f32 {
        weather.window_snow().iter().map(|p| p.amount).sum::<f32>()
            + weather.debris().iter().map(|p| p.amount).sum::<f32>()
            + weather
                .landing_amounts()
                .iter()
                .map(|p| p.amount)
                .sum::<f32>()
    }

    fn seasonal_kinds() -> [(Season, ParticleKind); 6] {
        [
            (Season::Winter, ParticleKind::Snowflake),
            (Season::Autumn, ParticleKind::AutumnLeaf),
            (Season::Summer, ParticleKind::SummerLeaf),
            (Season::Summer, ParticleKind::Fluff),
            (Season::Spring, ParticleKind::SpringLeaf),
            (Season::Spring, ParticleKind::Petal),
        ]
    }

    #[test]
    fn every_seasonal_kind_lands_on_window_tops_with_the_correct_native_amount() {
        for (season, kind) in seasonal_kinds() {
            let mut weather = Weather::new(3);
            weather.set_season(season);
            weather.tick(0.0, 300, 240);
            weather.particles.clear();
            weather.particles.push(Particle {
                x: 84.0,
                y: 58.0,
                vx: 0.0,
                vy: 150.0,
                size: 5.0,
                angle: 0.0,
                spin: 0.0,
                phase: 0.0,
                kind,
            });
            weather.tick_with_surfaces(0.05, 300, 240, &[surface(11, 60.0)]);
            assert_eq!(weather.window_snow().len(), 1, "{kind:?}");
            let pile = weather.window_snow()[0];
            assert_eq!(pile.kind, kind);
            assert_eq!(pile.amount, precipitation_amount(season));
            assert!(weather.landings().is_empty());
            assert!(weather.landing_amounts().is_empty());
        }
    }

    #[test]
    fn moving_or_removing_a_host_sheds_at_old_coordinates_and_never_teleports_to_it() {
        for (season, kind) in seasonal_kinds() {
            for removed in [false, true] {
                let amount = precipitation_amount(season) * 3.0;
                let (mut weather, old) = resting_weather(season, kind, amount);
                let old_pile = weather.window_snow()[0];
                let moved = LandingSurface {
                    host_left: old.host_left + 2.0,
                    left: old.left + 2.0,
                    right: old.right + 2.0,
                    ..old
                };
                let surfaces = if removed { Vec::new() } else { vec![moved] };
                weather.tick_with_surfaces(0.0, 300, 240, &surfaces);
                assert!(weather.window_snow().is_empty(), "{kind:?}");
                assert_eq!(weather.debris().len(), 1);
                let debris = weather.debris()[0];
                assert_eq!(debris.particle.x, old_pile.x);
                assert!((debris.particle.y - old_pile.y).abs() <= 8.0);
                assert_eq!(debris.amount, amount);
                assert!(debris.particle.vy > 0.0);
                if !removed {
                    assert!(debris.particle.vx > 0.0);
                }
                let mut ground = 0.0;
                for _ in 0..2000 {
                    weather.tick_with_surfaces(0.02, 300, 240, &surfaces);
                    assert!(
                        weather.window_snow().is_empty(),
                        "detached material reattached to moving host: {kind:?}"
                    );
                    assert!((mass(&weather) + ground - amount).abs() < 0.002);
                    ground += weather
                        .landing_amounts()
                        .iter()
                        .map(|p| p.amount)
                        .sum::<f32>();
                    assert!(
                        weather.landings().is_empty(),
                        "debris must not masquerade as full-size new precipitation"
                    );
                    if weather.debris().is_empty() {
                        break;
                    }
                }
                assert!(weather.debris().is_empty(), "{kind:?}");
                assert!((ground - amount).abs() < 0.002);
            }
        }
    }

    #[test]
    fn fragment_clipping_and_right_resize_do_not_impersonate_host_movement() {
        let (mut weather, full) = resting_weather(Season::Winter, ParticleKind::Snowflake, 21.0);
        let clipped = LandingSurface {
            left: 70.0,
            right: 100.0,
            ..full
        };
        weather.tick_with_surfaces(0.02, 300, 240, &[clipped]);
        assert_eq!(weather.window_snow().len(), 1);
        assert!(weather.debris().is_empty());
        let split = [
            LandingSurface { left: 95.0, ..full },
            LandingSurface {
                right: 90.0,
                ..full
            },
        ];
        weather.tick_with_surfaces(0.02, 300, 240, &split);
        assert_eq!(weather.window_snow()[0].amount, 21.0);
        assert!(weather.debris().is_empty());
        let narrowed = LandingSurface {
            right: 70.0,
            ..full
        };
        weather.tick_with_surfaces(0.0, 300, 240, &[narrowed]);
        assert!(weather.window_snow().is_empty());
        assert_eq!(mass(&weather), 21.0);
    }

    #[test]
    fn another_window_at_the_same_edge_does_not_steal_host_identity() {
        let (mut weather, old) = resting_weather(Season::Autumn, ParticleKind::AutumnLeaf, 36.0);
        weather.tick_with_surfaces(
            0.0,
            300,
            240,
            &[LandingSurface {
                key: old.key + 1,
                ..old
            }],
        );
        assert!(weather.window_snow().is_empty());
        assert_eq!(weather.debris()[0].amount, 36.0);
    }

    #[test]
    fn detached_material_collides_with_the_first_lower_ledge_then_reaches_the_floor_once() {
        for (season, kind) in seasonal_kinds() {
            let (mut weather, _) = resting_weather(season, kind, 3.5);
            let lower = LandingSurface {
                left: 0.0,
                right: 300.0,
                ..surface(22, 120.0)
            };
            let lowest = LandingSurface {
                left: 0.0,
                right: 300.0,
                ..surface(33, 170.0)
            };
            weather.tick_with_surfaces(0.0, 300, 240, &[lowest, lower]);
            for _ in 0..1000 {
                weather.tick_with_surfaces(0.02, 300, 240, &[lowest, lower]);
                assert!((mass(&weather) - 3.5).abs() < 0.001);
                if !weather.window_snow().is_empty() {
                    break;
                }
            }
            assert_eq!(weather.window_snow().len(), 1, "{kind:?}");
            assert_eq!(weather.window_snow()[0].y, lower.y);
            assert_eq!(weather.window_snow()[0].amount, 3.5);
            let mut floor_amount = 0.0;
            for _ in 0..2000 {
                weather.tick_with_surfaces(0.02, 300, 240, &[]);
                floor_amount += weather
                    .landing_amounts()
                    .iter()
                    .map(|p| p.amount)
                    .sum::<f32>();
                if weather.debris().is_empty() {
                    break;
                }
            }
            assert!((floor_amount - 3.5).abs() < 0.001, "{kind:?}");
            weather.tick(0.02, 300, 240);
            assert!(weather.landing_amounts().is_empty());
        }
    }

    #[test]
    fn fast_cursor_sweeps_lift_only_real_mass_even_with_an_offscreen_endpoint() {
        use crate::seasonal::Pointer;
        for (season, kind) in seasonal_kinds() {
            let (mut weather, _) = resting_weather(season, kind, 18.0);
            let before = mass(&weather);
            weather.interact(
                Some(Pointer {
                    x: 350.0,
                    y: 58.0,
                    dx: 400.0,
                    down: true,
                    ..Pointer::default()
                }),
                None,
                0.02,
            );
            assert!(!weather.debris().is_empty(), "{kind:?}");
            assert!(weather.debris()[0].particle.vx > 0.0);
            assert!(weather.debris()[0].particle.vy < 0.0);
            assert!((mass(&weather) - before).abs() < 0.001);
            let after = mass(&weather);
            weather.interact(
                Some(Pointer {
                    x: 84.0,
                    y: 58.0,
                    ..Pointer::default()
                }),
                None,
                0.02,
            );
            assert!((mass(&weather) - after).abs() < 0.001);
            weather.interact(
                Some(Pointer {
                    x: f32::NAN,
                    dx: f32::INFINITY,
                    ..Pointer::default()
                }),
                None,
                f32::NAN,
            );
            assert!((mass(&weather) - before).abs() < 0.001);
        }
    }

    #[test]
    fn a_walking_pets_swept_feet_displace_ledge_material_but_a_high_pet_does_not() {
        use crate::seasonal::Pet;
        for (season, kind) in seasonal_kinds() {
            let (mut weather, _) = resting_weather(season, kind, 18.0);
            let pet = Pet {
                x: 20.0,
                y: 60.0,
                width: 24.0,
                height: 28.0,
                facing: 1,
                available: false,
                grounded: true,
            };
            weather.interact(None, Some(pet), 0.02);
            weather.interact(None, Some(Pet { x: 140.0, ..pet }), 0.02);
            assert!(!weather.debris().is_empty(), "{kind:?}");
            assert!((mass(&weather) - 18.0).abs() < 0.001);
            let (mut above, _) = resting_weather(season, kind, 18.0);
            above.interact(None, Some(Pet { y: 20.0, ..pet }), 0.02);
            above.interact(
                None,
                Some(Pet {
                    x: 140.0,
                    y: 20.0,
                    ..pet
                }),
                0.02,
            );
            assert!(above.debris().is_empty());
            assert_eq!(above.window_snow()[0].amount, 18.0);
        }
    }

    #[test]
    fn bounded_cells_and_debris_overflow_preserve_mass_and_material_kind() {
        let (mut weather, surface) =
            resting_weather(Season::Autumn, ParticleKind::AutumnLeaf, 12.0);
        let leftover =
            weather.deposit_window_material(84.0, surface, ParticleKind::AutumnLeaf, 300.0);
        assert_eq!(weather.window_snow()[0].amount + leftover, 312.0);
        assert_eq!(weather.window_snow()[0].blocks, 16);
        assert_eq!(leftover, 120.0);
        for index in 0..MAX_MATERIAL_DEBRIS + 40 {
            weather.push_debris(MaterialDebris {
                particle: Particle {
                    x: (index % 300) as f32,
                    y: 80.0,
                    vx: 5.0,
                    vy: 10.0,
                    size: 6.0,
                    angle: 0.0,
                    spin: 0.0,
                    phase: 0.0,
                    kind: ParticleKind::AutumnLeaf,
                },
                amount: 0.5,
                ignore_key: None,
                ignore_for: 0.0,
            });
        }
        assert_eq!(weather.debris().len(), MAX_MATERIAL_DEBRIS);
        let incoming = MaterialDebris {
            particle: Particle {
                kind: ParticleKind::Petal,
                ..weather.debris()[0].particle
            },
            amount: 0.25,
            ignore_key: None,
            ignore_for: 0.0,
        };
        weather.push_debris(incoming);
        assert_eq!(weather.debris().len(), MAX_MATERIAL_DEBRIS);
        assert!(weather
            .debris()
            .iter()
            .any(|d| d.particle.kind == ParticleKind::Petal && d.amount == 0.25));
        let expected = 192.0 + (MAX_MATERIAL_DEBRIS + 40) as f32 * 0.5 + 0.25;
        assert!((mass(&weather) - expected).abs() < 0.001);
        for index in 0..MAX_WINDOW_MATERIAL + 5 {
            weather.deposit_window_material(
                20.0,
                LandingSurface {
                    key: index + 100,
                    ..surface
                },
                ParticleKind::AutumnLeaf,
                1.0,
            );
        }
        assert!(weather.window_snow().len() <= MAX_WINDOW_MATERIAL);
        assert_eq!(weather.supports.len(), weather.window_snow().len());
        weather.set_season(Season::Off);
        assert!(weather.debris().is_empty());
        assert!(weather.window_snow().is_empty());
        assert!(weather.landing_amounts().is_empty());
    }

    #[test]
    fn unlimited_window_snow_and_scooping_share_the_ground_volume_units() {
        let (mut weather, surface) =
            resting_weather(Season::Winter, ParticleKind::Snowflake, 10_000.0);
        assert_eq!(weather.window_snow()[0].amount, 10_000.0);
        assert!(pile_height(weather.window_snow()[0]) > 16.0);
        assert_eq!(
            weather.deposit_window_material(84.0, surface, ParticleKind::Snowflake, 10_000.0),
            0.0
        );
        let before = mass(&weather);
        let taken = weather.take_window_snow(84.0, 55.0, 20.0);
        assert!(taken > 0.0 && taken < before);
        assert!((mass(&weather) + taken - before).abs() < 0.01);
        weather.drop_snow(200.0, 40.0, taken);
        assert!((mass(&weather) - before).abs() < 0.01);
        let mut ground = 0.0;
        for _ in 0..2000 {
            weather.tick_with_surfaces(0.02, 300, 240, &[surface]);
            assert!((mass(&weather) + ground - before).abs() < 0.02);
            ground += weather
                .landing_amounts()
                .iter()
                .map(|v| v.amount)
                .sum::<f32>();
            if weather.debris().is_empty() {
                break;
            }
        }
        assert!((ground - taken).abs() < 0.02);
    }

    #[test]
    fn a_combined_window_snow_crest_can_be_scooped_above_each_individual_mound() {
        let (mut weather, surface) =
            resting_weather(Season::Winter, ParticleKind::Snowflake, 112.0);
        weather.deposit_window_material(94.0, surface, ParticleKind::Snowflake, 112.0);
        let single = crate::seasonal::snow_mound_height(0.0, 112.0);
        let before = mass(&weather);
        let taken = weather.take_window_snow(89.0, surface.y - single * 1.5, 3.0);
        assert!(taken > 0.0, "visible upper crest must be reachable");
        assert!((mass(&weather) + taken - before).abs() < 0.001);
    }

    #[test]
    fn detached_snow_crosses_monitors_once_with_its_conserved_volume() {
        let mut source = Weather::new(1);
        source.set_season(Season::Winter);
        source.tick(0.0, 300, 240);
        source.particles.clear();
        source.set_shared_snow(true);
        source.receive_snow(crate::seasonal::SnowTransfer {
            x: 299.0,
            y: 80.0,
            vx: 400.0,
            vy: 10.0,
            amount: 12.5,
        });
        source.tick(0.02, 300, 240);
        let crossing = source.take_crossing_snow();
        assert_eq!(crossing.len(), 1);
        assert!(source.take_crossing_snow().is_empty());
        assert!(source.debris().is_empty());
        let mut target = Weather::new(2);
        target.set_season(Season::Winter);
        target.tick(0.0, 300, 240);
        target.particles.clear();
        target.receive_snow(crate::seasonal::SnowTransfer {
            x: crossing[0].x - 300.0,
            ..crossing[0]
        });
        assert_eq!(target.debris().len(), 1);
        assert_eq!(mass(&target), 12.5);
        assert_eq!(target.debris()[0].particle.vx, crossing[0].vx);
        assert_eq!(target.debris()[0].particle.vy, crossing[0].vy);
    }

    #[test]
    fn detached_snow_falls_faster_while_leaves_petals_and_fluff_flutter() {
        let mut velocities = Vec::new();
        for (season, kind) in seasonal_kinds() {
            let (mut weather, _) = resting_weather(season, kind, 7.0);
            weather.tick_with_surfaces(0.0, 300, 240, &[]);
            for _ in 0..10 {
                weather.tick(0.02, 300, 240);
            }
            let debris = weather.debris()[0];
            assert!(debris.particle.y > 58.0);
            velocities.push((kind, debris.particle.vy));
            if kind != ParticleKind::Snowflake {
                assert!(debris.particle.vx.abs() > 0.05);
            }
        }
        let snow = velocities[0].1;
        assert!(velocities.iter().skip(1).all(|(_, speed)| snow > *speed));
    }

    #[test]
    fn off_releases_all_simulated_particles() {
        let mut weather = Weather::new(10);
        weather.set_season(Season::Summer);
        weather.tick(0.016, 800, 600);
        assert!(!weather.particles().is_empty());
        weather.set_season(Season::Off);
        assert!(weather.particles().is_empty());
        weather.tick(0.016, 800, 600);
        assert!(weather.particles().is_empty());
    }
}

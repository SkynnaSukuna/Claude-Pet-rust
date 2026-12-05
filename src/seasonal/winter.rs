//! Winter play: the pet gathers real ground snow for snowballs and snowmen.
//!
//! The scene is deliberately self-contained so the seasonal host can persist
//! reward counts without coupling them to the visual animation state.

use super::{Canvas, Cleaner, Field, Input, PetAction, PetRequest};

const MAX_REWARDS: usize = 12;
const MAX_SNOWBALLS: usize = 8;
const MAX_SNOWMEN: usize = 8;
const BALL_MASS: f32 = 1.2;
const BOULDER_MASS: f32 = 8.0;
const GATHER_RADIUS: f32 = 46.0;
const CLEANER_INTERVAL: f32 = 180.0;
const SNOWMAN_REST: f32 = 22.0;
const SNOWMAN_MELT_DELAY: f32 = 75.0;
const SNOWMAN_MELT_TIME: f32 = 25.0;
const SNOWMAN_HIT_HEIGHT: f32 = 112.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Snowballs,
    Boulders,
}

#[derive(Clone, Copy, Debug)]
struct Snowball {
    id: u64,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    mass: f32,
    splash: f32,
    manual: bool,
}
#[derive(Clone, Copy, Debug)]
struct Boulder {
    id: u64,
    x: f32,
    target_x: f32,
    mass: f32,
}
#[derive(Clone, Copy, Debug)]
struct Snowman {
    id: u64,
    x: f32,
    y: f32,
    mass: f32,
    age: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToyKind {
    Penguin,
    Train,
    Lantern,
    BubbleMachine,
}
impl ToyKind {
    fn from_index(index: usize) -> Self {
        match index % 4 {
            0 => Self::Penguin,
            1 => Self::Train,
            2 => Self::Lantern,
            _ => Self::BubbleMachine,
        }
    }
    fn index(self) -> usize {
        match self {
            Self::Penguin => 0,
            Self::Train => 1,
            Self::Lantern => 2,
            Self::BubbleMachine => 3,
        }
    }
}
#[derive(Clone, Copy, Debug)]
struct Toy {
    kind: ToyKind,
    x: f32,
    floor: f32,
    phase: f32,
}
/// Seeded winter activities and the bounded set of gift toys.
#[derive(Clone, Debug)]
pub struct Winter {
    rng: u64,
    width: f32,
    floor: f32,
    elapsed: f32,
    rest_until: f32,
    stage: Stage,
    snowballs_thrown: u8,
    forming_mass: f32,
    forming_x: f32,
    rolling_mass: f32,
    rolling_x: f32,
    stack_x: Option<f32>,
    boulders: Vec<Boulder>,
    snowballs: Vec<Snowball>,
    snowmen: Vec<Snowman>,
    pub(super) cleaner: Cleaner,
    next_object_id: u64,
    dragged: Option<WinterDrag>,
    rewards: [u32; 4],
    toys: Vec<Toy>,
}

#[derive(Clone, Copy, Debug)]
struct WinterDrag {
    id: u64,
    offset_x: f32,
    offset_y: f32,
}

impl Winter {
    /// Create a deterministic winter scene.
    pub fn new(seed: u64) -> Self {
        let seed = if seed == 0 {
            0x9e37_79b9_7f4a_7c15
        } else {
            seed
        };
        Self {
            rng: seed,
            width: 1.0,
            floor: 1.0,
            elapsed: 0.0,
            rest_until: 0.0,
            stage: Stage::Snowballs,
            snowballs_thrown: 0,
            forming_mass: 0.0,
            forming_x: 0.0,
            rolling_mass: 0.0,
            rolling_x: 0.0,
            stack_x: None,
            boulders: Vec::with_capacity(3),
            snowballs: Vec::with_capacity(MAX_SNOWBALLS),
            snowmen: Vec::with_capacity(MAX_SNOWMEN),
            cleaner: Cleaner::new(CLEANER_INTERVAL),
            next_object_id: 1,
            dragged: None,
            rewards: [0; 4],
            toys: Vec::with_capacity(MAX_REWARDS),
        }
    }

    /// Advance the scene and optionally request a nearby grounded pet action.
    /// Snow is removed from `field` before it becomes a snowball or snowman.
    pub fn tick(&mut self, dt: f32, field: &mut Field, input: Input) -> Option<PetRequest> {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.05)
        } else {
            0.0
        };
        let old_width = self.width;
        let old_floor = self.floor;
        self.width = finite_dimension(input.width, self.width);
        self.floor = finite_dimension(input.floor, self.floor);
        if self.width != old_width || self.floor != old_floor {
            for toy in &mut self.toys {
                toy.x = (toy.x / old_width.max(1.0) * self.width).clamp(0.0, self.width);
                toy.floor = self.floor;
            }
        }
        field.resize(self.width, self.floor);
        self.elapsed += dt;
        self.tick_snowballs(dt, field);
        self.tick_boulders(dt);
        self.tick_snowmen(dt);
        self.tick_toys(dt);
        if let Some(pointer) = input.pointer.filter(|pointer| pointer.ctrl_click) {
            if self.snowballs.len() < MAX_SNOWBALLS
                && pointer.x.is_finite()
                && pointer.y.is_finite()
            {
                let id = self.take_object_id();
                self.snowballs.push(Snowball {
                    id,
                    manual: true,
                    x: pointer.x.clamp(4.0, (self.width - 4.0).max(4.0)),
                    y: pointer.y.clamp(4.0, (self.floor - 4.0).max(4.0)),
                    vx: cursor_throw_vx(pointer.dx, dt),
                    vy: cursor_throw_vy(pointer.dy, dt),
                    mass: 0.0,
                    splash: 0.0,
                });
            }
        }
        let cleaned_snowman =
            if let Some((left, right)) = self.cleaner.tick(dt, field, CLEANER_INTERVAL) {
                self.clean_swept_objects(left, right)
            } else {
                false
            };

        let pet = input.pet?;
        if cleaned_snowman && pet.available && pet.grounded {
            return Some(PetRequest::at(pet.x, self.floor, PetAction::Sad));
        }
        if !pet.available
            || !pet.grounded
            || !pet.x.is_finite()
            || !pet.y.is_finite()
            || pet.x < 0.0
            || pet.x > self.width
        {
            return None;
        }
        if self.elapsed < self.rest_until {
            return None;
        }
        if (pet.y - self.floor).abs() > 24.0 {
            let target = field.richest().unwrap_or(pet.x);
            return Some(PetRequest::at(
                clamp_target(target, pet.width, self.width),
                self.floor,
                PetAction::Gather,
            ));
        }
        if self.snowmen.len() >= MAX_SNOWMEN {
            return None;
        }
        if self.stage == Stage::Snowballs && self.snowballs.len() >= MAX_SNOWBALLS {
            return None;
        }

        if self.stage == Stage::Boulders && self.boulders.len() >= 3 {
            let site = self.stack_x.unwrap_or(pet.x);
            let boulders_arrived = self
                .boulders
                .iter()
                .all(|boulder| (boulder.x - boulder.target_x).abs() <= 1.0);
            if (pet.x - site).abs() <= 52.0 && boulders_arrived {
                let mass = self.boulders.iter().map(|boulder| boulder.mass).sum();
                let id = self.take_object_id();
                self.snowmen.push(Snowman {
                    id,
                    x: site,
                    y: self.floor,
                    mass,
                    age: 0.0,
                });
                self.boulders.clear();
                self.stack_x = None;
                self.stage = Stage::Snowballs;
                self.rest_until = self.elapsed + SNOWMAN_REST;
                return Some(PetRequest::at(pet.x, self.floor, PetAction::Build));
            }
            return Some(PetRequest::at(
                clamp_target(site, pet.width, self.width),
                self.floor,
                PetAction::Build,
            ));
        }

        let facing = if pet.facing == 0 {
            1
        } else {
            pet.facing.signum()
        };
        let half_width = if pet.width.is_finite() {
            pet.width.max(0.0) * 0.5
        } else {
            0.0
        };
        let gather_radius = (half_width + 12.0).clamp(GATHER_RADIUS, 256.0);
        let (amount, action) = match self.stage {
            Stage::Snowballs => {
                self.forming_x = pet.x;
                let needed = (BALL_MASS - self.forming_mass).max(0.0);
                let gathered = field.gather(pet.x, gather_radius, (2.2 * dt).min(needed));
                self.forming_mass += gathered;
                if self.forming_mass + 0.0001 >= BALL_MASS {
                    let id = self.take_object_id();
                    self.snowballs.push(Snowball {
                        id,
                        manual: false,
                        x: pet.x,
                        y: (pet.y - pet.height.max(12.0) * 0.55).max(0.0),
                        vx: f32::from(facing) * 165.0,
                        vy: -155.0,
                        mass: self.forming_mass,
                        splash: 0.0,
                    });
                    self.forming_mass = 0.0;
                    self.snowballs_thrown += 1;
                    if self.snowballs_thrown >= 3 {
                        self.stage = Stage::Boulders;
                        self.snowballs_thrown = 0;
                    }
                    (gathered, PetAction::Throw)
                } else {
                    (gathered, PetAction::Gather)
                }
            }
            Stage::Boulders => {
                self.rolling_x = pet.x;
                let needed = (BOULDER_MASS - self.rolling_mass).max(0.0);
                let gathered = field.gather(pet.x, gather_radius, (2.2 * dt).min(needed));
                self.rolling_mass += gathered;
                if self.rolling_mass + 0.0001 >= BOULDER_MASS {
                    let site = *self.stack_x.get_or_insert(pet.x);
                    let id = self.take_object_id();
                    self.boulders.push(Boulder {
                        id,
                        x: pet.x,
                        target_x: site,
                        mass: self.rolling_mass,
                    });
                    self.rolling_mass = 0.0;
                    if self.boulders.len() >= 3 {
                        return Some(PetRequest::at(
                            clamp_target(site, pet.width, self.width),
                            self.floor,
                            PetAction::Build,
                        ));
                    }
                }
                (gathered, PetAction::Roll)
            }
        };
        if amount > 0.0 {
            Some(PetRequest::at(pet.x, self.floor, action))
        } else {
            field.richest().map(|x| {
                PetRequest::at(
                    clamp_target(x, pet.width, self.width),
                    self.floor,
                    PetAction::Gather,
                )
            })
        }
    }

    /// Draw the snow play, cleaner, snowmen, and animated reward toys.
    pub fn draw(&self, canvas: &mut Canvas<'_>) {
        for ball in &self.snowballs {
            if ball.splash > 0.0 {
                let spread = 3.0 + (0.4 - ball.splash).max(0.0) * 30.0;
                for i in 0..5 {
                    let angle = i as f32 * 1.2566 + self.elapsed * 3.0;
                    canvas.rect(
                        ball.x + angle.cos() * spread,
                        ball.y + angle.sin() * spread,
                        3.0,
                        3.0,
                        0xfffaffff,
                    );
                }
            } else {
                canvas.disc(ball.x, ball.y, 5.0, 0xffeffaff);
                canvas.pixel(ball.x as i32 - 2, ball.y as i32 - 1, 0xffbddce9);
            }
        }
        if self.forming_mass > 0.0 {
            let radius = 3.0 + (self.forming_mass / BALL_MASS).clamp(0.0, 1.0) * 4.0;
            canvas.disc(self.forming_x, self.floor - 13.0, radius, 0xfff4fbff);
            canvas.pixel(
                self.forming_x as i32 - 2,
                (self.floor - 15.0) as i32,
                0xffbddce9,
            );
        }
        for (index, boulder) in self.boulders.iter().enumerate() {
            draw_boulder(canvas, boulder.x, self.floor - index as f32 * 2.0, 20.0);
        }
        if self.rolling_mass > 0.0 {
            let growth = (self.rolling_mass / BOULDER_MASS).clamp(0.0, 1.0);
            draw_boulder(
                canvas,
                self.rolling_x,
                self.floor - (7.0 + growth * 14.0),
                7.0 + growth * 14.0,
            );
        }
        for snowman in &self.snowmen {
            draw_snowman(canvas, snowman.x, snowman.y, snowman.mass, snowman.age);
        }
        self.cleaner.draw(canvas, self.floor, true);
        for toy in &self.toys {
            draw_toy(canvas, toy);
        }
    }

    /// Open a gift, awarding one animated toy from the four winter designs.
    /// The collection is capped at twelve; there is no separate manual award.
    pub fn open_gift(&mut self, x: f32, floor: f32) {
        if self.toys.len() >= MAX_REWARDS {
            return;
        }
        let kind = ToyKind::from_index(self.random_u32() as usize % 4);
        self.rewards[kind.index()] += 1;
        let floor = if floor.is_finite() { floor } else { self.floor };
        let x = if x.is_finite() {
            x.clamp(0.0, self.width)
        } else {
            self.width * 0.5
        };
        let phase = self.random_unit() * std::f32::consts::TAU;
        self.toys.push(Toy {
            kind,
            x,
            floor,
            phase,
        });
    }

    /// Remove every animated gift toy and reset its persisted counts.
    pub fn clear_rewards(&mut self) {
        self.rewards = [0; 4];
        self.toys.clear();
    }

    /// Number of currently held toys, bounded by twelve.
    pub fn reward_count(&self) -> usize {
        self.toys.len().min(MAX_REWARDS)
    }

    /// Counts in penguin, train, aurora lantern, and star bubble machine order.
    pub fn reward_counts(&self) -> [u32; 4] {
        self.rewards
    }

    /// Restore persisted toy counts, bounding malformed totals to twelve.
    pub fn restore_rewards(&mut self, counts: [u32; 4]) {
        let mut remaining = MAX_REWARDS as u32;
        self.rewards = [0; 4];
        for (index, count) in counts.into_iter().enumerate() {
            let restored = count.min(remaining);
            self.rewards[index] = restored;
            remaining -= restored;
        }
        self.toys.clear();
        let total = self.rewards.iter().sum::<u32>() as usize;
        for kind_index in 0..4 {
            for _ in 0..self.rewards[kind_index] {
                let index = self.toys.len();
                let x = self.width * (index as f32 + 1.0) / (total as f32 + 1.0);
                self.toys.push(Toy {
                    kind: ToyKind::from_index(kind_index),
                    x,
                    floor: self.floor,
                    phase: (index as f32 * 2.399_963_1) % std::f32::consts::TAU,
                });
            }
        }
    }

    fn take_object_id(&mut self) -> u64 {
        let id = self.next_object_id;
        self.next_object_id = self.next_object_id.wrapping_add(1).max(1);
        id
    }

    /// Whether the pointer is over a draggable winter object.
    pub fn hit_test(&self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        self.snowballs
            .iter()
            .any(|ball| (x - ball.x).abs() <= 12.0 && (y - ball.y).abs() <= 12.0)
            || self
                .boulders
                .iter()
                .any(|ball| (x - ball.x).abs() <= 24.0 && (y - (self.floor - 18.0)).abs() <= 24.0)
            || self.snowmen.iter().any(|snowman| {
                (x - snowman.x).abs() <= 42.0
                    && y >= snowman.y - SNOWMAN_HIT_HEIGHT
                    && y <= snowman.y + 2.0
            })
    }

    /// Grab the topmost draggable snow object at a local screen point.
    pub fn begin_drag(&mut self, x: f32, y: f32) -> bool {
        if !self.hit_test(x, y) {
            return false;
        }
        let ball = self
            .snowballs
            .iter()
            .rev()
            .find(|ball| (x - ball.x).abs() <= 12.0 && (y - ball.y).abs() <= 12.0);
        if let Some(ball) = ball {
            self.dragged = Some(WinterDrag {
                id: ball.id,
                offset_x: ball.x - x,
                offset_y: ball.y - y,
            });
            return true;
        }
        if let Some(ball) = self
            .boulders
            .iter()
            .rev()
            .find(|ball| (x - ball.x).abs() <= 24.0 && (y - (self.floor - 18.0)).abs() <= 24.0)
        {
            self.dragged = Some(WinterDrag {
                id: ball.id,
                offset_x: ball.x - x,
                offset_y: 0.0,
            });
            return true;
        }
        if let Some(snowman) = self.snowmen.iter().rev().find(|snowman| {
            (x - snowman.x).abs() <= 42.0
                && y >= snowman.y - SNOWMAN_HIT_HEIGHT
                && y <= snowman.y + 2.0
        }) {
            self.dragged = Some(WinterDrag {
                id: snowman.id,
                offset_x: snowman.x - x,
                offset_y: snowman.y - y,
            });
            return true;
        }
        false
    }

    pub fn drag_to(&mut self, x: f32, y: f32) {
        let Some(drag) = self.dragged else { return };
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        let target_x = (x + drag.offset_x).clamp(12.0, (self.width - 12.0).max(12.0));
        if let Some(ball) = self.snowballs.iter_mut().find(|ball| ball.id == drag.id) {
            ball.x = target_x;
            ball.y = (y + drag.offset_y).clamp(8.0, (self.floor - 4.0).max(8.0));
            ball.vx = 0.0;
            ball.vy = 0.0;
            return;
        }
        if let Some(ball) = self.boulders.iter_mut().find(|ball| ball.id == drag.id) {
            ball.x = target_x;
            ball.target_x = target_x;
            self.stack_x = Some(target_x);
            for other in &mut self.boulders {
                other.target_x = target_x;
            }
            return;
        }
        if let Some(snowman) = self
            .snowmen
            .iter_mut()
            .find(|snowman| snowman.id == drag.id)
        {
            snowman.x = target_x;
            snowman.y = (y + drag.offset_y).clamp(SNOWMAN_HIT_HEIGHT.min(self.floor), self.floor);
        }
    }

    pub fn end_drag(&mut self) {
        self.dragged = None;
    }

    fn tick_snowballs(&mut self, dt: f32, field: &mut Field) {
        for ball in &mut self.snowballs {
            if self.dragged.is_some_and(|drag| drag.id == ball.id) {
                continue;
            }
            if ball.mass <= 0.0 && !ball.manual {
                ball.splash = (ball.splash - dt).max(0.0);
                continue;
            }
            ball.x += ball.vx * dt;
            ball.y += ball.vy * dt;
            ball.vy += 310.0 * dt;
            if ball.x < 3.0 || ball.x > self.width - 3.0 {
                ball.vx = -ball.vx;
                ball.x = ball.x.clamp(3.0, (self.width - 3.0).max(3.0));
            }
            if ball.y >= self.floor - 4.0 {
                ball.y = self.floor - 3.0;
                ball.vy = 0.0;
                ball.vx = 0.0;
                if ball.mass > 0.0 {
                    field.deposit(ball.x, ball.mass);
                }
                ball.splash = 0.4;
                ball.mass = 0.0;
                ball.manual = false;
            }
        }
        self.snowballs
            .retain(|ball| ball.mass > 0.0 || ball.splash > 0.0 || ball.manual);
    }

    fn tick_boulders(&mut self, dt: f32) {
        let step = 130.0 * dt;
        for boulder in &mut self.boulders {
            if self.dragged.is_some_and(|drag| drag.id == boulder.id) {
                continue;
            }
            let distance = boulder.target_x - boulder.x;
            if distance.abs() <= step {
                boulder.x = boulder.target_x;
            } else {
                boulder.x += distance.signum() * step;
            }
        }
    }

    fn tick_snowmen(&mut self, dt: f32) {
        for snowman in &mut self.snowmen {
            if self.dragged.is_some_and(|drag| drag.id == snowman.id) {
                continue;
            }
            snowman.age += dt;
        }
        self.snowmen
            .retain(|snowman| snowman.age < SNOWMAN_MELT_DELAY + SNOWMAN_MELT_TIME);
    }

    fn tick_toys(&mut self, dt: f32) {
        for toy in &mut self.toys {
            toy.phase = (toy.phase + dt * 2.4) % std::f32::consts::TAU;
        }
    }

    fn clean_swept_objects(&mut self, left: f32, right: f32) -> bool {
        let (material, snowman) = self.sweep_objects(left, right);
        self.cleaner.collect(material);
        snowman
    }

    pub(super) fn sweep_objects(&mut self, left: f32, right: f32) -> (f32, bool) {
        let in_range = |x: f32| x >= left && x <= right;
        let dragged = self.dragged.map(|drag| drag.id);
        let mut material = 0.0;
        self.snowballs.retain(|ball| {
            let remove =
                Some(ball.id) != dragged && in_range(ball.x) && ball.y >= self.floor - 32.0;
            if remove {
                material += ball.mass;
            }
            !remove
        });
        self.boulders.retain(|boulder| {
            if Some(boulder.id) != dragged && in_range(boulder.x) {
                material += boulder.mass;
                false
            } else {
                true
            }
        });
        if self.boulders.is_empty() {
            self.stack_x = None;
        }
        let previous_snowmen = self.snowmen.len();
        self.snowmen.retain(|snowman| {
            if Some(snowman.id) != dragged && in_range(snowman.x) && snowman.y >= self.floor - 24.0
            {
                material += snowman.mass;
                false
            } else {
                true
            }
        });
        let snowman_removed = self.snowmen.len() < previous_snowmen;
        if self.forming_mass > 0.0 && in_range(self.forming_x) {
            material += self.forming_mass;
            self.forming_mass = 0.0;
        }
        if self.rolling_mass > 0.0 && in_range(self.rolling_x) {
            material += self.rolling_mass;
            self.rolling_mass = 0.0;
        }
        (material, snowman_removed)
    }

    fn random_u32(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32
    }

    fn random_unit(&mut self) -> f32 {
        self.random_u32() as f32 / u32::MAX as f32
    }

    #[cfg(test)]
    fn carried_snow(&self) -> f32 {
        self.forming_mass
            + self.rolling_mass
            + self.snowballs.iter().map(|ball| ball.mass).sum::<f32>()
            + self
                .boulders
                .iter()
                .map(|boulder| boulder.mass)
                .sum::<f32>()
            + self.snowmen.iter().map(|snowman| snowman.mass).sum::<f32>()
    }
}

fn cursor_throw_vx(dx: f32, dt: f32) -> f32 {
    if !dx.is_finite() {
        return 0.0;
    }
    let sample_dt = if dt.is_finite() { dt.max(0.008) } else { 0.008 };
    (dx / sample_dt * 0.9).clamp(-650.0, 650.0)
}

fn cursor_throw_vy(dy: f32, dt: f32) -> f32 {
    if !dy.is_finite() {
        return -480.0;
    }
    let sample_dt = if dt.is_finite() { dt.max(0.008) } else { 0.008 };
    (-480.0 + dy / sample_dt * 0.8).clamp(-1050.0, 280.0)
}

fn finite_dimension(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(1.0, 32_768.0)
    } else {
        fallback.clamp(1.0, 32_768.0)
    }
}

fn clamp_target(x: f32, pet_width: f32, width: f32) -> f32 {
    let half = if pet_width.is_finite() {
        pet_width.max(0.0) * 0.5
    } else {
        0.0
    };
    let inset = half.min(width * 0.5);
    x.clamp(inset, (width - inset).max(inset))
}

fn draw_boulder(canvas: &mut Canvas<'_>, x: f32, bottom: f32, radius: f32) {
    canvas.disc(x, bottom - radius, radius, 0xffe8f5fb);
    canvas.disc(
        x - radius * 0.3,
        bottom - radius * 1.2,
        radius * 0.43,
        0xfffaffff,
    );
    canvas.rect(
        x - radius * 0.56,
        bottom - 2.0,
        radius * 1.12,
        2.0,
        0xffbddae8,
    );
}

fn draw_snowman(canvas: &mut Canvas<'_>, x: f32, floor: f32, mass: f32, age: f32) {
    let melt = if age <= SNOWMAN_MELT_DELAY {
        1.0
    } else {
        (1.0 - (age - SNOWMAN_MELT_DELAY) / SNOWMAN_MELT_TIME).clamp(0.0, 1.0)
    };
    if melt <= 0.0 {
        return;
    }
    let scale = (mass / (BOULDER_MASS * 3.0)).clamp(0.95, 1.35) * melt;
    let base_r = 22.0 * scale;
    let middle_r = 16.0 * scale;
    let head_r = 12.0 * scale;
    let base_bottom = floor - 1.0;
    let middle_bottom = base_bottom - base_r * 1.48;
    let head_bottom = middle_bottom - middle_r * 1.5;
    let head_center = head_bottom - head_r;
    let head_top = head_center - head_r;
    let middle_center = middle_bottom - middle_r;

    // Little twig arms sit behind the body so they look tucked into the snow.
    draw_twig(
        canvas,
        x - middle_r * 0.72,
        middle_center + 1.0 * scale,
        -1.0,
        scale,
    );
    draw_twig(
        canvas,
        x + middle_r * 0.72,
        middle_center + 1.0 * scale,
        1.0,
        scale,
    );

    // Three carefully shaded balls, each with a fine outline and a cold shadow.
    draw_snow_sphere(canvas, x, base_bottom, base_r);
    draw_snow_sphere(canvas, x, middle_bottom, middle_r);
    draw_snow_sphere(canvas, x, head_bottom, head_r);

    // A few tiny ice glints make the smooth snow read as freshly packed.
    canvas.detail_rect(
        x - base_r * 0.58,
        base_bottom - base_r * 1.42,
        3.0 * scale,
        1.0 * scale,
        0xffffffff,
    );
    canvas.detail_rect(
        x - base_r * 0.64,
        base_bottom - base_r * 1.34,
        1.0 * scale,
        2.0 * scale,
        0xffd9f4ff,
    );
    canvas.detail_rect(
        x + middle_r * 0.42,
        middle_bottom - middle_r * 1.25,
        2.0 * scale,
        1.0 * scale,
        0xffffffff,
    );

    // A warm little knitted cap with a clean brim and a soft pom-pom.
    let hat_top = head_top - 9.0 * scale;
    canvas.detail_rect(
        x - 11.0 * scale,
        head_top - 2.0 * scale,
        22.0 * scale,
        3.0 * scale,
        0xff24364f,
    );
    canvas.detail_rect(
        x - 8.0 * scale,
        hat_top,
        16.0 * scale,
        10.0 * scale,
        0xff315d88,
    );
    canvas.detail_rect(
        x - 9.0 * scale,
        hat_top + 6.0 * scale,
        18.0 * scale,
        3.0 * scale,
        0xffc84958,
    );
    canvas.detail_rect(
        x - 6.0 * scale,
        hat_top + 7.0 * scale,
        12.0 * scale,
        1.0 * scale,
        0xfff28b86,
    );
    canvas.detail_disc(
        x + 7.0 * scale,
        hat_top + 1.0 * scale,
        3.0 * scale,
        0xfff8fdff,
    );
    canvas.detail_rect(
        x + 6.0 * scale,
        hat_top,
        1.0 * scale,
        2.0 * scale,
        0xffffffff,
    );

    // Friendly face: bright eyes, soft cheeks, a tapered carrot and a smile.
    let eye_y = head_center - 1.0 * scale;
    canvas.detail_disc(x - 4.2 * scale, eye_y, 1.55 * scale, 0xff213449);
    canvas.detail_disc(x + 3.0 * scale, eye_y, 1.55 * scale, 0xff213449);
    canvas.detail_rect(
        x - 4.8 * scale,
        eye_y - 1.0 * scale,
        1.0 * scale,
        1.0 * scale,
        0xffffffff,
    );
    canvas.detail_rect(
        x + 2.4 * scale,
        eye_y - 1.0 * scale,
        1.0 * scale,
        1.0 * scale,
        0xffffffff,
    );
    canvas.detail_disc(
        x - 7.6 * scale,
        head_center + 3.5 * scale,
        2.0 * scale,
        0xffffb5b2,
    );
    canvas.detail_disc(
        x + 6.5 * scale,
        head_center + 3.5 * scale,
        2.0 * scale,
        0xffffb5b2,
    );
    canvas.detail_rect(
        x + 1.0 * scale,
        head_center + 1.0 * scale,
        7.0 * scale,
        2.0 * scale,
        0xffffa452,
    );
    canvas.detail_rect(
        x + 6.0 * scale,
        head_center + 1.5 * scale,
        3.0 * scale,
        1.0 * scale,
        0xffe77b45,
    );
    for offset in [-2.0_f32, 0.0, 2.0, 4.0] {
        canvas.detail_rect(
            x + offset * scale,
            head_center + 6.0 * scale,
            1.0 * scale,
            1.0 * scale,
            0xff596b7b,
        );
    }

    // A layered cranberry scarf wraps the neck and trails down one side.
    let scarf_y = middle_bottom - middle_r * 1.06;
    canvas.detail_rect(
        x - 13.0 * scale,
        scarf_y,
        26.0 * scale,
        4.0 * scale,
        0xff9f354d,
    );
    canvas.detail_rect(
        x - 11.0 * scale,
        scarf_y,
        20.0 * scale,
        1.0 * scale,
        0xfff1767d,
    );
    canvas.detail_rect(
        x + 6.0 * scale,
        scarf_y + 3.0 * scale,
        5.0 * scale,
        11.0 * scale,
        0xffc84958,
    );
    canvas.detail_rect(
        x + 6.0 * scale,
        scarf_y + 11.0 * scale,
        5.0 * scale,
        2.0 * scale,
        0xff9f354d,
    );
    canvas.detail_rect(
        x + 7.0 * scale,
        scarf_y + 5.0 * scale,
        1.0 * scale,
        4.0 * scale,
        0xfff28b86,
    );

    // Three little coal buttons follow the curve of the belly.
    for (offset, button_scale) in [(-0.6_f32, 1.0_f32), (-0.35, 0.95), (0.05, 0.9)] {
        canvas.detail_disc(
            x + 2.0 * scale,
            middle_center + offset * middle_r,
            button_scale * scale,
            0xff33495f,
        );
    }
    canvas.detail_disc(
        x + 3.0 * scale,
        base_bottom - base_r * 0.48,
        1.0 * scale,
        0xff405b70,
    );
}

fn draw_snow_sphere(canvas: &mut Canvas<'_>, x: f32, bottom: f32, radius: f32) {
    let rows = radius.ceil() as i32;
    for row in -rows..=rows {
        let dy = row as f32 + 0.5;
        if dy.abs() >= radius {
            continue;
        }
        let half = (radius * radius - dy * dy).sqrt();
        let y = bottom - radius + dy;
        // One cool outline, inset by a pixel for a crisp rounded silhouette.
        canvas.detail_rect(x - half - 1.0, y, (half + 1.0) * 2.0, 1.0, 0xffafc9d8);
        if half <= 1.0 {
            continue;
        }
        let inside = half - 1.0;
        let shade = if dy > radius * 0.48 {
            0xffc8deea
        } else if dy > radius * 0.05 {
            0xffe3f1f7
        } else {
            0xfff5fbff
        };
        canvas.detail_rect(x - inside, y, inside * 2.0, 1.0, shade);
        // A narrow blue reflection along the right edge gives the sphere depth.
        if inside > radius * 0.48 {
            canvas.detail_rect(x + inside - 1.0, y, 1.0, 1.0, 0xffc1dae8);
        }
    }
    // Broad, short highlights are gentler than a single flat white patch.
    canvas.detail_rect(
        x - radius * 0.58,
        bottom - radius * 1.38,
        radius * 0.46,
        1.0,
        0xffffffff,
    );
    canvas.detail_rect(
        x - radius * 0.61,
        bottom - radius * 1.28,
        radius * 0.22,
        1.0,
        0xfffaffff,
    );
}

fn draw_twig(canvas: &mut Canvas<'_>, x: f32, y: f32, direction: f32, scale: f32) {
    for step in 0..=8 {
        let t = step as f32 / 8.0;
        canvas.detail_rect(
            x + direction * t * 14.0 * scale,
            y - t * 6.0 * scale,
            2.0 * scale,
            2.0 * scale,
            0xff76533f,
        );
    }
    for step in 0..=4 {
        let t = step as f32 / 4.0;
        canvas.detail_rect(
            x + direction * (8.0 + t * 5.0) * scale,
            y - (3.0 + t * 5.0) * scale,
            2.0 * scale,
            2.0 * scale,
            0xff8e684b,
        );
    }
}

fn draw_toy(canvas: &mut Canvas<'_>, toy: &Toy) {
    let bob = toy.phase.sin() * 2.0;
    let x = toy.x;
    let floor = toy.floor - bob;
    match toy.kind {
        ToyKind::Penguin => {
            canvas.disc(x, floor - 16.0, 11.0, 0xff283c55);
            canvas.disc(x, floor - 14.0, 7.0, 0xfff7fbff);
            canvas.rect(x - 5.0, floor - 22.0, 3.0, 3.0, 0xffffffff);
            canvas.rect(x + 2.0, floor - 22.0, 3.0, 3.0, 0xffffffff);
            canvas.rect(x - 2.0, floor - 17.0, 5.0, 3.0, 0xffffa64d);
            canvas.rect(x - 8.0, floor - 3.0, 6.0, 3.0, 0xffffb957);
            canvas.rect(x + 2.0, floor - 3.0, 6.0, 3.0, 0xffffb957);
        }
        ToyKind::Train => {
            canvas.rect(x - 20.0, floor - 18.0, 37.0, 13.0, 0xffd94855);
            canvas.rect(x - 13.0, floor - 26.0, 12.0, 9.0, 0xff4c8cb5);
            canvas.rect(x + 4.0, floor - 25.0, 12.0, 9.0, 0xfff3bc4c);
            canvas.disc(x - 10.0, floor - 3.0, 4.0, 0xff29384b);
            canvas.disc(x + 9.0, floor - 3.0, 4.0, 0xff29384b);
            canvas.rect(x - 24.0, floor - 21.0, 7.0, 3.0, 0xffffdc83);
        }
        ToyKind::Lantern => {
            canvas.rect(x - 11.0, floor - 25.0, 22.0, 22.0, 0xff394b7d);
            canvas.rect(x - 7.0, floor - 21.0, 14.0, 14.0, 0xff71d6e8);
            canvas.rect(x - 13.0, floor - 28.0, 26.0, 4.0, 0xffe1b45e);
            canvas.rect(x - 13.0, floor - 3.0, 26.0, 4.0, 0xffe1b45e);
            canvas.line(x - 7.0, floor - 28.0, x, floor - 35.0, 2.0, 0xffe1b45e);
            canvas.line(x, floor - 35.0, x + 7.0, floor - 28.0, 2.0, 0xffe1b45e);
            canvas.disc(x, floor - 14.0, 4.0 + bob.abs(), 0xfffff2ab);
        }
        ToyKind::BubbleMachine => {
            canvas.rect(x - 12.0, floor - 16.0, 24.0, 13.0, 0xff7354a6);
            canvas.rect(x - 7.0, floor - 21.0, 14.0, 7.0, 0xffdbeaff);
            canvas.disc(x - 7.0, floor - 25.0 - bob.abs(), 3.0, 0xff9be8f4);
            canvas.disc(x + 2.0, floor - 31.0 + bob.abs(), 4.0, 0xffffd77a);
            canvas.disc(x + 11.0, floor - 24.0 - bob.abs(), 2.0, 0xffc6afff);
            canvas.line(x - 4.0, floor - 6.0, x + 5.0, floor - 6.0, 2.0, 0xffffee9c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seasonal::Pet;

    fn input(x: f32, available: bool, grounded: bool) -> Input {
        Input {
            width: 800.0,
            height: 500.0,
            floor: 420.0,
            pointer: None,
            pet: Some(Pet {
                x,
                y: 420.0,
                width: 40.0,
                height: 40.0,
                facing: 1,
                available,
                grounded,
            }),
        }
    }

    #[test]
    fn snow_is_only_gathered_near_an_available_grounded_pet() {
        let mut winter = Winter::new(9);
        let mut field = Field::default();
        field.resize(800.0, 420.0);
        field.deposit(400.0, 30.0);
        let initial = field.total();
        let remote = winter
            .tick(0.05, &mut field, input(40.0, true, true))
            .unwrap();
        assert_eq!(remote.action, PetAction::Gather);
        assert!((remote.x - 400.0).abs() < 10.0);
        assert_eq!(field.total(), initial);

        let mut on_ledge = input(400.0, true, true);
        on_ledge.pet.as_mut().unwrap().y = 360.0;
        let ledge_request = winter.tick(0.05, &mut field, on_ledge).unwrap();
        assert_eq!(ledge_request.action, PetAction::Gather);
        assert_eq!(ledge_request.y, 420.0);
        assert_eq!(field.total(), initial);

        assert!(winter
            .tick(0.05, &mut field, input(400.0, false, true))
            .is_none());
        assert_eq!(field.total(), initial);
        assert!(winter
            .tick(0.05, &mut field, input(400.0, true, false))
            .is_none());
        assert_eq!(field.total(), initial);
        assert_eq!(
            winter
                .tick(0.05, &mut field, input(400.0, true, true))
                .unwrap()
                .action,
            PetAction::Gather
        );
        assert!(field.total() < initial);
    }

    #[test]
    fn pet_gets_a_break_after_building_and_returns_to_gathering_afterward() {
        let mut winter = Winter::new(12);
        let mut field = Field::default();
        field.resize(800.0, 420.0);
        field.deposit(400.0, 20.0);
        winter.rest_until = 10.0;
        let initial = field.total();

        assert!(winter
            .tick(0.05, &mut field, input(400.0, true, true))
            .is_none());
        assert_eq!(field.total(), initial);

        winter.rest_until = 0.0;
        assert!(winter
            .tick(0.05, &mut field, input(400.0, true, true))
            .is_some());
        assert!(field.total() < initial);
    }

    #[test]
    fn ctrl_click_launches_a_manual_snowball_without_consuming_snow() {
        let mut winter = Winter::new(5);
        let mut field = Field::default();
        field.resize(800.0, 420.0);
        field.deposit(400.0, 25.0);
        let initial_snow = field.total();
        let mut pointer = super::super::Pointer {
            x: 220.0,
            y: 160.0,
            dx: 4.0,
            dy: -3.0,
            down: true,
            left_pressed: true,
            left_released: false,
            ctrl_down: true,
            ctrl_click: true,
        };
        let mut input = input(40.0, false, false);
        input.pointer = Some(pointer);
        winter.tick(0.02, &mut field, input);
        assert_eq!(winter.snowballs.len(), 1);
        let ball = winter.snowballs[0];
        assert!(ball.manual);
        assert_eq!((ball.x, ball.y), (220.0, 160.0));
        assert!((ball.vx - 180.0).abs() < 0.01);
        assert!((ball.vy + 600.0).abs() < 0.01);
        assert!(cursor_throw_vx(0.0, 0.02).abs() < 0.01);
        assert_eq!(cursor_throw_vy(0.0, 0.02), -480.0);
        assert_eq!(cursor_throw_vx(10_000.0, 0.001), 650.0);
        assert!(ball.vy < -400.0);
        assert_eq!(field.total(), initial_snow);

        pointer.ctrl_click = false;
        input.pointer = Some(pointer);
        winter.tick(0.02, &mut field, input);
        assert_eq!(
            winter.snowballs.len(),
            1,
            "held Ctrl+click is a single launch"
        );
    }

    #[test]
    fn snowmen_snowballs_and_boulders_can_be_dragged() {
        let mut winter = Winter::new(15);
        winter.width = 800.0;
        winter.floor = 420.0;
        winter.snowballs.push(Snowball {
            id: 1,
            x: 220.0,
            y: 180.0,
            vx: 0.0,
            vy: 0.0,
            mass: 1.0,
            splash: 0.0,
            manual: false,
        });
        winter.snowmen.push(Snowman {
            id: 2,
            x: 400.0,
            y: 420.0,
            mass: 24.0,
            age: 0.0,
        });
        winter.boulders.push(Boulder {
            id: 3,
            x: 600.0,
            target_x: 600.0,
            mass: 8.0,
        });
        assert!(winter.begin_drag(220.0, 180.0));
        winter.drag_to(300.0, 250.0);
        assert_eq!(
            (winter.snowballs[0].x, winter.snowballs[0].y),
            (300.0, 250.0)
        );
        winter.end_drag();
        assert!(winter.begin_drag(400.0, 360.0));
        winter.drag_to(520.0, 280.0);
        assert_eq!(winter.snowmen[0].x, 520.0);
        assert_eq!(winter.snowmen[0].y, 340.0);
        winter.end_drag();
        assert!(winter.begin_drag(600.0, 402.0));
        winter.drag_to(500.0, 402.0);
        assert_eq!(winter.boulders[0].x, 500.0);
        assert_eq!(winter.boulders[0].target_x, 500.0);
    }

    #[test]
    fn cleaner_makes_the_grounded_pet_sad_after_sweeping_its_snowman() {
        let mut winter = Winter::new(27);
        winter.width = 800.0;
        winter.floor = 420.0;
        winter.cleaner.active = true;
        winter.cleaner.x = 345.0;
        winter.snowmen.push(Snowman {
            id: 1,
            x: 380.0,
            y: 420.0,
            mass: 24.0,
            age: 0.0,
        });
        let mut field = Field::default();
        field.resize(800.0, 420.0);
        let request = winter.tick(0.05, &mut field, input(390.0, true, true));
        assert_eq!(request.unwrap().action, PetAction::Sad);
        assert!(winter.snowmen.is_empty());
    }

    #[test]
    fn cleaner_leaves_held_objects_and_raised_snowmen_in_place() {
        let mut winter = Winter::new(28);
        winter.width = 800.0;
        winter.floor = 420.0;
        winter.snowmen.push(Snowman {
            id: 1,
            x: 380.0,
            y: 420.0,
            mass: 24.0,
            age: 0.0,
        });
        assert!(winter.begin_drag(380.0, 360.0));
        assert_eq!(winter.sweep_objects(0.0, 800.0), (0.0, false));
        winter.drag_to(380.0, 200.0);
        winter.end_drag();
        assert_eq!(winter.sweep_objects(0.0, 800.0), (0.0, false));
        assert_eq!(winter.snowmen.len(), 1);
        winter.snowmen[0].y = winter.floor;
        assert_eq!(winter.sweep_objects(0.0, 800.0), (24.0, true));
        winter.boulders.push(Boulder {
            id: 2,
            x: 400.0,
            target_x: 400.0,
            mass: 8.0,
        });
        assert!(winter.begin_drag(400.0, 402.0));
        assert_eq!(winter.sweep_objects(0.0, 800.0), (0.0, false));
        winter.end_drag();
        assert_eq!(winter.sweep_objects(0.0, 800.0), (8.0, false));
    }

    #[test]
    fn snowman_stays_still_without_breathing_animation() {
        let mut winter = Winter::new(19);
        winter.width = 320.0;
        winter.floor = 190.0;
        winter.snowmen.push(Snowman {
            id: 1,
            x: 160.0,
            y: 190.0,
            mass: 24.0,
            age: 0.0,
        });
        let mut first = vec![0; 320 * 220];
        winter.draw(&mut Canvas {
            pixels: &mut first,
            stride: 320,
        });
        winter.elapsed = 8.3;
        let mut second = vec![0; 320 * 220];
        winter.draw(&mut Canvas {
            pixels: &mut second,
            stride: 320,
        });
        assert_eq!(first, second);
    }

    #[test]
    fn snowman_has_three_detailed_snow_spheres_and_visibly_melts_before_disappearing() {
        let mut pixels = vec![0; 320 * 220];
        {
            let mut canvas = Canvas {
                pixels: &mut pixels,
                stride: 320,
            };
            draw_snowman(&mut canvas, 160.0, 190.0, 24.0, 0.0);
        }
        let shaded_snow = pixels.iter().filter(|&&pixel| pixel == 0xffe3f1f7).count();
        let bright_snow = pixels.iter().filter(|&&pixel| pixel == 0xfff5fbff).count();
        let coal = pixels.iter().filter(|&&pixel| pixel == 0xff33495f).count();
        assert!(shaded_snow > 100);
        assert!(bright_snow > 30);
        assert!(coal >= 2, "the belly has visible coal buttons");

        let mut winter = Winter::new(14);
        winter.width = 320.0;
        winter.floor = 190.0;
        winter.snowmen.push(Snowman {
            id: 1,
            x: 160.0,
            y: 190.0,
            mass: 24.0,
            age: 0.0,
        });
        winter.tick_snowmen(SNOWMAN_MELT_DELAY);
        let mut pixels = vec![0; 320 * 220];
        winter.draw(&mut Canvas {
            pixels: &mut pixels,
            stride: 320,
        });
        let full_size = pixels.iter().filter(|&&pixel| pixel == 0xffe3f1f7).count();

        winter.tick_snowmen(SNOWMAN_MELT_TIME / 2.0);
        let mut pixels = vec![0; 320 * 220];
        winter.draw(&mut Canvas {
            pixels: &mut pixels,
            stride: 320,
        });
        let melting = pixels.iter().filter(|&&pixel| pixel == 0xffe3f1f7).count();
        assert!(melting < full_size);
        assert_eq!(winter.snowmen.len(), 1);

        winter.tick_snowmen(SNOWMAN_MELT_TIME / 2.0 + 0.1);
        assert!(winter.snowmen.is_empty());
    }

    #[test]
    fn thrown_snowball_keeps_its_snow_until_splash_returns_it() {
        let mut winter = Winter::new(13);
        let mut field = Field::default();
        field.resize(800.0, 420.0);
        winter.snowballs.push(Snowball {
            id: 1,
            x: 400.0,
            y: 180.0,
            vx: 75.0,
            vy: -35.0,
            mass: 2.0,
            splash: 0.0,
            manual: false,
        });

        for _ in 0..12 {
            winter.tick(0.05, &mut field, input(30.0, false, false));
            assert_eq!(winter.snowballs.len(), 1);
            assert!((field.total() + winter.carried_snow() - 2.0).abs() < 0.02);
        }
        for _ in 0..100 {
            winter.tick(0.05, &mut field, input(30.0, false, false));
            assert!((field.total() + winter.carried_snow() - 2.0).abs() < 0.02);
        }
        assert!(winter.snowballs.is_empty());
        assert!((field.total() - 2.0).abs() < 0.02);
    }

    #[test]
    fn gathered_snow_is_conserved_through_snowballs_and_building() {
        let mut winter = Winter::new(17);
        let mut field = Field::default();
        field.resize(800.0, 420.0);
        field.deposit(400.0, 42.0);
        let initial = field.total();
        let mut saw_throw = false;
        let mut saw_roll = false;
        let mut saw_build = false;
        for _ in 0..1_200 {
            if let Some(request) = winter.tick(0.05, &mut field, input(400.0, true, true)) {
                saw_throw |= request.action == PetAction::Throw;
                saw_roll |= request.action == PetAction::Roll;
                saw_build |= request.action == PetAction::Build;
            }
            let total = field.total() + winter.carried_snow();
            assert!(
                (total - initial).abs() < 0.08,
                "snow mass drifted: {initial} -> {total}"
            );
        }
        assert!(saw_throw);
        assert!(saw_roll);
        assert!(saw_build);
        assert!(!winter.snowmen.is_empty());
    }

    #[test]
    fn cleaner_sweeps_snow_and_built_objects_after_about_three_minutes() {
        let mut winter = Winter::new(23);
        let mut field = Field::default();
        field.resize(800.0, 420.0);
        field.deposit(380.0, 20.0);
        winter.snowmen.push(Snowman {
            id: 1,
            x: 380.0,
            y: 420.0,
            mass: 24.0,
            age: 0.0,
        });
        winter.boulders.push(Boulder {
            id: 2,
            x: 380.0,
            target_x: 380.0,
            mass: 8.0,
        });
        for _ in 0..4_000 {
            winter.tick(0.05, &mut field, input(20.0, false, false));
        }
        assert!(winter.cleaner.passes > 0);
        assert_eq!(field.total(), 0.0);
        assert!(winter.snowmen.is_empty());
        assert!(winter.boulders.is_empty());
    }

    #[test]
    fn gift_rewards_are_one_of_four_kinds_and_bounded() {
        let mut winter = Winter::new(31);
        for i in 0..20 {
            winter.open_gift(i as f32 * 7.0, 400.0);
            assert!(winter.reward_count() <= MAX_REWARDS);
            assert_eq!(
                winter.reward_counts().iter().sum::<u32>() as usize,
                winter.reward_count()
            );
        }
        assert_eq!(winter.reward_count(), MAX_REWARDS);
        winter.restore_rewards([1, 1, 1, 1]);
        let mut field = Field::default();
        let mut dimensions = input(30.0, false, false);
        dimensions.pet = None;
        winter.tick(0.05, &mut field, dimensions);
        assert!(winter.toys.first().unwrap().x > 100.0);
        assert!(winter.toys.last().unwrap().x < 700.0);

        winter.restore_rewards([20, 20, 20, 20]);
        assert_eq!(winter.reward_count(), MAX_REWARDS);
        assert_eq!(winter.reward_counts(), [12, 0, 0, 0]);
        winter.clear_rewards();
        assert_eq!(winter.reward_count(), 0);
        assert_eq!(winter.reward_counts(), [0; 4]);
    }
}

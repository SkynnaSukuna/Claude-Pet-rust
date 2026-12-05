//! A compact summer playground. Toys invite the real pet; no pet is drawn here.
//!
//! All effects and gathered piles use fixed storage. Gathering is deliberately
//! separate from toy animation: only a present, available pet on the actual
//! floor may transfer material out of the shared Field.

use super::{Canvas, Cleaner, Field, Input, Pet, PetAction, PetRequest};
use std::f32::consts::{PI, TAU};

const MAX_PILES: usize = 8;
const MAX_EFFECTS: usize = 144;
const PILE_CAPACITY: f32 = 96.0;
const LEAF_COLORS: [u32; 5] = [0xff2b9850, 0xff43bf55, 0xff70de55, 0xffb1ef70, 0xff37ab79];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Toy {
    Gather,
    Slide,
    Swing,
    Splash,
    Ball,
    Bubbles,
    Picnic,
    Flowers,
}

impl Toy {
    fn action(self) -> PetAction {
        match self {
            Self::Gather => PetAction::Gather,
            Self::Slide => PetAction::Slide,
            Self::Swing => PetAction::Swing,
            Self::Splash => PetAction::Splash,
            Self::Ball => PetAction::Roll,
            Self::Bubbles => PetAction::Bubbles,
            Self::Picnic => PetAction::Relax,
            Self::Flowers => PetAction::Cheer,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Pile {
    x: f32,
    material: f32,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum EffectKind {
    #[default]
    Water,
    Bubble,
    Leaf,
    Spark,
}

#[derive(Clone, Copy, Default)]
struct Effect {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    life: f32,
    initial_life: f32,
    size: f32,
    color: u32,
    kind: EffectKind,
}

#[derive(Clone, Copy)]
struct Ride {
    toy: Toy,
    elapsed: f32,
}

#[derive(Clone, Copy, Default)]
struct Butterfly {
    x: f32,
    y: f32,
    phase: f32,
}

#[derive(Clone, Copy)]
struct Layout {
    width: f32,
    floor: f32,
    scale: f32,
}

impl Layout {
    fn x(self, toy: Toy) -> f32 {
        let fraction = match toy {
            Toy::Gather => 0.5,
            Toy::Slide => 0.115,
            Toy::Swing => 0.285,
            Toy::Splash => 0.465,
            Toy::Ball => 0.625,
            Toy::Bubbles => 0.735,
            Toy::Picnic => 0.835,
            Toy::Flowers => 0.935,
        };
        self.width * fraction
    }

    fn boarding_x(self, toy: Toy) -> f32 {
        self.x(toy)
            - if toy == Toy::Slide {
                32.0 * self.scale
            } else {
                0.0
            }
    }
}

/// Summer's self-contained state. No heap allocations are made by tick/draw.
/// Leaves are supplied by Scene::deposit, rather than fabricated by the toys.
pub struct Summer {
    rng: u64,
    time: f32,
    layout: Layout,
    pet_margin: f32,
    piles: [Pile; MAX_PILES],
    effects: [Effect; MAX_EFFECTS],
    effect_cursor: usize,
    butterflies: [Butterfly; 5],
    pub(super) cleaner: Cleaner,
    cleaner_interval: f32,
    goal: Toy,
    goal_time: f32,
    next_toy: usize,
    ride: Option<Ride>,
    emission_time: f32,
    reaction_time: f32,
    interaction_cooldown: f32,
    ball_x: f32,
    ball_y: f32,
    ball_vx: f32,
    ball_vy: f32,
    ball_spin: f32,
    flower_lean: f32,
    picnic_bites: u8,
    picnic_reset: f32,
    splash_energy: f32,
    initialized: bool,
}

impl Summer {
    pub fn new(seed: u64) -> Self {
        let mut scene = Self {
            rng: seed ^ 0x98e4_731b_a60d_25cf,
            time: 0.0,
            layout: Layout {
                width: 1.0,
                floor: 1.0,
                scale: 0.45,
            },
            pet_margin: 0.0,
            piles: [Pile::default(); MAX_PILES],
            effects: [Effect::default(); MAX_EFFECTS],
            effect_cursor: 0,
            butterflies: [Butterfly::default(); 5],
            cleaner: Cleaner::new(210.0),
            cleaner_interval: 210.0,
            goal: Toy::Gather,
            goal_time: 8.0,
            next_toy: 0,
            ride: None,
            emission_time: 0.0,
            reaction_time: 0.0,
            interaction_cooldown: 0.0,
            ball_x: 0.0,
            ball_y: 0.0,
            ball_vx: 0.0,
            ball_vy: 0.0,
            ball_spin: 0.0,
            flower_lean: 0.0,
            picnic_bites: 0,
            picnic_reset: 0.0,
            splash_energy: 0.0,
            initialized: false,
        };
        scene.cleaner_interval = 180.0 + scene.random() * 60.0;
        scene.cleaner.wait = scene.cleaner_interval;
        for i in 0..scene.butterflies.len() {
            scene.butterflies[i].phase = scene.random() * TAU;
        }
        scene
    }

    fn random(&mut self) -> f32 {
        // SplitMix64 also handles seed zero without a stuck state.
        self.rng = self.rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / 16_777_216.0
    }

    fn usable_pet(input: Input) -> Option<Pet> {
        input.pet.filter(|pet| {
            pet.available
                && pet.x.is_finite()
                && pet.y.is_finite()
                && pet.width.is_finite()
                && pet.height.is_finite()
        })
    }

    fn reachable_x(&self, x: f32) -> f32 {
        x.clamp(self.pet_margin, self.layout.width - self.pet_margin)
    }

    fn on_floor(&self, pet: Pet) -> bool {
        pet.grounded && (pet.y - self.layout.floor).abs() <= 18.0
    }

    fn near(&self, pet: Pet, x: f32, radius: f32) -> bool {
        self.on_floor(pet) && (pet.x - x).abs() <= radius
    }

    fn next_goal(&mut self, field: &Field) {
        const TOYS: [Toy; 7] = [
            Toy::Slide,
            Toy::Swing,
            Toy::Splash,
            Toy::Ball,
            Toy::Bubbles,
            Toy::Picnic,
            Toy::Flowers,
        ];
        // Visit every toy in order, with a leaf-gathering visit between pairs.
        if self.next_toy % 3 == 2 && field.richest().is_some() {
            self.goal = Toy::Gather;
        } else {
            let index = self.next_toy - self.next_toy / 3;
            self.goal = TOYS[index % TOYS.len()];
        }
        self.next_toy = (self.next_toy + 1) % 42;
        self.goal_time = 12.0 + self.random() * 8.0;
        self.emission_time = 0.0;
        self.reaction_time = 0.0;
    }

    fn push_effect(&mut self, effect: Effect) {
        // Prefer an expired slot; overwrite only one old effect at saturation.
        for offset in 0..MAX_EFFECTS {
            let index = (self.effect_cursor + offset) % MAX_EFFECTS;
            if self.effects[index].life <= 0.0 {
                self.effects[index] = effect;
                self.effect_cursor = (index + 1) % MAX_EFFECTS;
                return;
            }
        }
        self.effects[self.effect_cursor] = effect;
        self.effect_cursor = (self.effect_cursor + 1) % MAX_EFFECTS;
    }

    fn burst(&mut self, kind: EffectKind, x: f32, y: f32, count: usize) {
        for _ in 0..count.min(12) {
            let angle = self.random() * TAU;
            let speed = 15.0 + self.random() * 55.0;
            let life = match kind {
                EffectKind::Bubble => 2.3 + self.random() * 2.0,
                EffectKind::Leaf => 0.45 + self.random() * 0.35,
                _ => 0.35 + self.random() * 0.55,
            };
            let color = match kind {
                EffectKind::Water => {
                    [0xff58d6f5, 0xffb6f7ff, 0xff69b8f5][(self.random() * 3.0) as usize]
                }
                EffectKind::Leaf => {
                    LEAF_COLORS[(self.random() * LEAF_COLORS.len() as f32) as usize]
                }
                EffectKind::Bubble => {
                    [0xffc0f5ff, 0xffffc8eb, 0xffd4cbff][(self.random() * 3.0) as usize]
                }
                EffectKind::Spark => 0xffffeb94,
            };
            let size = if kind == EffectKind::Bubble {
                3.0 + self.random() * 4.0
            } else {
                1.0 + self.random() * 2.0
            };
            let vy = if kind == EffectKind::Bubble {
                -18.0 - self.random() * 20.0
            } else {
                -25.0 - angle.sin().abs() * speed
            };
            self.push_effect(Effect {
                x,
                y,
                vx: angle.cos() * speed,
                vy,
                life,
                initial_life: life,
                size,
                color,
                kind,
            });
        }
    }

    fn spray_water(&mut self) {
        let s = self.layout.scale;
        let x = self.layout.x(Toy::Splash) - 53.0 * s;
        let y = self.layout.floor - 18.0 * s;
        // A coherent moving arc lands in the paddling pool, with three streams.
        for stream in 0..3 {
            let wobble = (self.time * 2.5 + stream as f32 * 0.18).sin();
            let vx = (69.0 + wobble * 19.0 + stream as f32 * 9.0) * s;
            let vy = (-102.0 - wobble * 17.0 - stream as f32 * 8.0) * s;
            self.push_effect(Effect {
                x,
                y,
                vx,
                vy,
                life: 1.4,
                initial_life: 1.4,
                size: (2.0 * s).max(1.0),
                color: 0xff9aefff,
                kind: EffectKind::Water,
            });
        }
    }

    fn pile_slot(&self, x: f32) -> Option<usize> {
        self.piles
            .iter()
            .enumerate()
            .filter(|(_, pile)| {
                pile.material > 0.0 && pile.material < PILE_CAPACITY && (pile.x - x).abs() < 42.0
            })
            .min_by(|(_, a), (_, b)| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
            .map(|(index, _)| index)
            .or_else(|| self.piles.iter().position(|pile| pile.material <= 0.0))
    }

    fn gather(&mut self, dt: f32, field: &mut Field, pet: Pet) {
        if !self.on_floor(pet) {
            return;
        }
        let Some(slot) = self.pile_slot(pet.x) else {
            return;
        };
        let room = PILE_CAPACITY - self.piles[slot].material;
        // The pet's centre cannot reach an edge, but its real body can. Include
        // that footprint plus a short rake reach without gathering remotely.
        let radius = (pet.width.abs() * 0.5 + 12.0)
            .max(18.0)
            .min(self.layout.width + 12.0);
        let used = field.gather(pet.x, radius, (dt * 13.0).min(room));
        if used <= 0.0 {
            return;
        }
        if self.piles[slot].material <= 0.0 {
            self.piles[slot].x =
                (pet.x + 13.0 * pet.facing.signum() as f32).clamp(0.0, self.layout.width);
        }
        self.piles[slot].material += used;
        if self.emission_time <= 0.0 {
            self.burst(EffectKind::Leaf, pet.x, self.layout.floor - 8.0, 2);
            self.emission_time = 0.2;
        }
    }

    fn ride_position(&self, ride: Ride) -> (f32, f32) {
        let s = self.layout.scale;
        let x = self.layout.x(ride.toy);
        let floor = self.layout.floor;
        let (seat_x, seat_y) = if ride.toy == Toy::Swing {
            let envelope =
                (ride.elapsed / 0.8).min(1.0) * ((6.8 - ride.elapsed) / 1.0).clamp(0.0, 1.0);
            let angle = (ride.elapsed * 2.8).sin() * 0.58 * envelope;
            (
                x + angle.sin() * 85.0 * s,
                floor - (126.0 - angle.cos() * 85.0) * s,
            )
        } else if ride.elapsed < 1.9 {
            (x - 32.0 * s, floor - ride.elapsed / 1.9 * 92.0 * s)
        } else if ride.elapsed < 2.4 {
            (
                x + (-32.0 + (ride.elapsed - 1.9) / 0.5 * 16.0) * s,
                floor - 92.0 * s,
            )
        } else {
            let t = ((ride.elapsed - 2.4) / 1.8).clamp(0.0, 1.0);
            let t = t * t * (3.0 - 2.0 * t);
            (x + (-16.0 + t * 65.0) * s, floor - (92.0 - t * 84.0) * s)
        };
        (self.reachable_x(seat_x), seat_y)
    }

    fn update_effects(&mut self, dt: f32, pet: Option<Pet>) {
        for effect in &mut self.effects {
            if effect.life <= 0.0 {
                continue;
            }
            effect.life -= dt;
            effect.x += effect.vx * dt;
            effect.y += effect.vy * dt;
            match effect.kind {
                EffectKind::Water => effect.vy += 190.0 * dt,
                EffectKind::Leaf => {
                    effect.vy += 65.0 * dt;
                    effect.vx *= 1.0 - dt * 1.2;
                }
                EffectKind::Spark => {
                    effect.vx *= 1.0 - dt * 3.0;
                    effect.vy += 35.0 * dt;
                }
                EffectKind::Bubble => {
                    effect.vx += (self.time * 2.0 + effect.y * 0.02).sin() * dt * 7.0;
                    if let Some(pet) = pet {
                        let age = effect.initial_life - effect.life;
                        let body_y = pet.y - pet.height.abs() * 0.5;
                        if age > 0.55
                            && (effect.x - pet.x).abs() < pet.width.abs() * 0.4 + effect.size
                            && (effect.y - body_y).abs() < pet.height.abs() * 0.5 + effect.size
                        {
                            effect.kind = EffectKind::Spark;
                            effect.life = 0.23;
                            effect.initial_life = 0.23;
                            effect.color = 0xffffeaaa;
                        }
                    }
                }
            }
            if effect.y > self.layout.floor + 2.0
                || effect.x < -30.0
                || effect.x > self.layout.width + 30.0
                || effect.y < -20.0
            {
                effect.life = 0.0;
            }
        }
    }

    fn update_ball(&mut self, dt: f32, pet: Option<Pet>) {
        let r = 12.0 * self.layout.scale;
        self.ball_vy += 220.0 * dt;
        self.ball_x += self.ball_vx * dt;
        self.ball_y += self.ball_vy * dt;
        self.ball_spin += self.ball_vx * dt / r.max(1.0);
        self.ball_vx *= (1.0 - dt * 0.4).max(0.0);
        if self.ball_y > self.layout.floor - r {
            self.ball_y = self.layout.floor - r;
            self.ball_vy = if self.ball_vy.abs() > 12.0 {
                -self.ball_vy * 0.62
            } else {
                0.0
            };
            self.ball_vx *= 0.96;
        }
        if self.ball_x < r || self.ball_x > self.layout.width - r {
            self.ball_x = self.ball_x.clamp(
                r.min(self.layout.width * 0.5),
                (self.layout.width - r).max(r.min(self.layout.width * 0.5)),
            );
            self.ball_vx = -self.ball_vx * 0.8;
        }
        if let Some(pet) = pet {
            if self.goal == Toy::Ball
                && self.near(pet, self.ball_x, 30.0)
                && self.ball_y + r >= pet.y - pet.height.abs()
                && self.ball_y - r <= pet.y
                && self.interaction_cooldown <= 0.0
            {
                let direction = if self.ball_x >= pet.x { 1.0 } else { -1.0 };
                self.ball_vx = direction * (65.0 + self.random() * 60.0);
                self.ball_vy = -95.0 - self.random() * 45.0;
                self.interaction_cooldown = 1.1;
                self.burst(EffectKind::Spark, self.ball_x, self.ball_y, 5);
            }
        }
    }

    pub fn tick(&mut self, dt: f32, field: &mut Field, input: Input) -> Option<PetRequest> {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.05)
        } else {
            0.0
        };
        let width = if input.width.is_finite() {
            input.width.clamp(1.0, 32768.0)
        } else {
            self.layout.width
        };
        let floor = if input.floor.is_finite() {
            input.floor.max(1.0)
        } else {
            self.layout.floor
        };
        let previous = self.layout;
        self.layout = Layout {
            width,
            floor,
            scale: (width / 1100.0).clamp(0.45, 1.0),
        };
        self.pet_margin = self.pet_margin.min(width * 0.5);
        if let Some(pet) = input
            .pet
            .filter(|pet| pet.width.is_finite() && pet.width > 0.0)
        {
            self.pet_margin = (pet.width * 0.5).min(width * 0.5);
        }
        if !self.initialized {
            self.ball_x = self.layout.x(Toy::Ball);
            self.ball_y = floor - 12.0 * self.layout.scale;
            for butterfly in &mut self.butterflies {
                butterfly.x = self.layout.x(Toy::Flowers);
                butterfly.y = floor - 65.0 * self.layout.scale;
            }
            self.initialized = true;
        } else if (previous.width - width).abs() > 0.5 || (previous.floor - floor).abs() > 0.5 {
            let ratio = width / previous.width.max(1.0);
            self.ball_x = (self.ball_x * ratio).clamp(0.0, width);
            self.ball_y += floor - previous.floor;
            for pile in &mut self.piles {
                pile.x = (pile.x * ratio).clamp(0.0, width);
            }
            for effect in &mut self.effects {
                effect.x *= ratio;
                effect.y += floor - previous.floor;
            }
            for butterfly in &mut self.butterflies {
                butterfly.x *= ratio;
                butterfly.y += floor - previous.floor;
            }
            self.ride = None;
        }
        self.time = (self.time + dt) % 3600.0;
        self.goal_time -= dt;
        self.emission_time -= dt;
        self.reaction_time -= dt;
        self.interaction_cooldown = (self.interaction_cooldown - dt).max(0.0);
        self.splash_energy = (self.splash_energy - dt * 0.8).max(0.0);
        self.picnic_reset -= dt;
        if self.picnic_reset <= 0.0 {
            self.picnic_bites = 0;
        }
        let pet = Self::usable_pet(input);
        self.update_effects(dt, pet);
        self.update_ball(dt, pet);

        // Butterflies orbit flowers until an actual pet comes to visit them.
        let flowers = self.layout.x(Toy::Flowers);
        let visitor = pet.filter(|pet| (pet.x - flowers).abs() < 110.0);
        let lean = visitor.map_or(0.0, |pet| ((pet.x - flowers) * 0.07).clamp(-5.0, 5.0));
        self.flower_lean += (lean - self.flower_lean) * (dt * 4.0).min(1.0);
        for (i, butterfly) in self.butterflies.iter_mut().enumerate() {
            let t = self.time * (0.8 + i as f32 * 0.08) + butterfly.phase;
            let (cx, cy) = visitor
                .map_or((flowers - 10.0, floor - 74.0 * self.layout.scale), |pet| {
                    (pet.x, pet.y - pet.height.abs() - 8.0)
                });
            let tx = cx + t.sin() * (20.0 + i as f32 * 5.0) * self.layout.scale;
            let ty = cy + (t * 1.7).cos() * 16.0 * self.layout.scale;
            butterfly.x += (tx - butterfly.x) * (dt * 2.0).min(1.0);
            butterfly.y += (ty - butterfly.y) * (dt * 2.0).min(1.0);
        }

        let previous_passes = self.cleaner.passes;
        if let Some((left, right)) = self.cleaner.tick(dt, field, self.cleaner_interval) {
            let material = self.sweep_objects(left, right);
            self.cleaner.collect(material);
        }
        if self.cleaner.passes != previous_passes {
            self.cleaner_interval = 180.0 + self.random() * 60.0;
            self.cleaner.wait = self.cleaner_interval;
        }

        let pressed = input.pointer.is_some_and(|pointer| pointer.left_pressed);
        if pressed && self.ride.is_none() {
            if let Some(pointer) = input.pointer {
                if pointer.x.is_finite()
                    && pointer.y >= floor - 145.0 * self.layout.scale
                    && pointer.y <= floor + 10.0
                {
                    let toys = [
                        Toy::Slide,
                        Toy::Swing,
                        Toy::Splash,
                        Toy::Ball,
                        Toy::Bubbles,
                        Toy::Picnic,
                        Toy::Flowers,
                    ];
                    if let Some(toy) = toys.into_iter().min_by(|a, b| {
                        (pointer.x - self.layout.x(*a))
                            .abs()
                            .total_cmp(&(pointer.x - self.layout.x(*b)).abs())
                    }) {
                        if (pointer.x - self.layout.x(toy)).abs() < 58.0 * self.layout.scale {
                            self.goal = toy;
                            self.goal_time = 22.0;
                            self.emission_time = 0.0;
                            self.reaction_time = 0.0;
                        }
                    }
                }
            }
        }
        if self.ride.is_none()
            && (self.goal_time <= 0.0 || self.goal == Toy::Gather && field.richest().is_none())
        {
            self.next_goal(field);
        }

        let Some(pet) = pet else {
            self.ride = None;
            return None;
        };
        if let Some(mut ride) = self.ride {
            // Only a still-available real pet can keep a supported ride alive.
            let (seat_x, seat_y) = self.ride_position(ride);
            if !pet.grounded || (pet.x - seat_x).abs() > 125.0 || (pet.y - seat_y).abs() > 150.0 {
                self.ride = None;
                self.goal_time = 0.0;
                return Some(PetRequest::at(
                    self.reachable_x(self.layout.boarding_x(ride.toy)),
                    floor,
                    ride.toy.action(),
                ));
            }
            ride.elapsed += dt;
            let duration = if ride.toy == Toy::Swing { 6.8 } else { 4.5 };
            if ride.elapsed < duration {
                self.ride = Some(ride);
                let (x, y) = self.ride_position(ride);
                return Some(PetRequest {
                    x,
                    y,
                    action: ride.toy.action(),
                });
            }
            self.ride = None;
            self.interaction_cooldown = 2.0;
            self.goal_time = 0.0;
            let exit = self.reachable_x(if ride.toy == Toy::Slide {
                self.layout.x(Toy::Slide) + 49.0 * self.layout.scale
            } else {
                self.layout.x(Toy::Swing)
            });
            self.burst(EffectKind::Spark, exit, floor - 15.0, 6);
            return Some(PetRequest::at(exit, floor, PetAction::Cheer));
        }

        if self.goal == Toy::Gather {
            if let Some(target) = field.richest() {
                let reach = (pet.width.abs() * 0.5 + 12.0)
                    .max(34.0)
                    .min(self.layout.width + 12.0);
                if self.near(pet, target, reach) {
                    self.gather(dt, field, pet);
                }
                return Some(PetRequest::at(
                    self.reachable_x(target),
                    floor,
                    PetAction::Gather,
                ));
            }
            return None;
        }
        let target = self.reachable_x(if self.goal == Toy::Ball {
            self.ball_x
        } else {
            self.layout.boarding_x(self.goal)
        });
        let arrived = self.near(
            pet,
            target,
            if self.goal == Toy::Splash { 36.0 } else { 23.0 },
        );
        if arrived && dt > 0.0 {
            match self.goal {
                Toy::Slide | Toy::Swing if self.interaction_cooldown <= 0.0 => {
                    let ride = Ride {
                        toy: self.goal,
                        elapsed: 0.0,
                    };
                    self.ride = Some(ride);
                    let (x, y) = self.ride_position(ride);
                    return Some(PetRequest {
                        x,
                        y,
                        action: self.goal.action(),
                    });
                }
                Toy::Splash => {
                    self.splash_energy = 1.0;
                    if self.emission_time <= 0.0 {
                        self.burst(EffectKind::Water, pet.x, floor - 5.0, 5);
                        self.spray_water();
                        self.emission_time = 0.13;
                    }
                }
                Toy::Bubbles if self.emission_time <= 0.0 => {
                    self.burst(
                        EffectKind::Bubble,
                        pet.x + 12.0 * pet.facing.signum() as f32,
                        pet.y - pet.height.abs() * 0.65,
                        3,
                    );
                    self.emission_time = 0.6;
                }
                Toy::Picnic if self.reaction_time <= 0.0 => {
                    self.picnic_bites = (self.picnic_bites + 1).min(3);
                    self.picnic_reset = 18.0;
                    self.burst(EffectKind::Spark, pet.x, pet.y - pet.height.abs(), 4);
                    self.reaction_time = 2.2;
                }
                Toy::Flowers if self.reaction_time <= 0.0 => {
                    self.burst(EffectKind::Spark, pet.x, pet.y - pet.height.abs() - 5.0, 4);
                    self.reaction_time = 1.3;
                }
                _ => {}
            }
        }
        Some(PetRequest::at(
            target.clamp(0.0, width),
            floor,
            self.goal.action(),
        ))
    }

    pub(super) fn sweep_objects(&mut self, left: f32, right: f32) -> f32 {
        let mut material = 0.0;
        for pile in &mut self.piles {
            if pile.x >= left && pile.x <= right {
                material += pile.material;
                pile.material = 0.0;
            }
        }
        for effect in &mut self.effects {
            if effect.kind == EffectKind::Leaf
                && effect.y >= self.layout.floor - 24.0
                && effect.x >= left
                && effect.x <= right
            {
                effect.life = 0.0;
            }
        }
        material
    }

    pub fn draw(&self, canvas: &mut Canvas<'_>) {
        if !self.initialized {
            return;
        }
        self.draw_piles(canvas);
        self.draw_slide(canvas);
        self.draw_swing(canvas);
        self.draw_pool(canvas);
        self.draw_bubbles_stand(canvas);
        self.draw_picnic(canvas);
        self.draw_flowers(canvas);
        self.draw_ball(canvas);
        self.draw_butterflies(canvas);
        for effect in &self.effects {
            if effect.life <= 0.0 {
                continue;
            }
            match effect.kind {
                EffectKind::Water => {
                    canvas.rect(
                        effect.x,
                        effect.y,
                        effect.size,
                        effect.size + 1.0,
                        effect.color,
                    );
                }
                EffectKind::Leaf => canvas.leaf(
                    effect.x,
                    effect.y,
                    effect.size + 1.0,
                    effect.life * 8.0,
                    effect.color,
                ),
                EffectKind::Spark => {
                    let r = effect.size * (effect.life / effect.initial_life).clamp(0.2, 1.0);
                    canvas.rect(effect.x - r, effect.y, r * 2.0 + 1.0, 1.0, effect.color);
                    canvas.rect(effect.x, effect.y - r, 1.0, r * 2.0 + 1.0, effect.color);
                }
                EffectKind::Bubble => {
                    // Sparse opaque outlines keep the desktop visible inside.
                    let r = effect.size;
                    for i in 0..12 {
                        let a = i as f32 * TAU / 12.0;
                        canvas.rect(
                            effect.x + a.cos() * r,
                            effect.y + a.sin() * r,
                            1.5,
                            1.5,
                            effect.color,
                        );
                    }
                    canvas.rect(
                        effect.x - r * 0.4,
                        effect.y - r * 0.65,
                        2.0,
                        1.0,
                        0xffffffff,
                    );
                }
            }
        }
        self.cleaner.draw(canvas, self.layout.floor, false);
    }

    fn art<'a, 'b>(&self, canvas: &'a mut Canvas<'b>, toy: Toy) -> Art<'a, 'b> {
        Art {
            canvas,
            x: self.layout.x(toy),
            y: self.layout.floor,
            s: self.layout.scale,
        }
    }

    fn draw_piles(&self, canvas: &mut Canvas<'_>) {
        for pile in &self.piles {
            if pile.material <= 0.0 {
                continue;
            }
            let h = pile.material.sqrt() * 2.1;
            let r = h + 4.0;
            canvas.rect(
                pile.x - r,
                self.layout.floor - 3.0,
                r * 2.0,
                3.0,
                0xff277d49,
            );
            let count = (pile.material * 0.4).ceil().clamp(1.0, 38.0) as usize;
            for i in 0..count {
                let t = i as f32 * 2.399_963;
                let spread = (i as f32 / count as f32).sqrt();
                let x = pile.x + t.cos() * r * spread;
                let y = self.layout.floor - 3.0 - (1.0 - spread * 0.65) * h + t.sin() * 3.0;
                canvas.leaf(
                    x,
                    y,
                    3.0 + (i % 3) as f32,
                    t + self.time.sin() * 0.04,
                    LEAF_COLORS[i % LEAF_COLORS.len()],
                );
            }
        }
    }

    fn draw_slide(&self, canvas: &mut Canvas<'_>) {
        let mut a = self.art(canvas, Toy::Slide);
        // Coral lookout, striped parasol, mint chute and a real climbable ladder.
        a.line(-35.0, -3.0, -35.0, -93.0, 5.0, 0xffaa6851);
        a.line(-15.0, -3.0, -15.0, -93.0, 5.0, 0xffaa6851);
        for i in 0..6 {
            a.rect(-35.0, -11.0 - i as f32 * 13.0, 24.0, 3.0, 0xffffd480);
        }
        a.rect(-42.0, -96.0, 36.0, 8.0, 0xffff9d62);
        a.rect(-43.0, -100.0, 37.0, 4.0, 0xffffd580);
        a.line(-16.0, -90.0, 49.0, -10.0, 11.0, 0xff189d98);
        a.line(-15.0, -94.0, 50.0, -14.0, 8.0, 0xff76f0d0);
        a.line(-12.0, -91.0, 52.0, -12.0, 3.0, 0xffc7fff0);
        a.rect(43.0, -10.0, 20.0, 6.0, 0xff35b9a0);
        a.rect(-38.0, -124.0, 3.0, 28.0, 0xffeeb86a);
        for i in 0..7 {
            let h = (4.0 - (i as f32 - 3.0).abs()).max(1.0) * 3.0;
            a.rect(
                -53.0 + i as f32 * 6.0,
                -127.0 - h,
                6.0,
                h + 3.0,
                if i % 2 == 0 { 0xffff6d78 } else { 0xffffe3a1 },
            );
        }
        a.line(-3.0, -98.0, -3.0, -111.0, 2.0, 0xff986340);
        a.rect(-1.0, -112.0, 13.0, 8.0, 0xffffe36f);
        a.rect(-1.0, -112.0, 4.0, 8.0, 0xffff8b66);
        a.rect(-44.0, -3.0, 12.0, 3.0, 0xff5aac62);
    }

    fn swing_seat(&self) -> (f32, f32) {
        if let Some(ride) = self.ride.filter(|ride| ride.toy == Toy::Swing) {
            return self.ride_position(ride);
        }
        let angle = (self.time * 1.4).sin() * 0.035;
        let s = self.layout.scale;
        (
            self.layout.x(Toy::Swing) + angle.sin() * 85.0 * s,
            self.layout.floor - (126.0 - angle.cos() * 85.0) * s,
        )
    }

    fn draw_swing(&self, canvas: &mut Canvas<'_>) {
        let (seat_x, seat_y) = self.swing_seat();
        let x = self.layout.x(Toy::Swing);
        let s = self.layout.scale;
        let local_x = (seat_x - x) / s;
        let local_y = (seat_y - self.layout.floor) / s;
        let mut a = self.art(canvas, Toy::Swing);
        a.line(-47.0, -2.0, -21.0, -129.0, 7.0, 0xff348d82);
        a.line(46.0, -2.0, 21.0, -129.0, 7.0, 0xff348d82);
        a.line(-43.0, -3.0, -18.0, -128.0, 2.0, 0xff86dbc4);
        a.rect(-31.0, -132.0, 67.0, 8.0, 0xffffb568);
        a.rect(-29.0, -133.0, 63.0, 3.0, 0xffffe4a2);
        a.line(
            -11.0,
            -125.0,
            local_x - 12.0,
            local_y - 3.0,
            2.0,
            0xffffe4a8,
        );
        a.line(14.0, -125.0, local_x + 12.0, local_y - 3.0, 2.0, 0xffdca966);
        a.rect(local_x - 17.0, local_y - 3.0, 36.0, 7.0, 0xffed6b80);
        a.rect(local_x - 15.0, local_y - 4.0, 32.0, 3.0, 0xffffa2a2);
        a.disc(-21.0, -127.0, 3.0, 0xfffff2c5);
        a.disc(24.0, -127.0, 3.0, 0xfffff2c5);
        for i in 0..6 {
            a.leaf(
                -27.0 + i as f32 * 12.0,
                -135.0 + (i as f32 * 1.3).sin() * 2.0,
                5.0,
                -0.3 + i as f32 * 0.3,
                0xff67bb67,
            );
        }
    }

    fn draw_pool(&self, canvas: &mut Canvas<'_>) {
        let wave = (self.time * 3.5).sin();
        let mut a = self.art(canvas, Toy::Splash);
        a.rect(-41.0, -18.0, 84.0, 17.0, 0xff588bd6);
        a.rect(-48.0, -15.0, 98.0, 10.0, 0xff588bd6);
        a.rect(-45.0, -20.0, 92.0, 11.0, 0xffffd987);
        a.rect(-49.0, -17.0, 100.0, 5.0, 0xffffe9aa);
        a.rect(-39.0, -21.0, 80.0, 10.0, 0xff49cfe7);
        a.rect(-31.0, -23.0, 64.0, 3.0, 0xff8cf4ee);
        a.rect(-43.0, -12.0, 88.0, 5.0, 0xff90abed);
        for i in 0..5 {
            let x = -30.0 + i as f32 * 14.0;
            a.rect(
                x + (wave + i as f32).sin() * 2.0,
                -17.0 + (i % 2) as f32 * 3.0,
                8.0,
                1.0,
                0xffc8ffff,
            );
        }
        for i in 0..6 {
            a.rect(-41.0 + i as f32 * 16.0, -8.0, 8.0, 4.0, 0xffbad3ff);
        }
        a.line(-52.0, -1.0, -52.0, -18.0, 4.0, 0xfff19d54);
        a.rect(-61.0, -4.0, 22.0, 4.0, 0xff48ae77);
        a.rect(-59.0, -21.0, 17.0, 5.0, 0xffffbd68);
        let angle = (self.time * 3.0).sin() * 0.8;
        a.line(
            -51.0,
            -20.0,
            -51.0 + angle.cos() * 12.0,
            -20.0 + angle.sin() * 8.0,
            3.0,
            0xffed794d,
        );
        if self.splash_energy > 0.1 {
            for i in 0..3 {
                let radius = ((self.time * 22.0 + i as f32 * 12.0) % 33.0) + 4.0;
                a.rect(-radius, -18.0, radius * 0.7, 1.0, 0xfff4ffff);
                a.rect(radius * 0.3, -16.0, radius * 0.7, 1.0, 0xfff4ffff);
            }
        }
        // A curled hose visually joins the sprinkler to the pool.
        a.line(-56.0, -1.0, -76.0, -1.0, 3.0, 0xff379c68);
        a.line(-77.0, -2.0, -77.0, -9.0, 3.0, 0xff379c68);
        a.line(-77.0, -10.0, -66.0, -10.0, 3.0, 0xff379c68);
    }

    fn draw_ball(&self, canvas: &mut Canvas<'_>) {
        let r = 12.0 * self.layout.scale;
        canvas.disc(self.ball_x, self.ball_y, r + 1.0, 0xfffff1c9);
        canvas.disc(self.ball_x, self.ball_y, r, 0xffffdd68);
        // Pixel wedges rotate with the ball rather than swapping whole sprites.
        for row in -10_i32..=10 {
            for col in -10_i32..=10 {
                if col * col + row * row > 100 {
                    continue;
                }
                let angle = (row as f32).atan2(col as f32) + self.ball_spin;
                let sector = ((angle + PI) * 3.0 / TAU).floor() as i32;
                let color = match sector.rem_euclid(3) {
                    0 => 0xffff7c88,
                    1 => 0xff7ce1ec,
                    _ => 0xffffe882,
                };
                canvas.rect(
                    self.ball_x + col as f32 * r / 11.0,
                    self.ball_y + row as f32 * r / 11.0,
                    (r / 10.0).max(1.0),
                    (r / 10.0).max(1.0),
                    color,
                );
            }
        }
        canvas.rect(
            self.ball_x - r * 0.4,
            self.ball_y - r * 0.6,
            3.0,
            2.0,
            0xfffff7dc,
        );
    }

    fn draw_bubbles_stand(&self, canvas: &mut Canvas<'_>) {
        let mut a = self.art(canvas, Toy::Bubbles);
        a.rect(-11.0, -4.0, 25.0, 4.0, 0xffc38460);
        a.rect(-3.0, -29.0, 8.0, 28.0, 0xffffb77e);
        a.rect(-13.0, -35.0, 28.0, 10.0, 0xffb68de6);
        a.rect(-9.0, -38.0, 20.0, 4.0, 0xffebd5ff);
        a.rect(-6.0, -34.0, 4.0, 6.0, 0xfff9f4cf);
        a.line(11.0, -35.0, 18.0, -54.0, 3.0, 0xffffc96b);
        a.disc(20.0, -59.0, 7.0, 0xffffc96b);
        a.disc(20.0, -59.0, 4.0, 0xffa5ddec);
        a.rect(17.0, -63.0, 3.0, 1.0, 0xfff3ffff);
        a.rect(-13.0, -22.0, 29.0, 4.0, 0xff8fbc91);
    }

    fn draw_picnic(&self, canvas: &mut Canvas<'_>) {
        let mut a = self.art(canvas, Toy::Picnic);
        a.rect(-38.0, -5.0, 78.0, 5.0, 0xffffc6b2);
        for row in 0..3 {
            for col in 0..10 {
                a.rect(
                    -38.0 + col as f32 * 8.0,
                    -9.0 + row as f32 * 3.0,
                    8.0,
                    3.0,
                    if (col + row) % 2 == 0 {
                        0xfffff0c6
                    } else {
                        0xfff47e80
                    },
                );
            }
        }
        a.rect(-33.0, -24.0, 21.0, 14.0, 0xffc08a54);
        a.rect(-35.0, -26.0, 25.0, 4.0, 0xffedb96e);
        a.line(-30.0, -25.0, -27.0, -34.0, 2.0, 0xffad794d);
        a.line(-27.0, -34.0, -18.0, -34.0, 2.0, 0xffad794d);
        a.line(-18.0, -34.0, -15.0, -25.0, 2.0, 0xffad794d);
        for i in 0..4 {
            a.rect(-32.0 + i as f32 * 5.0, -22.0, 2.0, 10.0, 0xffe4ad68);
        }
        a.rect(-4.0, -15.0, 34.0, 5.0, 0xff31966b);
        a.rect(-2.0, -18.0, 30.0, 4.0, 0xffb6e77e);
        // Discrete bites remove pieces of the watermelon rather than adding a pet.
        let cut = self.picnic_bites as f32 * 4.0;
        a.rect(0.0, -22.0, (26.0 - cut).max(8.0), 5.0, 0xffff6b7e);
        a.rect(4.0, -26.0, (18.0 - cut).max(4.0), 5.0, 0xffff8390);
        for (x, y) in [(6.0, -20.0), (15.0, -19.0), (11.0, -24.0)] {
            if x < 24.0 - cut {
                a.rect(x, y, 2.0, 2.0, 0xff644e59);
            }
        }
        a.rect(31.0, -27.0, 9.0, 17.0, 0xffffc45c);
        a.rect(32.0, -25.0, 7.0, 3.0, 0xffffe8ab);
        a.line(36.0, -26.0, 40.0, -36.0, 2.0, 0xffffa4c0);
    }

    fn draw_flowers(&self, canvas: &mut Canvas<'_>) {
        let mut a = self.art(canvas, Toy::Flowers);
        for i in 0..3 {
            let base = -19.0 + i as f32 * 18.0;
            let height = [53.0, 75.0, 60.0][i];
            let sway = (self.time * 1.7 + i as f32).sin() * 2.0 + self.flower_lean;
            let head = base + sway;
            a.line(base, -1.0, head, -height, 3.0, 0xff3f9e61);
            a.leaf(base - 6.0, -height * 0.45, 8.0, -0.45, 0xff68c56b);
            a.leaf(base + 7.0, -height * 0.65, 8.0, 0.4, 0xff8fda6d);
            for petal in 0..8 {
                let angle = petal as f32 * TAU / 8.0;
                a.disc(
                    head + angle.cos() * 9.0,
                    -height + angle.sin() * 9.0,
                    5.0,
                    if petal % 2 == 0 {
                        0xffffd857
                    } else {
                        0xffffb942
                    },
                );
            }
            a.disc(head, -height, 7.0, 0xff955733);
            a.disc(head, -height, 4.0, 0xffbd7843);
            a.rect(head - 2.0, -height - 2.0, 2.0, 2.0, 0xffffd47c);
            a.rect(head + 2.0, -height + 1.0, 2.0, 2.0, 0xff754932);
        }
        for i in 0..6 {
            a.leaf(
                -27.0 + i as f32 * 10.0,
                -3.0,
                5.0,
                -0.8 + i as f32 * 0.3,
                0xff72c56d,
            );
        }
    }

    fn draw_butterflies(&self, canvas: &mut Canvas<'_>) {
        let colors = [0xffffa4d7, 0xffaf9cf5, 0xffffc35d, 0xff86e0ef, 0xffff91a0];
        for (i, butterfly) in self.butterflies.iter().enumerate() {
            let flap = (self.time * 12.0 + butterfly.phase).sin().abs();
            let wing = 1.0 + flap * 4.0 * self.layout.scale;
            let x = butterfly.x;
            let y = butterfly.y;
            canvas.rect(x - wing - 1.0, y - 3.0, wing, 4.0, colors[i]);
            canvas.rect(x + 2.0, y - 3.0, wing, 4.0, colors[i]);
            canvas.rect(x - wing, y + 1.0, wing - 0.5, 2.0, 0xffffe1a4);
            canvas.rect(x + 2.0, y + 1.0, wing - 0.5, 2.0, 0xffffe1a4);
            canvas.rect(x, y - 2.0, 2.0, 6.0, 0xff66556b);
        }
    }
}

/// Local pixel coordinates keep all equipment consistently scaled on small desktops.
struct Art<'a, 'b> {
    canvas: &'a mut Canvas<'b>,
    x: f32,
    y: f32,
    s: f32,
}

impl Art<'_, '_> {
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        self.canvas.rect(
            self.x + x * self.s,
            self.y + y * self.s,
            w * self.s,
            h * self.s,
            color,
        );
    }
    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, thickness: f32, color: u32) {
        self.canvas.line(
            self.x + x1 * self.s,
            self.y + y1 * self.s,
            self.x + x2 * self.s,
            self.y + y2 * self.s,
            thickness * self.s,
            color,
        );
    }
    fn disc(&mut self, x: f32, y: f32, r: f32, color: u32) {
        self.canvas
            .disc(self.x + x * self.s, self.y + y * self.s, r * self.s, color);
    }
    fn leaf(&mut self, x: f32, y: f32, size: f32, angle: f32, color: u32) {
        self.canvas.leaf(
            self.x + x * self.s,
            self.y + y * self.s,
            size * self.s,
            angle,
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(pet: Option<Pet>) -> Input {
        Input {
            width: 1200.0,
            height: 800.0,
            floor: 720.0,
            pointer: None,
            pet,
        }
    }

    fn pet(x: f32) -> Pet {
        Pet {
            x,
            y: 720.0,
            width: 40.0,
            height: 38.0,
            facing: 1,
            available: true,
            grounded: true,
            on_ledge: false,
        }
    }

    fn field() -> Field {
        let mut field = Field::default();
        field.resize(1200.0, 720.0);
        field
    }

    fn pile_total(summer: &Summer) -> f32 {
        summer.piles.iter().map(|pile| pile.material).sum()
    }

    #[test]
    fn gathered_piles_conserve_actual_field_material() {
        let mut summer = Summer::new(7);
        let mut field = field();
        field.deposit(300.0, 36.0);
        let before = field.total();
        for _ in 0..90 {
            summer.tick(0.05, &mut field, input(Some(pet(300.0))));
        }
        assert!(pile_total(&summer) > 1.0);
        assert!((before - field.total() - pile_total(&summer)).abs() < 0.001);
        let stored = pile_total(&summer);
        field.clear();
        for _ in 0..20 {
            summer.tick(0.05, &mut field, input(Some(pet(300.0))));
        }
        assert_eq!(
            stored,
            pile_total(&summer),
            "empty ground cannot create leaves"
        );
    }

    #[test]
    fn actual_pet_footprint_reaches_leaves_at_both_screen_borders() {
        for (edge, centre) in [(0.0, 48.0), (1199.0, 1152.0)] {
            let mut summer = Summer::new(29);
            let mut field = field();
            field.deposit(edge, 30.0);
            let before = field.total();
            let mut visitor = pet(centre);
            visitor.width = 96.0;
            visitor.height = 60.0;
            for _ in 0..80 {
                summer.tick(0.05, &mut field, input(Some(visitor)));
            }
            assert!(
                field.total() < 0.26,
                "border leaves must be reachable at {edge}"
            );
            assert!(pile_total(&summer) > before * 0.95);
            assert!((before - field.total() - pile_total(&summer)).abs() < 0.001);
        }
    }

    #[test]
    fn gathering_requires_available_grounded_nearby_real_pet() {
        for kind in 0..6 {
            let mut summer = Summer::new(5);
            let mut field = field();
            field.deposit(300.0, 25.0);
            let before = field.total();
            let mut visitor = pet(300.0);
            match kind {
                1 => visitor.available = false,
                2 => visitor.grounded = false,
                3 => visitor.x = 900.0,
                4 => visitor.y = 650.0, // Supported swing is not the ground.
                5 => visitor.x = f32::NAN,
                _ => {}
            }
            let visitor = if kind == 0 { None } else { Some(visitor) };
            for _ in 0..40 {
                summer.tick(0.05, &mut field, input(visitor));
            }
            assert_eq!(field.total(), before, "invalid gather case {kind}");
            assert_eq!(pile_total(&summer), 0.0);
        }
    }

    #[test]
    fn remote_field_material_cannot_be_gathered_into_local_piles() {
        let mut summer = Summer::new(7);
        let mut field = field();
        field.deposit(300.0, 20.0);
        field.deposit(950.0, 50.0);
        let before = field.total();
        for _ in 0..20 {
            summer.tick(0.05, &mut field, input(Some(pet(950.0))));
        }
        assert!(field.height_at(300.0) > 0.0);
        assert!((before - field.total() - pile_total(&summer)).abs() < 0.001);
    }

    #[test]
    fn cleaner_removes_ground_and_piles_only_as_it_crosses() {
        let mut summer = Summer::new(91);
        let mut field = field();
        summer.tick(0.0, &mut field, input(None));
        field.deposit(300.0, 20.0);
        field.deposit(900.0, 20.0);
        summer.piles[0] = Pile {
            x: 300.0,
            material: 12.0,
        };
        summer.piles[1] = Pile {
            x: 900.0,
            material: 17.0,
        };
        summer.cleaner.active = true;
        summer.cleaner.x = 240.0;
        for _ in 0..4 {
            summer.tick(0.05, &mut field, input(None));
        }
        assert_eq!(summer.piles[0].material, 0.0);
        assert_eq!(field.height_at(300.0), 0.0);
        assert_eq!(summer.piles[1].material, 17.0);
        assert!(field.height_at(900.0) > 0.0);
        for _ in 0..180 {
            summer.tick(0.05, &mut field, input(None));
        }
        assert_eq!(field.total(), 0.0);
        assert_eq!(pile_total(&summer), 0.0);
        assert_eq!(summer.cleaner.passes, 1);
        assert!((180.0..=240.0).contains(&summer.cleaner_interval));
        assert!(summer.cleaner.wait > 175.0);
    }

    #[test]
    fn toys_wait_for_the_actual_pet_and_rides_request_the_seat() {
        let mut summer = Summer::new(5);
        let mut field = field();
        summer.tick(0.0, &mut field, input(None));
        summer.goal = Toy::Swing;
        summer.goal_time = 20.0;
        let boarding = summer.layout.boarding_x(Toy::Swing);
        let far = summer
            .tick(0.05, &mut field, input(Some(pet(1100.0))))
            .unwrap();
        assert_eq!(far.y, 720.0);
        assert!(summer.ride.is_none());
        let seat = summer
            .tick(0.05, &mut field, input(Some(pet(boarding))))
            .unwrap();
        assert_eq!(seat.action, PetAction::Swing);
        assert!(seat.y < 700.0);
        assert!(summer.ride.is_some());
        assert_eq!(summer.swing_seat(), (seat.x, seat.y));
        summer.tick(0.05, &mut field, input(None));
        assert!(summer.ride.is_none());
    }

    #[test]
    fn splash_bubbles_picnic_and_flowers_react_only_after_pet_arrival() {
        for toy in [Toy::Splash, Toy::Bubbles, Toy::Picnic, Toy::Flowers] {
            let mut summer = Summer::new(19);
            let mut field = field();
            summer.tick(0.0, &mut field, input(None));
            summer.goal = toy;
            summer.goal_time = 30.0;
            let target = summer.layout.boarding_x(toy);
            for _ in 0..20 {
                summer.tick(0.05, &mut field, input(Some(pet(20.0))));
            }
            assert!(summer.effects.iter().all(|effect| effect.life <= 0.0));
            assert_eq!(summer.picnic_bites, 0);
            let request = summer
                .tick(0.05, &mut field, input(Some(pet(target))))
                .unwrap();
            assert_eq!(request.action, toy.action());
            assert!(summer.effects.iter().any(|effect| effect.life > 0.0));
        }
    }

    #[test]
    fn slide_requests_climb_then_descend_and_release_the_real_pet() {
        let mut summer = Summer::new(17);
        let mut field = field();
        summer.tick(0.0, &mut field, input(None));
        summer.goal = Toy::Slide;
        summer.goal_time = 20.0;
        let mut visitor = pet(summer.layout.boarding_x(Toy::Slide));
        let mut highest_feet: f32 = visitor.y;
        let mut exited = false;
        for _ in 0..110 {
            let request = summer.tick(0.05, &mut field, input(Some(visitor))).unwrap();
            highest_feet = highest_feet.min(request.y);
            visitor.x = request.x;
            visitor.y = request.y;
            if request.action == PetAction::Cheer {
                assert_eq!(request.y, 720.0);
                assert!(request.x > summer.layout.x(Toy::Slide) + 40.0);
                exited = true;
                break;
            }
        }
        assert!(highest_feet < 635.0);
        assert!(exited);
        assert!(summer.ride.is_none());
    }

    #[test]
    fn effects_and_piles_are_bounded_and_expire() {
        let mut summer = Summer::new(77);
        let mut field = field();
        summer.tick(0.0, &mut field, input(None));
        for _ in 0..100 {
            summer.burst(EffectKind::Bubble, 600.0, 680.0, 12);
        }
        assert_eq!(summer.effects.len(), MAX_EFFECTS);
        assert_eq!(
            summer
                .effects
                .iter()
                .filter(|effect| effect.life > 0.0)
                .count(),
            MAX_EFFECTS
        );
        assert!(std::mem::size_of::<Summer>() < 12_000);
        for _ in 0..120 {
            summer.tick(0.05, &mut field, input(None));
        }
        assert!(summer.effects.iter().all(|effect| effect.life <= 0.0));
        summer.piles.fill(Pile {
            x: 100.0,
            material: PILE_CAPACITY,
        });
        field.deposit(600.0, 25.0);
        let before = field.total();
        summer.gather(0.05, &mut field, pet(600.0));
        assert_eq!(
            field.total(),
            before,
            "full fixed storage must not discard ground material"
        );
    }

    #[test]
    fn seeded_simulation_and_opaque_render_are_deterministic() {
        let mut a = Summer::new(0);
        let mut b = Summer::new(0);
        let mut fa = field();
        let mut fb = field();
        for _ in 0..80 {
            assert_eq!(
                a.tick(0.05, &mut fa, input(Some(pet(600.0)))),
                b.tick(0.05, &mut fb, input(Some(pet(600.0))))
            );
        }
        let mut pixels_a = vec![0; 1200 * 800];
        let mut pixels_b = pixels_a.clone();
        a.draw(&mut Canvas {
            pixels: &mut pixels_a,
            stride: 1200,
        });
        b.draw(&mut Canvas {
            pixels: &mut pixels_b,
            stride: 1200,
        });
        assert_eq!(pixels_a, pixels_b);
        assert!(pixels_a.iter().filter(|pixel| **pixel != 0).count() > 6_000);
        assert!(pixels_a
            .iter()
            .all(|pixel| *pixel == 0 || *pixel >> 24 == 0xff));
    }
}

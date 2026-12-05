//! Small spring play corner. Airborne petals/leaves belong to the overlay;
//! this scene only gathers material which has really reached the shared field.

use super::{Canvas, Cleaner, Field, Input, Pet, PetAction, PetRequest};

const MAX_PILES: usize = 5;
const PILE_CAPACITY: f32 = 48.0;
const MAX_BUBBLES: usize = 18;
const GATHER_RADIUS: f32 = 26.0;
const GATHER_RATE: f32 = 8.0;
const INK: u32 = 0xff345649;
const STEM: u32 = 0xff43864c;
const LEAF: u32 = 0xff7ed66d;
const PINK: u32 = 0xffff87b9;
const GOLD: u32 = 0xffffd568;
const SKY: u32 = 0xff82e1ed;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Activity {
    Gather,
    Swing,
    Slide,
    Bubbles,
}

#[derive(Clone, Copy, Debug)]
struct Task {
    activity: Activity,
    target: f32,
    elapsed: f32,
    started: bool,
    working: bool,
    bubble_clock: f32,
}

impl Task {
    fn new(activity: Activity, target: f32) -> Self {
        Self {
            activity,
            target,
            elapsed: 0.0,
            started: false,
            working: false,
            bubble_clock: 0.0,
        }
    }

    fn duration(self) -> f32 {
        match self.activity {
            Activity::Gather => 5.0,
            Activity::Swing => 7.0,
            Activity::Slide => 5.6,
            Activity::Bubbles => 5.0,
        }
    }

    fn action(self) -> PetAction {
        match self.activity {
            Activity::Gather => PetAction::Gather,
            Activity::Swing => PetAction::Swing,
            Activity::Slide => PetAction::Slide,
            Activity::Bubbles => PetAction::Bubbles,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Pile {
    x: f32,
    material: f32,
    pattern: u32,
}

#[derive(Clone, Copy, Debug)]
struct Flower {
    fraction: f32,
    height: f32,
    phase: f32,
    color: u32,
}

#[derive(Clone, Copy, Debug)]
struct Butterfly {
    flower: usize,
    phase: f32,
    speed: f32,
    color: u32,
}

#[derive(Clone, Copy, Debug)]
struct Bubble {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    age: f32,
    life: f32,
    radius: f32,
    color: u32,
}

#[derive(Clone, Copy, Debug)]
struct Completion {
    x: f32,
    y: f32,
    life: f32,
}

/// A bounded, deterministic spring scene which asks the host to move its real
/// pet. Swing/slide requests use the supported seat's feet position after the
/// pet reaches a floor-level boarding point. The host should report a pet on a
/// supported seat as grounded; a missing/busy/airborne pet never advances work.
pub struct Spring {
    rng: u64,
    time: f32,
    width: f32,
    floor: f32,
    pet_margin: f32,
    pub(super) cleaner: Cleaner,
    cleaner_interval: f32,
    piles: Vec<Pile>,
    flowers: [Flower; 8],
    butterflies: [Butterfly; 4],
    bubbles: Vec<Bubble>,
    task: Option<Task>,
    rest: f32,
    next_toy: u8,
    gather_next: bool,
    completion: Option<Completion>,
}

impl Spring {
    pub fn new(seed: u64) -> Self {
        let mut rng = seed ^ 0x7370_7269_6e67_2026;
        let cleaner_interval = 180.0 + random(&mut rng) * 45.0;
        let fractions = [0.075, 0.095, 0.12, 0.46, 0.485, 0.51, 0.9, 0.93];
        let flowers = std::array::from_fn(|index| Flower {
            fraction: fractions[index],
            height: 10.0 + random(&mut rng) * 9.0,
            phase: random(&mut rng) * std::f32::consts::TAU,
            color: [PINK, GOLD, 0xffc0a4ff, 0xffffa98b][index % 4],
        });
        let butterflies = std::array::from_fn(|index| Butterfly {
            flower: index * 2,
            phase: random(&mut rng) * std::f32::consts::TAU,
            speed: 0.6 + random(&mut rng) * 0.45,
            color: [PINK, GOLD, SKY, 0xffc3a0ff][index],
        });
        Self {
            rng,
            time: 0.0,
            width: 0.0,
            floor: 0.0,
            pet_margin: 0.0,
            cleaner: Cleaner::new(cleaner_interval),
            cleaner_interval,
            piles: Vec::with_capacity(MAX_PILES),
            flowers,
            butterflies,
            bubbles: Vec::with_capacity(MAX_BUBBLES),
            task: None,
            rest: 2.0,
            next_toy: 0,
            gather_next: true,
            completion: None,
        }
    }

    pub fn tick(&mut self, dt: f32, field: &mut Field, input: Input) -> Option<PetRequest> {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.05)
        } else {
            0.0
        };
        self.width = finite_dimension(input.width, self.width);
        self.floor = finite_dimension(input.floor, self.floor);
        if (field.width - self.width).abs() > 0.01 || (field.floor - self.floor).abs() > 0.01 {
            field.resize(self.width, self.floor);
        }
        if let Some(actual) = input
            .pet
            .filter(|pet| pet.width.is_finite() && pet.width > 0.0)
        {
            self.pet_margin = (actual.width * 0.5).min(self.width * 0.5);
        }
        let width = self.width;
        for pile in &mut self.piles {
            let margin = self.pet_margin.max(pile_half_width(pile.material));
            pile.x = bounded_x(pile.x, width, margin);
        }
        self.time = (self.time + dt) % 3600.0;
        self.rest = (self.rest - dt).max(0.0);
        if let Some(completion) = &mut self.completion {
            completion.life -= dt;
            if completion.life <= 0.0 {
                self.completion = None;
            }
        }
        self.tick_bubbles(dt);

        if let Some((left, right)) = self.cleaner.tick(dt, field, self.cleaner_interval) {
            let material = self.sweep_objects(left, right);
            self.cleaner.collect(material);
        }

        let pet = input.pet.filter(usable_pet);
        let pressed = input.pointer.is_some_and(|pointer| pointer.left_pressed);
        if pressed && pet.is_some() {
            if let Some(pointer) = input.pointer {
                if let Some(activity) = self.clicked_activity(pointer.x, pointer.y) {
                    self.task = Some(Task::new(activity, self.bubble_x()));
                    self.rest = 0.0;
                    self.gather_next = true;
                }
            }
        }

        if self.task.is_none() && self.rest <= 0.0 && pet.is_some() {
            self.plan(field);
        }
        let mut task = self.task.take()?;
        task.working = false;
        let Some(pet) = pet else {
            self.task = Some(task);
            return None;
        };
        task.target = bounded_x(task.target, self.width, self.pet_margin);
        let gather_radius = GATHER_RADIUS + pet.width * 0.5;

        if !task.started {
            let boarding = self.request(task);
            if !near(pet, boarding.x, boarding.y) {
                self.task = Some(task);
                return Some(boarding);
            }
            task.started = true;
        }

        let current = self.request(task);
        let mut finished = false;
        if near(pet, current.x, current.y) {
            match task.activity {
                Activity::Gather => {
                    if let Some((slot, x, capacity)) = self.pile_destination(task.target) {
                        let wanted = (GATHER_RATE * dt).min(capacity);
                        // The reach is centred on the actual pet, never on a
                        // distant request or an imaginary gathering actor.
                        let taken = field.gather(pet.x, gather_radius, wanted);
                        if taken > 0.0 {
                            if let Some(index) = slot {
                                self.piles[index].material += taken;
                            } else {
                                self.piles.push(Pile {
                                    x,
                                    material: taken,
                                    pattern: (random(&mut self.rng) * u32::MAX as f32) as u32,
                                });
                            }
                            task.elapsed += taken / GATHER_RATE;
                            task.working = true;
                        }
                        finished = capacity - taken <= 0.001
                            || material_near(field, pet.x, gather_radius) <= 0.01
                            || (wanted > 0.0 && taken + 0.001 < wanted);
                    } else {
                        finished = true;
                    }
                }
                Activity::Swing | Activity::Slide | Activity::Bubbles => {
                    task.working = true;
                    task.elapsed = (task.elapsed + dt).min(task.duration());
                    if task.activity == Activity::Bubbles {
                        task.bubble_clock += dt;
                        if task.bubble_clock >= 0.42 {
                            task.bubble_clock -= 0.42;
                            self.blow_bubble(pet);
                        }
                    }
                }
            }
        } else if task.activity == Activity::Gather
            && (material_near(field, task.target, gather_radius) <= 0.01
                || self.pile_destination(task.target).is_none())
        {
            finished = true;
        }

        if finished || task.elapsed >= task.duration() {
            if task.elapsed > 0.0 {
                let (x, y) = self.progress_position(task);
                self.completion = Some(Completion { x, y, life: 1.3 });
            }
            self.rest = 11.0 + random(&mut self.rng) * 9.0;
            return None;
        }
        let request = self.request(task);
        self.task = Some(task);
        Some(request)
    }

    pub(super) fn sweep_objects(&mut self, left: f32, right: f32) -> f32 {
        let mut material = 0.0;
        self.piles.retain(|pile| {
            let hit = pile.x >= left && pile.x <= right;
            if hit {
                material += pile.material;
            }
            !hit
        });
        if self.task.is_some_and(|task| {
            task.activity == Activity::Gather && task.target >= left && task.target <= right
        }) {
            self.task = None;
            self.rest = self.rest.max(3.0);
        }
        material
    }

    pub fn draw(&self, canvas: &mut Canvas<'_>) {
        if self.width <= 0.0 || self.floor <= 0.0 {
            return;
        }
        self.draw_flowers(canvas);
        self.draw_swing(canvas);
        self.draw_slide(canvas);
        for pile in &self.piles {
            self.draw_pile(canvas, *pile);
        }
        self.draw_butterflies(canvas);
        for bubble in &self.bubbles {
            draw_bubble(canvas, *bubble);
        }
        if let Some(task) = self.task {
            let (x, y) = self.progress_position(task);
            draw_progress(
                canvas,
                x,
                y,
                task.elapsed / task.duration(),
                if task.working { GOLD } else { LEAF },
            );
            if task.activity == Activity::Gather && task.working {
                let stroke = (task.elapsed * 10.0).sin() * 3.0;
                let x = task.target + 13.0;
                canvas.line(
                    x,
                    self.floor - 23.0,
                    x + 9.0 + stroke,
                    self.floor - 4.0,
                    2.0,
                    INK,
                );
                canvas.line(
                    x + 3.0 + stroke,
                    self.floor - 4.0,
                    x + 17.0 + stroke,
                    self.floor - 4.0,
                    2.0,
                    GOLD,
                );
                for tooth in 0..5 {
                    canvas.rect(
                        x + 3.0 + stroke + tooth as f32 * 3.0,
                        self.floor - 3.0,
                        1.0,
                        3.0,
                        GOLD,
                    );
                }
            }
        } else if let Some(completion) = self.completion {
            draw_progress(canvas, completion.x, completion.y, 1.0, GOLD);
        }
        self.cleaner.draw(canvas, self.floor, false);
    }

    fn scale(&self) -> f32 {
        (self.width / 600.0).min(self.floor / 140.0).clamp(0.2, 1.0)
    }

    fn reachable_x(&self, x: f32) -> f32 {
        bounded_x(x, self.width, self.pet_margin)
    }

    fn swing_x(&self) -> f32 {
        bounded_x(
            self.width * 0.29,
            self.width,
            (40.0 * self.scale()).max(self.pet_margin),
        )
    }

    fn slide_x(&self) -> f32 {
        bounded_x(
            self.width * 0.69,
            self.width,
            (60.0 * self.scale()).max(self.pet_margin),
        )
    }

    fn bubble_x(&self) -> f32 {
        self.reachable_x(self.width * 0.485)
    }

    fn plan(&mut self, field: &Field) {
        if self.gather_next {
            let target = field
                .cells()
                .iter()
                .enumerate()
                .filter(|(index, depth)| {
                    **depth > 0.25
                        && self
                            .pile_destination(self.reachable_x((*index as f32 + 0.5) * 6.0))
                            .is_some()
                })
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(index, _)| self.reachable_x((index as f32 + 0.5) * 6.0));
            if let Some(target) = target {
                self.task = Some(Task::new(Activity::Gather, target));
                self.gather_next = false;
                return;
            }
        }
        let activity = match self.next_toy {
            0 => Activity::Swing,
            1 => Activity::Slide,
            _ => Activity::Bubbles,
        };
        self.next_toy = (self.next_toy + 1) % 3;
        self.gather_next = true;
        self.task = Some(Task::new(activity, self.bubble_x()));
    }

    /// Choose storage before removing any field material. Full/bounded storage
    /// never causes material to be silently consumed.
    fn pile_destination(&self, target: f32) -> Option<(Option<usize>, f32, f32)> {
        if let Some((index, pile)) = self
            .piles
            .iter()
            .enumerate()
            .filter(|(_, pile)| {
                (pile.x - target).abs() <= 54.0 && pile.material < PILE_CAPACITY - 0.001
            })
            .min_by(|a, b| (a.1.x - target).abs().total_cmp(&(b.1.x - target).abs()))
        {
            return Some((Some(index), pile.x, PILE_CAPACITY - pile.material));
        }
        if self.piles.len() >= MAX_PILES {
            return None;
        }
        let offset = if target + 25.0 < self.width - 8.0 {
            22.0
        } else {
            -22.0
        };
        for offset in [offset, -offset, offset * 2.0] {
            let x = bounded_x(
                target + offset,
                self.width,
                self.pet_margin.max(pile_half_width(PILE_CAPACITY)),
            );
            if self.piles.iter().all(|pile| {
                (pile.x - x).abs()
                    > pile_half_width(pile.material) + pile_half_width(PILE_CAPACITY) + 4.0
            }) {
                return Some((None, x, PILE_CAPACITY));
            }
        }
        None
    }

    fn request(&self, task: Task) -> PetRequest {
        let (x, y) = match task.activity {
            Activity::Gather => (task.target, self.floor),
            Activity::Swing if task.started => self.swing_seat(task.elapsed),
            Activity::Swing => (self.swing_x(), self.floor),
            Activity::Slide if task.started => self.slide_seat(task.elapsed),
            Activity::Slide => (self.slide_x() - 35.0 * self.scale(), self.floor),
            Activity::Bubbles => (self.bubble_x(), self.floor),
        };
        PetRequest {
            x: self.reachable_x(x),
            y,
            action: task.action(),
        }
    }

    fn swing_seat(&self, elapsed: f32) -> (f32, f32) {
        let scale = self.scale();
        let envelope = (elapsed / 0.8).min(1.0) * ((7.0 - elapsed) / 0.8).clamp(0.0, 1.0);
        let angle = (elapsed * 2.7).sin() * 0.43 * envelope;
        (
            self.reachable_x(self.swing_x() + angle.sin() * 48.0 * scale),
            self.floor - 82.0 * scale + angle.cos() * 48.0 * scale,
        )
    }

    fn slide_seat(&self, elapsed: f32) -> (f32, f32) {
        let scale = self.scale();
        let x = self.slide_x();
        let (seat_x, seat_y) = if elapsed < 2.0 {
            let t = elapsed / 2.0;
            (
                x + (-35.0 + 19.0 * t) * scale,
                self.floor - 58.0 * scale * t,
            )
        } else if elapsed < 2.5 {
            (x - 16.0 * scale, self.floor - 58.0 * scale)
        } else if elapsed < 4.3 {
            let t = ((elapsed - 2.5) / 1.8).clamp(0.0, 1.0);
            let t = t * t * (3.0 - 2.0 * t);
            (
                x + (-16.0 + 60.0 * t) * scale,
                self.floor - (58.0 - 52.0 * t) * scale,
            )
        } else {
            let t = ((elapsed - 4.3) / 1.3).clamp(0.0, 1.0);
            (
                x + (44.0 + 10.0 * t) * scale,
                self.floor - 6.0 * scale * (1.0 - t),
            )
        };
        (self.reachable_x(seat_x), seat_y)
    }

    fn clicked_activity(&self, x: f32, y: f32) -> Option<Activity> {
        if !x.is_finite() || !y.is_finite() || y > self.floor + 4.0 {
            return None;
        }
        let scale = self.scale();
        if (x - self.swing_x()).abs() < 38.0 * scale && y > self.floor - 94.0 * scale {
            Some(Activity::Swing)
        } else if (x - self.slide_x()).abs() < 60.0 * scale && y > self.floor - 73.0 * scale {
            Some(Activity::Slide)
        } else if (x - self.bubble_x()).abs() < 30.0 * scale && y > self.floor - 35.0 * scale {
            Some(Activity::Bubbles)
        } else {
            None
        }
    }

    fn progress_position(&self, task: Task) -> (f32, f32) {
        let scale = self.scale();
        match task.activity {
            Activity::Gather => (bounded_x(task.target, self.width, 15.0), self.floor - 35.0),
            Activity::Swing => (self.swing_x(), self.floor - 98.0 * scale),
            Activity::Slide => (self.slide_x(), self.floor - 78.0 * scale),
            Activity::Bubbles => (self.bubble_x(), self.floor - 47.0 * scale),
        }
    }

    fn blow_bubble(&mut self, pet: Pet) {
        if self.bubbles.len() >= MAX_BUBBLES {
            return;
        }
        let direction = if pet.facing < 0 { -1.0 } else { 1.0 };
        self.bubbles.push(Bubble {
            x: pet.x + direction * pet.width.clamp(12.0, 100.0) * 0.25,
            y: pet.y - pet.height.clamp(12.0, 100.0) * 0.6,
            vx: direction * (7.0 + random(&mut self.rng) * 8.0),
            vy: -12.0 - random(&mut self.rng) * 8.0,
            age: 0.0,
            life: 2.8 + random(&mut self.rng) * 1.5,
            radius: 3.0 + random(&mut self.rng) * 2.0,
            color: [PINK, SKY, GOLD][(random(&mut self.rng) * 3.0) as usize % 3],
        });
    }

    fn tick_bubbles(&mut self, dt: f32) {
        for bubble in &mut self.bubbles {
            bubble.age += dt;
            bubble.x += (bubble.vx + (bubble.age * 3.0).sin() * 4.0) * dt;
            bubble.y += bubble.vy * dt;
        }
        self.bubbles.retain(|bubble| {
            bubble.age < bubble.life
                && bubble.x > -12.0
                && bubble.x < self.width + 12.0
                && bubble.y > -12.0
                && bubble.y < self.floor + 2.0
        });
    }

    fn draw_flowers(&self, canvas: &mut Canvas<'_>) {
        let scale = self.scale();
        for flower in &self.flowers {
            let root = flower.fraction * self.width;
            let sway = (self.time * 1.8 + flower.phase).sin() * 1.5 * scale;
            let x = root + sway;
            let y = self.floor - flower.height * scale;
            canvas.line(root, self.floor - 1.0, x, y, 1.0, STEM);
            canvas.leaf(
                root - 2.0 * scale,
                self.floor - 5.0 * scale,
                3.0 * scale,
                -0.55,
                LEAF,
            );
            canvas.leaf(
                root + 2.0 * scale,
                self.floor - 8.0 * scale,
                3.0 * scale,
                0.6,
                LEAF,
            );
            let petal = 2.0 * scale;
            for (dx, dy) in [(-2.0, 0.0), (2.0, 0.0), (0.0, -2.0), (0.0, 2.0)] {
                canvas.disc(x + dx * scale, y + dy * scale, petal, flower.color);
            }
            canvas.rect(x, y, 2.0 * scale, 2.0 * scale, GOLD);
        }
    }

    fn draw_swing(&self, canvas: &mut Canvas<'_>) {
        let scale = self.scale();
        let x = self.swing_x();
        let top = self.floor - 86.0 * scale;
        for side in [-1.0, 1.0] {
            canvas.line(
                x + side * 19.0 * scale,
                top,
                x + side * 34.0 * scale,
                self.floor - 1.0,
                4.0 * scale,
                INK,
            );
            canvas.line(
                x + side * 19.0 * scale,
                top,
                x + side * 34.0 * scale,
                self.floor - 1.0,
                2.0 * scale,
                0xff8fbe76,
            );
        }
        canvas.rect(
            x - 25.0 * scale,
            top - 2.0 * scale,
            50.0 * scale,
            5.0 * scale,
            INK,
        );
        canvas.rect(
            x - 24.0 * scale,
            top - 2.0 * scale,
            48.0 * scale,
            2.0 * scale,
            0xffd7b079,
        );
        let seat = if let Some(task) = self
            .task
            .filter(|task| task.activity == Activity::Swing && task.started)
        {
            self.swing_seat(task.elapsed)
        } else {
            let angle = (self.time * 1.7).sin() * 0.045;
            (
                x + angle.sin() * 48.0 * scale,
                self.floor - 82.0 * scale + angle.cos() * 48.0 * scale,
            )
        };
        for side in [-1.0, 1.0] {
            canvas.line(
                x + side * 10.0 * scale,
                top + 4.0 * scale,
                seat.0 + side * 12.0 * scale,
                seat.1,
                1.0,
                0xffc5b685,
            );
        }
        canvas.rect(
            seat.0 - 15.0 * scale,
            seat.1,
            30.0 * scale,
            5.0 * scale,
            INK,
        );
        canvas.rect(
            seat.0 - 14.0 * scale,
            seat.1,
            28.0 * scale,
            2.0 * scale,
            PINK,
        );
        // A single small climbing vine keeps the frame recognisably spring.
        canvas.leaf(
            x - 28.0 * scale,
            self.floor - 31.0 * scale,
            4.0 * scale,
            -0.6,
            LEAF,
        );
        canvas.disc(
            x - 27.0 * scale,
            self.floor - 38.0 * scale,
            2.0 * scale,
            GOLD,
        );
    }

    fn draw_slide(&self, canvas: &mut Canvas<'_>) {
        let scale = self.scale();
        let x = self.slide_x();
        let top = self.floor - 58.0 * scale;
        for side in [0.0, 16.0] {
            canvas.line(
                x + (-43.0 + side) * scale,
                self.floor,
                x + (-24.0 + side) * scale,
                top,
                3.0 * scale,
                INK,
            );
            canvas.line(
                x + (-43.0 + side) * scale,
                self.floor,
                x + (-24.0 + side) * scale,
                top,
                1.0,
                0xffe0be79,
            );
        }
        for rung in 1..6 {
            let t = rung as f32 / 6.0;
            canvas.line(
                x + (-43.0 + t * 19.0) * scale,
                self.floor - t * 58.0 * scale,
                x + (-27.0 + t * 19.0) * scale,
                self.floor - t * 58.0 * scale,
                2.0 * scale,
                GOLD,
            );
        }
        canvas.line(
            x - 16.0 * scale,
            top + 2.0 * scale,
            x + 44.0 * scale,
            self.floor - 4.0 * scale,
            8.0 * scale,
            INK,
        );
        canvas.line(
            x - 15.0 * scale,
            top + 2.0 * scale,
            x + 44.0 * scale,
            self.floor - 4.0 * scale,
            5.0 * scale,
            SKY,
        );
        canvas.line(
            x - 14.0 * scale,
            top + 2.0 * scale,
            x + 44.0 * scale,
            self.floor - 4.0 * scale,
            1.0,
            0xffd2fbff,
        );
        canvas.rect(x - 27.0 * scale, top - 1.0, 23.0 * scale, 4.0 * scale, PINK);
        canvas.line(
            x - 25.0 * scale,
            top - 14.0 * scale,
            x - 25.0 * scale,
            top,
            2.0 * scale,
            INK,
        );
        canvas.line(
            x - 6.0 * scale,
            top - 14.0 * scale,
            x - 6.0 * scale,
            top,
            2.0 * scale,
            INK,
        );
        canvas.line(
            x - 25.0 * scale,
            top - 14.0 * scale,
            x - 6.0 * scale,
            top - 14.0 * scale,
            2.0 * scale,
            PINK,
        );
        if let Some(task) = self
            .task
            .filter(|task| task.activity == Activity::Slide && task.started)
        {
            let (seat_x, seat_y) = self.slide_seat(task.elapsed);
            canvas.rect(
                seat_x - 10.0 * scale,
                seat_y,
                20.0 * scale,
                4.0 * scale,
                INK,
            );
            canvas.rect(
                seat_x - 9.0 * scale,
                seat_y,
                18.0 * scale,
                2.0 * scale,
                GOLD,
            );
        }
    }

    fn draw_pile(&self, canvas: &mut Canvas<'_>, pile: Pile) {
        if pile.material <= 0.0 {
            return;
        }
        let height = 2.0 + pile.material.sqrt() * 1.15;
        let half = pile_half_width(pile.material);
        for row in 0..height.ceil() as i32 {
            let fraction = row as f32 / height;
            let radius = half * (1.0 - fraction * fraction).max(0.0).sqrt();
            canvas.rect(
                pile.x - radius,
                self.floor - 1.0 - row as f32,
                radius * 2.0 + 1.0,
                1.0,
                if row % 3 == 0 { 0xff66ad61 } else { 0xff8dcd70 },
            );
        }
        let count = (pile.material * 0.35).ceil().clamp(1.0, 16.0) as u32;
        for index in 0..count {
            let hash = pile.pattern.wrapping_add(index.wrapping_mul(2_654_435_761));
            let fraction = ((hash >> 8) & 255) as f32 / 255.0;
            let elevation = ((hash >> 17) & 255) as f32 / 255.0;
            let x = pile.x + (fraction * 2.0 - 1.0) * half * (1.0 - elevation * 0.65);
            let y = self.floor - 2.0 - elevation * (height - 2.0);
            let color = [PINK, LEAF, GOLD, 0xffb8e597][index as usize % 4];
            canvas.leaf(x, y, 1.0 + (hash & 1) as f32, fraction * 3.0, color);
        }
    }

    fn draw_butterflies(&self, canvas: &mut Canvas<'_>) {
        let scale = self.scale();
        for butterfly in &self.butterflies {
            let flower = self.flowers[butterfly.flower];
            let phase = self.time * butterfly.speed + butterfly.phase;
            let x = bounded_x(
                flower.fraction * self.width + phase.sin() * 24.0 * scale,
                self.width,
                5.0,
            );
            let y = self.floor - (flower.height + 19.0 + (phase * 1.4).sin() * 10.0) * scale;
            let wing = (1.0 + (self.time * 13.0 + butterfly.phase).sin().abs() * 3.0) * scale;
            canvas.rect(
                x - wing - 1.0,
                y - 2.0 * scale,
                wing,
                4.0 * scale,
                butterfly.color,
            );
            canvas.rect(x + 1.0, y - 2.0 * scale, wing, 4.0 * scale, butterfly.color);
            canvas.rect(x - wing, y + 2.0 * scale, wing * 0.7, 2.0 * scale, GOLD);
            canvas.rect(x + 1.0, y + 2.0 * scale, wing * 0.7, 2.0 * scale, GOLD);
            canvas.rect(x, y - 2.0 * scale, 1.0, 5.0 * scale, INK);
            canvas.pixel(x as i32 - 1, (y - 3.0 * scale) as i32, INK);
            canvas.pixel(x as i32 + 1, (y - 3.0 * scale) as i32, INK);
        }
    }
}

fn finite_dimension(value: f32, previous: f32) -> f32 {
    if value.is_finite() {
        value.max(1.0)
    } else {
        previous.max(1.0)
    }
}

fn bounded_x(x: f32, width: f32, margin: f32) -> f32 {
    x.clamp(margin.min(width * 0.5), (width - margin).max(width * 0.5))
}

fn usable_pet(pet: &Pet) -> bool {
    pet.available
        && pet.grounded
        && pet.x.is_finite()
        && pet.y.is_finite()
        && pet.width.is_finite()
        && pet.height.is_finite()
        && pet.width > 0.0
        && pet.height > 0.0
}

fn near(pet: Pet, x: f32, y: f32) -> bool {
    (pet.x - x).abs() <= (pet.width * 0.22 + 7.0).clamp(12.0, 23.0)
        && (pet.y - y).abs() <= (pet.height * 0.1 + 4.0).clamp(8.0, 14.0)
}

fn material_near(field: &Field, x: f32, radius: f32) -> f32 {
    field
        .cells()
        .iter()
        .enumerate()
        .filter_map(|(index, depth)| {
            (((index as f32 + 0.5) * 6.0 - x).abs() <= radius).then_some(*depth)
        })
        .sum()
}

fn pile_half_width(material: f32) -> f32 {
    5.0 + material.max(0.0).sqrt() * 1.6
}

fn random(state: &mut u64) -> f32 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut value = *state;
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^= value >> 31;
    ((value >> 40) as u32) as f32 / 16_777_216.0
}

fn draw_progress(canvas: &mut Canvas<'_>, x: f32, y: f32, progress: f32, color: u32) {
    canvas.rect(x - 14.0, y, 28.0, 5.0, INK);
    canvas.rect(x - 13.0, y + 1.0, 26.0, 3.0, 0xffe3f0cc);
    let fill = (progress.clamp(0.0, 1.0) * 26.0).round();
    if fill > 0.0 {
        canvas.rect(x - 13.0, y + 1.0, fill, 3.0, color);
    }
}

fn draw_bubble(canvas: &mut Canvas<'_>, bubble: Bubble) {
    let radius = bubble.radius.round().max(2.0);
    // Outline only: an opaque interior would obscure the desktop behind it.
    canvas.rect(
        bubble.x - radius + 1.0,
        bubble.y - radius,
        radius * 2.0 - 1.0,
        1.0,
        bubble.color,
    );
    canvas.rect(
        bubble.x - radius + 1.0,
        bubble.y + radius,
        radius * 2.0 - 1.0,
        1.0,
        bubble.color,
    );
    canvas.rect(
        bubble.x - radius,
        bubble.y - radius + 1.0,
        1.0,
        radius * 2.0 - 1.0,
        bubble.color,
    );
    canvas.rect(
        bubble.x + radius,
        bubble.y - radius + 1.0,
        1.0,
        radius * 2.0 - 1.0,
        bubble.color,
    );
    canvas.rect(
        bubble.x - radius + 2.0,
        bubble.y - radius + 2.0,
        2.0,
        1.0,
        0xfff5ffff,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(pet: Option<Pet>) -> Input {
        Input {
            width: 900.0,
            height: 300.0,
            floor: 260.0,
            pointer: None,
            pet,
        }
    }

    fn pet(x: f32) -> Pet {
        Pet {
            x,
            y: 260.0,
            width: 60.0,
            height: 56.0,
            facing: 1,
            available: true,
            grounded: true,
            on_ledge: false,
        }
    }

    fn field() -> Field {
        let mut field = Field::default();
        field.resize(900.0, 260.0);
        field
    }

    fn gathering(x: f32) -> Spring {
        let mut spring = Spring::new(41);
        spring.task = Some(Task::new(Activity::Gather, x));
        spring.rest = 1000.0;
        spring
    }

    fn pile_material(spring: &Spring) -> f32 {
        spring.piles.iter().map(|pile| pile.material).sum()
    }

    #[test]
    fn gathering_transfers_only_actual_settled_material() {
        let mut spring = gathering(300.0);
        let mut field = field();
        field.deposit(300.0, 12.0);
        let before = field.total();
        let request = spring
            .tick(0.05, &mut field, input(Some(pet(300.0))))
            .unwrap();
        let consumed = before - field.total();
        assert_eq!(request.action, PetAction::Gather);
        assert!(consumed > 0.0);
        assert!((consumed - pile_material(&spring)).abs() < 0.0001);
        assert_eq!(spring.piles.len(), 1);
        for _ in 0..80 {
            spring.tick(0.05, &mut field, input(Some(pet(300.0))));
        }
        assert!((before - field.total() - pile_material(&spring)).abs() < 0.0002);
        assert!(pile_material(&spring) <= before + 0.0001);
    }

    #[test]
    fn missing_busy_airborne_distant_or_wrong_height_pets_do_no_work() {
        let normal = pet(300.0);
        let cases = [
            None,
            Some(Pet {
                available: false,
                ..normal
            }),
            Some(Pet {
                grounded: false,
                ..normal
            }),
            Some(pet(550.0)),
            Some(Pet { y: 210.0, ..normal }),
        ];
        for actual in cases {
            let mut spring = gathering(300.0);
            let mut field = field();
            field.deposit(300.0, 12.0);
            let before = field.total();
            for _ in 0..20 {
                spring.tick(0.05, &mut field, input(actual));
            }
            assert_eq!(field.total(), before);
            assert!(spring.piles.is_empty());
            assert_eq!(spring.task.unwrap().elapsed, 0.0);
        }
    }

    #[test]
    fn gathering_reach_is_centred_on_real_pet_instead_of_request() {
        let mut spring = gathering(300.0);
        let mut field = field();
        field.deposit(246.0, 12.0);
        let before = field.total();
        // The request is close enough to start, but its remaining material is
        // behind the pet and outside the actual body-and-rake gathering radius.
        spring.tick(0.05, &mut field, input(Some(pet(320.0))));
        assert_eq!(field.total(), before);
        assert!(spring.piles.is_empty());
    }

    #[test]
    fn scale_six_pet_gathers_border_material_from_reachable_centre() {
        for (material_x, centre) in [(3.0, 48.0), (897.0, 852.0)] {
            let mut spring = Spring::new(53);
            spring.rest = 0.0;
            let mut field = field();
            field.deposit(material_x, 12.0);
            let before = field.total();
            let actual = Pet {
                x: centre,
                width: 96.0,
                height: 60.0,
                ..pet(centre)
            };
            let request = spring.tick(0.05, &mut field, input(Some(actual))).unwrap();
            assert_eq!(request.action, PetAction::Gather);
            assert_eq!(request.x, centre);
            assert!(field.total() < before);
            assert!((before - field.total() - pile_material(&spring)).abs() < 0.0001);
            assert!(spring
                .piles
                .iter()
                .all(|pile| (48.0..=852.0).contains(&pile.x)));
        }
    }

    #[test]
    fn boarding_and_ride_centres_fit_the_actual_pet_on_narrow_work_area() {
        for activity in [Activity::Swing, Activity::Slide, Activity::Bubbles] {
            let mut spring = Spring::new(59);
            spring.task = Some(Task::new(activity, 80.0));
            let mut field = field();
            let mut actual = Pet {
                width: 144.0,
                ..pet(80.0)
            };
            for _ in 0..80 {
                let input = Input {
                    width: 160.0,
                    ..input(Some(actual))
                };
                let request = spring.tick(0.05, &mut field, input).unwrap();
                assert!((72.0..=88.0).contains(&request.x));
                actual.x = request.x;
                actual.y = request.y;
            }
            assert!(spring.task.unwrap().elapsed > 3.0);
        }
    }

    #[test]
    fn progress_stops_when_real_pet_leaves_material() {
        let mut spring = gathering(300.0);
        let mut field = field();
        field.deposit(300.0, 30.0);
        spring.tick(0.05, &mut field, input(Some(pet(300.0))));
        let elapsed = spring.task.unwrap().elapsed;
        let remaining = field.total();
        let request = spring
            .tick(0.05, &mut field, input(Some(pet(500.0))))
            .unwrap();
        assert_eq!(request.action, PetAction::Gather);
        assert_eq!(spring.task.unwrap().elapsed, elapsed);
        assert_eq!(field.total(), remaining);
    }

    #[test]
    fn toy_requests_board_and_follow_actual_supported_pet() {
        for activity in [Activity::Swing, Activity::Slide, Activity::Bubbles] {
            let mut spring = Spring::new(17);
            spring.task = Some(Task::new(activity, 400.0));
            let mut field = field();
            let boarding = spring
                .tick(0.05, &mut field, input(Some(pet(850.0))))
                .unwrap();
            assert_eq!(boarding.y, 260.0);
            assert_eq!(spring.task.unwrap().elapsed, 0.0);
            let mut actual = pet(boarding.x);
            let mut elevated = false;
            for _ in 0..40 {
                let request = spring.tick(0.05, &mut field, input(Some(actual))).unwrap();
                elevated |= request.y < 250.0;
                actual.x = request.x;
                actual.y = request.y;
            }
            assert!(spring.task.unwrap().elapsed > 1.0);
            if activity != Activity::Bubbles {
                assert!(elevated);
            } else {
                assert!(!spring.bubbles.is_empty());
            }
            let elapsed = spring.task.unwrap().elapsed;
            let bubble_count = spring.bubbles.len();
            actual.grounded = false;
            assert!(spring.tick(0.05, &mut field, input(Some(actual))).is_none());
            assert_eq!(spring.task.unwrap().elapsed, elapsed);
            assert!(spring.bubbles.len() <= bubble_count);
            assert_eq!(field.total(), 0.0);
        }
    }

    #[test]
    fn piles_and_material_storage_stay_bounded() {
        let mut spring = Spring::new(11);
        let mut field = field();
        for index in 0..18 {
            let x = 40.0 + (index % 9) as f32 * 96.0;
            field.deposit(x, 500.0);
            spring.task = Some(Task::new(Activity::Gather, x));
            spring.rest = 1000.0;
            for _ in 0..120 {
                spring.tick(0.05, &mut field, input(Some(pet(x))));
                assert!(spring.piles.len() <= MAX_PILES);
                assert!(spring
                    .piles
                    .iter()
                    .all(|pile| pile.material <= PILE_CAPACITY + 0.0001));
            }
        }
        assert_eq!(spring.piles.len(), MAX_PILES);
        assert!(pile_material(&spring) <= MAX_PILES as f32 * PILE_CAPACITY + 0.0001);
        for pile in &mut spring.piles {
            pile.material = PILE_CAPACITY;
        }
        spring.task = Some(Task::new(Activity::Gather, 450.0));
        field.deposit(450.0, 20.0);
        let before = field.total();
        spring.tick(0.05, &mut field, input(Some(pet(450.0))));
        assert_eq!(field.total(), before);
    }

    #[test]
    fn cleaner_removes_ground_and_piles_as_it_crosses() {
        let mut spring = Spring::new(41);
        let mut field = field();
        field.deposit(100.0, 20.0);
        field.deposit(650.0, 20.0);
        spring.piles = vec![
            Pile {
                x: 100.0,
                material: 25.0,
                pattern: 1,
            },
            Pile {
                x: 650.0,
                material: 25.0,
                pattern: 2,
            },
        ];
        spring.cleaner.active = true;
        spring.cleaner.x = 50.0;
        spring.task = Some(Task::new(Activity::Gather, 100.0));
        spring.tick(0.05, &mut field, input(Some(pet(100.0))));
        assert!(spring.task.is_none());
        assert_eq!(field.height_at(100.0), 0.0);
        assert!(field.height_at(650.0) > 0.0);
        assert_eq!(spring.piles.len(), 1);
        assert_eq!(spring.piles[0].x, 650.0);
        for _ in 0..180 {
            spring.tick(0.05, &mut field, input(None));
        }
        assert_eq!(field.total(), 0.0);
        assert!(spring.piles.is_empty());
        assert_eq!(spring.cleaner.passes, 1);
        assert!((180.0..=225.0).contains(&spring.cleaner_interval));
    }

    #[test]
    fn empty_field_never_creates_piles_or_airborne_material() {
        let mut spring = Spring::new(0);
        let mut field = field();
        for _ in 0..500 {
            spring.tick(0.05, &mut field, input(None));
        }
        assert_eq!(field.total(), 0.0);
        assert!(spring.piles.is_empty());
        assert!(spring.bubbles.is_empty());
    }

    #[test]
    fn seeded_requests_and_opaque_pixel_art_are_deterministic() {
        let mut first = Spring::new(123);
        let mut second = Spring::new(123);
        let mut left = field();
        let mut right = field();
        left.deposit(330.0, 20.0);
        right.deposit(330.0, 20.0);
        for _ in 0..100 {
            assert_eq!(
                first.tick(0.05, &mut left, input(Some(pet(330.0)))),
                second.tick(0.05, &mut right, input(Some(pet(330.0))))
            );
        }
        let mut a = vec![0; 900 * 300];
        let mut b = vec![0; 900 * 300];
        first.draw(&mut Canvas {
            pixels: &mut a,
            stride: 900,
        });
        second.draw(&mut Canvas {
            pixels: &mut b,
            stride: 900,
        });
        assert_eq!(a, b);
        assert!(a.iter().any(|pixel| *pixel != 0));
        assert!(a.iter().all(|pixel| *pixel == 0 || pixel >> 24 == 255));
    }
}

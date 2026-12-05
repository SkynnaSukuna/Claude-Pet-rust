//! Golden leaf piles made from the shared ground material, with real-pet jumps.
//!
//! Ambient falling leaves belong to the native adapter. This module owns only
//! gathered piles, their ballistic scatter, and the occasional ground cleaner.

use super::{Canvas, Cleaner, Field, Input, Pet, PetAction, PetRequest};

const MAX_PILES: usize = 8;
const MAX_BURST_LEAVES: usize = 160;
const PILE_THRESHOLD: f32 = 96.0;
const GATHER_RATE: f32 = 34.0;
const GATHER_RADIUS: f32 = 56.0;
const MERGE_DISTANCE: f32 = 42.0;
const CLEANER_INTERVAL: f32 = 180.0;
const REQUEST_INTERVAL: f32 = 0.65;
const JUMP_START_TIMEOUT: f32 = 3.0;
const JUMP_FLIGHT_TIMEOUT: f32 = 6.0;
const CELEBRATION_TIME: f32 = 1.5;
const GRAVITY: f32 = 600.0;

const GOLD: [u32; 4] = [0xffffd33d, 0xffffe66a, 0xffefb322, 0xffffef95];
const LEAF_VEIN: u32 = 0xffac781b;

#[derive(Clone, Debug)]
struct Pile {
    id: u32,
    x: f32,
    material: f32,
    art_seed: u64,
}

impl Pile {
    fn radius(&self) -> f32 {
        8.0 + self.material.sqrt() * 3.5
    }

    fn height(&self) -> f32 {
        4.0 + self.material.sqrt() * 2.6
    }
}

#[derive(Clone, Debug, PartialEq)]
struct BurstLeaf {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    angle: f32,
    spin: f32,
    size: f32,
    color: u32,
    material: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Activity {
    Gathering,
    JumpRequested { pile_id: u32, age: f32 },
    Airborne { pile_id: u32, age: f32 },
    Celebrating { x: f32, remaining: f32 },
}

/// Autumn interaction uses the real pet supplied in each `Input`.
///
/// A `Jump` request must start an actual jump in the adapter, which must keep the
/// pet available and report its real `grounded` value throughout that jump.
/// Merely receiving a request, or waiting while grounded, never bursts a pile.
pub struct Autumn {
    rng: u64,
    next_pile_id: u32,
    piles: Vec<Pile>,
    burst: Vec<BurstLeaf>,
    pub(super) cleaner: Cleaner,
    activity: Activity,
    target: Option<f32>,
    request_wait: f32,
    floor: f32,
}

impl Autumn {
    pub fn new(seed: u64) -> Self {
        let rng = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        Self {
            rng: if rng == 0 { 1 } else { rng },
            next_pile_id: 0,
            piles: Vec::with_capacity(MAX_PILES),
            burst: Vec::with_capacity(MAX_BURST_LEAVES),
            cleaner: Cleaner::new(CLEANER_INTERVAL),
            activity: Activity::Gathering,
            target: None,
            request_wait: 0.0,
            floor: 1.0,
        }
    }

    pub fn tick(&mut self, dt: f32, field: &mut Field, input: Input) -> Option<PetRequest> {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.05)
        } else {
            0.0
        };
        self.floor = field.floor.max(1.0);
        self.request_wait = (self.request_wait - dt).max(0.0);

        // Resize can move the work-area edge while an interaction is in flight.
        for pile in &mut self.piles {
            pile.x = pile.x.clamp(0.0, field.width.max(1.0));
        }
        self.tick_burst(dt, field);
        if let Some((left, right)) = self.cleaner.tick(dt, field, CLEANER_INTERVAL) {
            let material = self.sweep_objects(left, right);
            self.cleaner.collect(material);
        }

        match self.activity {
            Activity::JumpRequested { pile_id, age } => {
                let Some(pile) = self.piles.iter().find(|pile| pile.id == pile_id) else {
                    self.finish_attempt();
                    return None;
                };
                if age + dt >= JUMP_START_TIMEOUT {
                    self.finish_attempt();
                } else if input
                    .pet
                    .is_some_and(|pet| available(pet) && !pet.grounded && near_x(pet, pile.x))
                {
                    self.activity = Activity::Airborne { pile_id, age: 0.0 };
                } else {
                    self.activity = Activity::JumpRequested {
                        pile_id,
                        age: age + dt,
                    };
                }
                return None;
            }
            Activity::Airborne { pile_id, age } => {
                let Some(index) = self.piles.iter().position(|pile| pile.id == pile_id) else {
                    self.finish_attempt();
                    return None;
                };
                if let Some(pet) = input.pet.filter(|pet| pet.grounded) {
                    if available(pet) && self.near_ground(pet, self.piles[index].x) {
                        let pile = self.piles.remove(index);
                        let x = pile.x;
                        self.scatter(pile, field);
                        self.activity = Activity::Celebrating {
                            x,
                            remaining: CELEBRATION_TIME,
                        };
                        self.target = None;
                        return Some(PetRequest::at(x, self.floor, PetAction::Cheer));
                    }
                    // Landing elsewhere cancels this attempt; walking over to
                    // the pile later must not masquerade as the missing landing.
                    self.finish_attempt();
                } else if age + dt >= JUMP_FLIGHT_TIMEOUT {
                    self.finish_attempt();
                } else {
                    self.activity = Activity::Airborne {
                        pile_id,
                        age: age + dt,
                    };
                }
                return None;
            }
            Activity::Celebrating { x, remaining } => {
                if remaining <= dt {
                    self.activity = Activity::Gathering;
                    self.request_wait = REQUEST_INTERVAL;
                } else {
                    self.activity = Activity::Celebrating {
                        x,
                        remaining: remaining - dt,
                    };
                }
                return None;
            }
            Activity::Gathering => {}
        }

        let pet = input.pet.filter(|pet| available(*pet))?;
        if !pet.grounded {
            return None;
        }
        // A grounded ledge pet still needs a floor-level approach request so
        // the adapter can hop down. Material transfer and Jump remain gated
        // separately by near_ground below.

        if let Some(pile) = self
            .piles
            .iter()
            .filter(|pile| pile.material >= PILE_THRESHOLD - 0.001)
            .min_by(|a, b| (a.x - pet.x).abs().total_cmp(&(b.x - pet.x).abs()))
        {
            let (id, x) = (pile.id, pile.x);
            if self.near_ground(pet, x) && self.request_wait <= 0.0 {
                self.activity = Activity::JumpRequested {
                    pile_id: id,
                    age: 0.0,
                };
                return Some(PetRequest::at(x, self.floor, PetAction::Jump));
            }
            return self.request(x, PetAction::Gather);
        }

        let target = self.choose_target(field, pet)?;
        self.target = Some(target);
        if self.near_ground(pet, target) {
            let existing = self
                .piles
                .iter()
                .position(|pile| (pile.x - target).abs() <= MERGE_DISTANCE);
            // Never take material that cannot be represented by a bounded pile.
            if existing.is_some() || self.piles.len() < MAX_PILES {
                let held = existing.map_or(0.0, |index| self.piles[index].material);
                let amount = (GATHER_RATE * dt).min((PILE_THRESHOLD - held).max(0.0));
                let taken = field.gather(pet.x, GATHER_RADIUS + pet.width * 0.5, amount);
                if taken > 0.0 {
                    let index = if let Some(index) = existing {
                        index
                    } else {
                        self.next_pile_id = self.next_pile_id.wrapping_add(1);
                        random(&mut self.rng);
                        self.piles.push(Pile {
                            id: self.next_pile_id,
                            x: target,
                            material: 0.0,
                            art_seed: self.rng,
                        });
                        self.piles.len() - 1
                    };
                    self.piles[index].material += taken;
                }
            }
        }
        self.request(target, PetAction::Gather)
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
        self.burst.retain(|leaf| {
            let hit = leaf.x >= left && leaf.x <= right && leaf.y >= self.floor - 24.0;
            if hit {
                material += leaf.material;
            }
            !hit
        });
        if self.target.is_some_and(|x| x >= left && x <= right) {
            self.target = None;
        }
        material
    }

    pub fn draw(&self, canvas: &mut Canvas<'_>) {
        for pile in &self.piles {
            self.draw_pile(canvas, pile);
        }
        for leaf in &self.burst {
            draw_leaf(canvas, leaf.x, leaf.y, leaf.size, leaf.angle, leaf.color);
        }
        if let Activity::Celebrating { x, remaining } = self.activity {
            // A few square glints reinforce the real pet's requested cheer.
            let progress = 1.0 - remaining / CELEBRATION_TIME;
            if progress < 0.8 {
                for i in 0..5 {
                    let side = i as f32 - 2.0;
                    let px = x + side * (15.0 + progress * 20.0);
                    let py = self.floor - 48.0 - (2.0 - side.abs()) * 10.0 - progress * 28.0;
                    canvas.rect(px - 2.0, py, 5.0, 1.0, GOLD[1]);
                    canvas.rect(px, py - 2.0, 1.0, 5.0, GOLD[3]);
                }
            }
        }
        self.cleaner.draw(canvas, self.floor, false);
    }

    fn near_ground(&self, pet: Pet, x: f32) -> bool {
        pet.grounded && near_x(pet, x) && (pet.y - self.floor).abs() <= 30.0
    }

    fn finish_attempt(&mut self) {
        self.activity = Activity::Gathering;
        self.request_wait = 1.5;
        self.target = None;
    }

    fn request(&mut self, x: f32, action: PetAction) -> Option<PetRequest> {
        if self.request_wait > 0.0 {
            return None;
        }
        self.request_wait = REQUEST_INTERVAL;
        Some(PetRequest::at(x, self.floor, action))
    }

    fn choose_target(&self, field: &Field, pet: Pet) -> Option<f32> {
        if let Some(target) = self.target.filter(|x| {
            *x >= 0.0
                && *x <= field.width
                && material_near(field, *x, GATHER_RADIUS) > 0.01
                && (self.piles.len() < MAX_PILES
                    || self
                        .piles
                        .iter()
                        .any(|pile| (pile.x - *x).abs() <= MERGE_DISTANCE))
        }) {
            return Some(target);
        }
        // Keep building an existing nearby mound whenever actual leaves remain
        // around it, instead of leaving a new little mound for every cell.
        if let Some(pile) = self
            .piles
            .iter()
            .filter(|pile| {
                pile.material < PILE_THRESHOLD && material_near(field, pile.x, GATHER_RADIUS) > 0.01
            })
            .min_by(|a, b| (a.x - pet.x).abs().total_cmp(&(b.x - pet.x).abs()))
        {
            return Some(pile.x);
        }
        if self.piles.len() >= MAX_PILES {
            return None;
        }
        let x = field.richest()?;
        Some(
            self.piles
                .iter()
                .find(|pile| (pile.x - x).abs() <= MERGE_DISTANCE)
                .map_or(x, |pile| pile.x),
        )
    }

    fn tick_burst(&mut self, dt: f32, field: &mut Field) {
        let width = field.width.max(1.0);
        let floor = self.floor;
        self.burst.retain_mut(|leaf| {
            leaf.vy += GRAVITY * dt;
            leaf.x += leaf.vx * dt;
            leaf.y += leaf.vy * dt;
            leaf.angle += leaf.spin * dt;
            if leaf.x < 0.0 {
                leaf.x = 0.0;
                leaf.vx = leaf.vx.abs() * 0.6;
            } else if leaf.x > width {
                leaf.x = width;
                leaf.vx = -leaf.vx.abs() * 0.6;
            }
            if leaf.vy > 0.0 && leaf.y >= floor - field.height_at(leaf.x) {
                recycle(field, leaf.x, leaf.material);
                false
            } else {
                true
            }
        });
    }

    fn scatter(&mut self, pile: Pile, field: &mut Field) {
        let count = ((pile.material * 0.75).ceil() as usize)
            .clamp(1, 96)
            .min(MAX_BURST_LEAVES.saturating_sub(self.burst.len()));
        if count == 0 {
            // Defensive capacity fallback still returns actual gathered leaves.
            recycle(field, pile.x, pile.material);
            return;
        }
        let material = pile.material / count as f32;
        for _ in 0..count {
            let x = pile.x + (random(&mut self.rng) - 0.5) * pile.radius() * 1.25;
            let y = self.floor - 5.0 - random(&mut self.rng) * pile.height();
            let vx = (random(&mut self.rng) - 0.5) * 330.0;
            let vy = -205.0 - random(&mut self.rng) * 170.0;
            let angle = random(&mut self.rng) * std::f32::consts::TAU;
            let spin = (random(&mut self.rng) - 0.5) * 13.0;
            let size = 3.0 + random(&mut self.rng) * 3.0;
            let color = GOLD[(random(&mut self.rng) * GOLD.len() as f32) as usize];
            self.burst.push(BurstLeaf {
                x,
                y,
                vx,
                vy,
                angle,
                spin,
                size,
                color,
                material,
            });
        }
    }

    fn draw_pile(&self, canvas: &mut Canvas<'_>, pile: &Pile) {
        let radius = pile.radius();
        let height = pile.height();
        // Two-pixel steps give the pile a clear, growing pixel-art silhouette.
        for row in (0..height.ceil() as i32).step_by(2) {
            let t = row as f32 / height;
            let half = (radius * (1.0 - t * t).max(0.0).sqrt() / 2.0).round() * 2.0;
            let color = match row / 2 % 4 {
                0 => GOLD[2],
                1 => GOLD[0],
                _ => GOLD[1],
            };
            canvas.rect(
                pile.x.round() - half,
                self.floor.round() - row as f32 - 2.0,
                half * 2.0 + 1.0,
                2.0,
                color,
            );
        }
        let mut seed = pile.art_seed;
        let count = (pile.material * 0.7).ceil().clamp(3.0, 72.0) as usize;
        for _ in 0..count {
            let dx = (random(&mut seed) - 0.5) * radius * 1.7;
            let arch = (1.0 - (dx / radius).powi(2)).max(0.0).sqrt();
            let y = self.floor - 3.0 - random(&mut seed) * (height * arch - 3.0).max(0.0);
            let angle = random(&mut seed) * std::f32::consts::TAU;
            let size = 3.0 + random(&mut seed) * 2.0;
            let color = GOLD[(random(&mut seed) * GOLD.len() as f32) as usize];
            draw_leaf(canvas, pile.x + dx, y, size, angle, color);
        }
    }
}

fn available(pet: Pet) -> bool {
    pet.available
        && pet.x.is_finite()
        && pet.y.is_finite()
        && pet.width.is_finite()
        && pet.height.is_finite()
        && pet.width >= 0.0
        && pet.height >= 0.0
}

fn near_x(pet: Pet, x: f32) -> bool {
    (pet.x - x).abs() <= pet.width * 0.5 + 18.0
}

fn material_near(field: &Field, x: f32, radius: f32) -> f32 {
    field
        .cells()
        .iter()
        .enumerate()
        .filter(|(i, _)| ((*i as f32 + 0.5) * 6.0 - x).abs() <= radius)
        .map(|(_, amount)| *amount)
        .sum()
}

fn recycle(field: &mut Field, x: f32, amount: f32) {
    // Keep the full five-cell deposit kernel on screen when the field permits
    // it. A burst bouncing off the desktop edge should not lose its material.
    let count = field.cells().len();
    let x = if count >= 5 {
        x.clamp(15.0, (count as f32 - 2.5) * 6.0)
    } else {
        x
    };
    field.deposit(x, amount);
}

fn random(state: &mut u64) -> f32 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 40) as f32 / 16_777_216.0
}

fn draw_leaf(canvas: &mut Canvas<'_>, x: f32, y: f32, size: f32, angle: f32, color: u32) {
    const PIXELS: &[(i32, i32)] = &[
        (0, -3),
        (-1, -2),
        (0, -2),
        (1, -2),
        (-2, -1),
        (-1, -1),
        (0, -1),
        (1, -1),
        (2, -1),
        (-2, 0),
        (-1, 0),
        (0, 0),
        (1, 0),
        (2, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
        (0, 2),
    ];
    let rotation = (angle / std::f32::consts::FRAC_PI_2).round() as i32;
    let scale = if size >= 5.0 { 2.0 } else { 1.0 };
    let transform = |dx: i32, dy: i32| match rotation.rem_euclid(4) {
        0 => (dx, dy),
        1 => (-dy, dx),
        2 => (-dx, -dy),
        _ => (dy, -dx),
    };
    let x = x.round();
    let y = y.round();
    for &(dx, dy) in PIXELS {
        let (dx, dy) = transform(dx, dy);
        canvas.rect(
            x + dx as f32 * scale,
            y + dy as f32 * scale,
            scale,
            scale,
            color,
        );
    }
    for (dx, dy, color) in [(0, -1, GOLD[3]), (0, 1, LEAF_VEIN), (0, 3, LEAF_VEIN)] {
        let (dx, dy) = transform(dx, dy);
        canvas.rect(
            x + dx as f32 * scale,
            y + dy as f32 * scale,
            scale,
            scale,
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(width: f32) -> Field {
        let mut field = Field::default();
        field.resize(width, 480.0);
        field
    }

    fn pet(x: f32) -> Pet {
        Pet {
            x,
            y: 480.0,
            width: 96.0,
            height: 96.0,
            facing: 1,
            available: true,
            grounded: true,
            on_ledge: false,
        }
    }

    fn input(field: &Field, pet: Option<Pet>) -> Input {
        Input {
            width: field.width,
            height: 600.0,
            floor: field.floor,
            pointer: None,
            pet,
        }
    }

    fn tick(scene: &mut Autumn, field: &mut Field, pet: Option<Pet>) -> Option<PetRequest> {
        let input = input(field, pet);
        scene.tick(0.05, field, input)
    }

    fn stored(scene: &Autumn) -> f32 {
        scene.piles.iter().map(|pile| pile.material).sum::<f32>()
            + scene.burst.iter().map(|leaf| leaf.material).sum::<f32>()
    }

    fn pile(id: u32, x: f32, material: f32) -> Pile {
        Pile {
            id,
            x,
            material,
            art_seed: 17 + id as u64,
        }
    }

    #[test]
    fn gathering_consumes_actual_material_only_near_an_available_grounded_pet() {
        let mut scene = Autumn::new(7);
        let mut field = field(900.0);
        for _ in 0..40 {
            assert!(tick(&mut scene, &mut field, Some(pet(450.0))).is_none());
        }
        assert!(scene.piles.is_empty());
        field.deposit(450.0, 38.0);
        let initial = field.total();
        let mut unavailable = pet(450.0);
        unavailable.available = false;
        let mut high = pet(450.0);
        high.y -= 100.0;
        let mut airborne = pet(450.0);
        airborne.grounded = false;
        for actual in [
            None,
            Some(unavailable),
            Some(high),
            Some(airborne),
            Some(pet(70.0)),
        ] {
            for _ in 0..30 {
                tick(&mut scene, &mut field, actual);
            }
            assert_eq!(field.total(), initial);
            assert!(scene.piles.is_empty());
        }
        for _ in 0..40 {
            tick(&mut scene, &mut field, Some(pet(450.0)));
        }
        assert!(field.total() < 0.001);
        assert_eq!(scene.piles.len(), 1);
        assert!((stored(&scene) - initial).abs() < 0.001);
        assert!(scene.burst.is_empty());
        assert!(scene.piles[0].material < PILE_THRESHOLD);
    }

    #[test]
    fn ledge_pet_receives_floor_approach_without_remote_gathering_or_jump() {
        let mut scene = Autumn::new(13);
        let mut field = field(900.0);
        field.deposit(450.0, 38.0);
        let initial = field.total();
        let mut ledge_pet = pet(450.0);
        ledge_pet.y -= 180.0;
        let request = tick(&mut scene, &mut field, Some(ledge_pet)).unwrap();
        assert_eq!(request.action, PetAction::Gather);
        assert_eq!(request.y, field.floor);
        for _ in 0..30 {
            tick(&mut scene, &mut field, Some(ledge_pet));
        }
        assert_eq!(field.total(), initial);
        assert!(scene.piles.is_empty());

        scene.piles.push(pile(1, 450.0, PILE_THRESHOLD));
        scene.request_wait = 0.0;
        let request = tick(&mut scene, &mut field, Some(ledge_pet)).unwrap();
        assert_eq!(request.action, PetAction::Gather);
        assert!(matches!(scene.activity, Activity::Gathering));
        assert!(scene.burst.is_empty());
        scene.request_wait = 0.0;
        let request = tick(&mut scene, &mut field, Some(pet(450.0))).unwrap();
        assert_eq!(request.action, PetAction::Jump);
        assert_eq!(field.total(), initial);
    }

    #[test]
    fn threshold_jump_airborne_landing_cheer_and_recycling_conserve_leaves() {
        let mut scene = Autumn::new(19);
        let mut field = field(1200.0);
        field.deposit(600.0, 128.0);
        let initial = field.total();
        let mut jump = None;
        for _ in 0..180 {
            let request = tick(&mut scene, &mut field, Some(pet(600.0)));
            if request.is_some_and(|request| request.action == PetAction::Jump) {
                jump = request;
                break;
            }
        }
        assert_eq!(jump.unwrap().action, PetAction::Jump);
        assert!(scene.piles[0].material >= PILE_THRESHOLD - 0.001);
        assert!(scene.burst.is_empty());
        for _ in 0..12 {
            assert!(tick(&mut scene, &mut field, Some(pet(600.0))).is_none());
            assert!(scene.burst.is_empty());
        }
        let mut flying = pet(600.0);
        flying.grounded = false;
        flying.y -= 90.0;
        tick(&mut scene, &mut field, Some(flying));
        assert!(matches!(scene.activity, Activity::Airborne { .. }));
        assert!(scene.burst.is_empty());
        let cheer = tick(&mut scene, &mut field, Some(pet(600.0))).unwrap();
        assert_eq!(cheer.action, PetAction::Cheer);
        assert!(scene.piles.is_empty());
        assert!(!scene.burst.is_empty());
        assert!(scene.burst.len() <= MAX_BURST_LEAVES);
        assert!(scene.burst.iter().all(|leaf| leaf.vy < 0.0));
        assert!((field.total() + stored(&scene) - initial).abs() < 0.002);
        for _ in 0..80 {
            tick(&mut scene, &mut field, None);
        }
        assert!(scene.burst.is_empty());
        assert!((field.total() - initial).abs() < 0.003);
    }

    #[test]
    fn grounded_timeout_and_landing_elsewhere_do_not_burst() {
        let mut scene = Autumn::new(3);
        let mut field = field(1000.0);
        scene.piles.push(pile(1, 300.0, PILE_THRESHOLD));
        assert_eq!(
            tick(&mut scene, &mut field, Some(pet(300.0)))
                .unwrap()
                .action,
            PetAction::Jump
        );
        for _ in 0..62 {
            tick(&mut scene, &mut field, Some(pet(300.0)));
        }
        assert_eq!(scene.piles.len(), 1);
        assert!(scene.burst.is_empty());
        assert!(matches!(scene.activity, Activity::Gathering));

        scene.request_wait = 0.0;
        tick(&mut scene, &mut field, Some(pet(300.0)));
        let mut flying = pet(300.0);
        flying.grounded = false;
        tick(&mut scene, &mut field, Some(flying));
        tick(&mut scene, &mut field, Some(pet(800.0)));
        tick(&mut scene, &mut field, Some(pet(300.0)));
        assert!(scene.burst.is_empty());
        assert_eq!(scene.piles.len(), 1);
        assert!(matches!(scene.activity, Activity::Gathering));
    }

    #[test]
    fn cleaner_removes_ground_and_piles_only_as_it_crosses_them() {
        let mut scene = Autumn::new(5);
        let mut field = field(1000.0);
        for (id, x) in [(1, 180.0), (2, 780.0)] {
            field.deposit(x, 30.0);
            scene.piles.push(pile(id, x, 40.0));
        }
        assert_eq!(scene.cleaner.wait, CLEANER_INTERVAL);
        scene.cleaner.wait = 0.0;
        tick(&mut scene, &mut field, None);
        assert_eq!(scene.piles.len(), 2);
        assert_eq!(field.total(), 60.0);
        for _ in 0..45 {
            tick(&mut scene, &mut field, None);
        }
        assert!(scene.cleaner.active);
        assert_eq!(scene.piles.len(), 1);
        assert_eq!(scene.piles[0].x, 780.0);
        assert_eq!(material_near(&field, 180.0, 35.0), 0.0);
        assert!(material_near(&field, 780.0, 35.0) > 29.9);
        for _ in 0..160 {
            tick(&mut scene, &mut field, None);
        }
        assert!(!scene.cleaner.active);
        assert_eq!(scene.cleaner.passes, 1);
        assert!(scene.cleaner.wait > 170.0);
        assert!(scene.piles.is_empty());
        assert_eq!(field.total(), 0.0);
    }

    #[test]
    fn pile_and_burst_storage_remain_bounded_without_consuming_unstored_material() {
        let mut scene = Autumn::new(31);
        let mut field = field(4800.0);
        for i in 0..MAX_PILES + 4 {
            let x = 150.0 + i as f32 * 250.0;
            field.deposit(x, 8.0);
            for _ in 0..12 {
                tick(&mut scene, &mut field, Some(pet(x)));
            }
            assert!(scene.piles.len() <= MAX_PILES);
            assert!(scene
                .piles
                .iter()
                .all(|pile| pile.material <= PILE_THRESHOLD));
        }
        assert_eq!(scene.piles.len(), MAX_PILES);
        assert!((field.total() + stored(&scene) - 96.0).abs() < 0.002);
        assert!(field.total() >= 31.9);

        let mut bursts = Autumn::new(31);
        let mut recycled = self::field(4800.0);
        for i in 0..12 {
            bursts.scatter(
                pile(i, 200.0 + i as f32 * 300.0, PILE_THRESHOLD),
                &mut recycled,
            );
            assert!(bursts.burst.len() <= MAX_BURST_LEAVES);
        }
        assert_eq!(bursts.burst.len(), MAX_BURST_LEAVES);
        assert!((recycled.total() + stored(&bursts) - 12.0 * PILE_THRESHOLD).abs() < 0.01);
    }

    #[test]
    fn equal_seed_and_inputs_give_equal_bursts_and_crisp_opaque_art() {
        let mut first = Autumn::new(211);
        let mut second = Autumn::new(211);
        let mut first_field = field(800.0);
        let mut second_field = field(800.0);
        for scene in [&mut first, &mut second] {
            scene.floor = 480.0;
            scene.piles.push(pile(1, 400.0, PILE_THRESHOLD));
        }
        for actual in [Some(pet(400.0)), None] {
            tick(&mut first, &mut first_field, actual);
            tick(&mut second, &mut second_field, actual);
        }
        let mut flying = pet(400.0);
        flying.grounded = false;
        for actual in [Some(flying), Some(pet(400.0))] {
            tick(&mut first, &mut first_field, actual);
            tick(&mut second, &mut second_field, actual);
        }
        assert!(!first.burst.is_empty());
        assert_eq!(first.burst, second.burst);
        let mut pixels = vec![0; 800 * 600];
        let mut duplicate = pixels.clone();
        first.draw(&mut Canvas {
            pixels: &mut pixels,
            stride: 800,
        });
        second.draw(&mut Canvas {
            pixels: &mut duplicate,
            stride: 800,
        });
        assert_eq!(pixels, duplicate);
        assert!(pixels.iter().any(|pixel| *pixel == GOLD[1]));
        assert!(pixels
            .iter()
            .all(|pixel| *pixel == 0 || *pixel >> 24 == 255));
    }
}

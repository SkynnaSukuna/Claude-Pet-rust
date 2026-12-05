//! Small, infrequent surprises. Only one can own the real pet at a time.

use super::{portrait, Canvas, Cleaner, Field, Input, Pet, PetAction, PetRequest};
use crate::seasons::Season;

const ROLL_TIME: f32 = 3.2;
const RECOVER_TIME: f32 = 1.6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    SnowRoll,
    Author,
    Ufo,
    LeafCrown,
}

#[derive(Clone, Copy, Debug)]
struct Event {
    kind: Kind,
    age: f32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    mass: f32,
}

pub struct EasterEggs {
    rng: u64,
    wait: f32,
    snow_wait: f32,
    seen_pass: Option<u32>,
    last: Option<Kind>,
    event: Option<Event>,
}

impl EasterEggs {
    pub fn new(seed: u64) -> Self {
        let mut eggs = Self {
            rng: seed ^ 0x9e37_79b9_7f4a_7c15,
            wait: 0.0,
            snow_wait: 0.0,
            seen_pass: None,
            last: None,
            event: None,
        };
        eggs.wait = 300.0 + eggs.random() * 240.0;
        eggs
    }

    pub fn active(&self) -> Option<Kind> {
        self.event.map(|event| event.kind)
    }

    fn random(&mut self) -> f32 {
        self.rng = self
            .rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.rng >> 40) as f32 / (1u32 << 24) as f32
    }

    fn rest(&mut self) {
        self.wait = 600.0 + self.random() * 480.0;
        self.snow_wait = self.snow_wait.max(600.0);
    }

    /// Cancel on lost availability, leaving any borrowed snow in the scene.
    pub fn cancel(&mut self, field: &mut Field) {
        if let Some(event) = self.event.take() {
            field.deposit(event.x, event.mass);
            self.rest();
        }
    }

    /// A disappearing monitor cannot retain a loan from the desktop cleaner.
    /// Returning directly avoids depositing into a field that is about to drop.
    pub fn return_to_cleaner(&mut self, cleaner: &mut Cleaner) {
        if let Some(event) = self.event.take() {
            cleaner.collect(event.mass);
            self.rest();
        }
    }

    pub fn tick(
        &mut self,
        dt: f32,
        season: Season,
        input: Input,
        field: &mut Field,
    ) -> Option<PetRequest> {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.05)
        } else {
            0.0
        };
        self.snow_wait = (self.snow_wait - dt).max(0.0);
        let pet = input.pet.filter(valid_pet);
        let eligible = pet.is_some_and(|pet| pet.available && pet.grounded && !pet.on_ledge);
        if season == Season::Off || !eligible {
            self.cancel(field);
            return None;
        }
        let pet = pet.unwrap();
        if let Some(mut event) = self.event {
            // Dragging, a window ledge, a changed monitor or a replaced action
            // must not let an old scene pull the pet back across the desktop.
            if (pet.x - event.x).abs() > pet.width.max(40.0) * 1.5
                || (pet.y - event.y).abs() > pet.height.max(24.0)
                || input.width < event.width * 4.0
            {
                self.cancel(field);
                return None;
            }
            event.age += dt;
            if event.kind == Kind::SnowRoll && event.age < ROLL_TIME {
                let edge = input.width - event.width * 0.625;
                event.x = (event.x + dt * 145.0).min(edge);
            }
            if event.kind == Kind::SnowRoll && event.age >= ROLL_TIME && event.mass > 0.0 {
                field.deposit(event.x, event.mass);
                event.mass = 0.0;
            }
            event.y = (input.floor - field.height_at(event.x)).max(event.height);
            let duration = match event.kind {
                Kind::SnowRoll => ROLL_TIME + RECOVER_TIME,
                Kind::Author => 8.0,
                Kind::Ufo => 7.0,
                Kind::LeafCrown => 6.0,
            };
            if event.age >= duration {
                self.event = None;
                self.rest();
                return None;
            }
            self.event = Some(event);
            return Some(request(event));
        }
        // Count quiet, grounded screen time, rather than interrupting sleep,
        // typing, music, dragging or a ride on the ordinary seasonal toys.
        if dt <= 0.0
            || (pet.y - (input.floor - field.height_at(pet.x))).abs() > 12.0
            || input.width < pet.width * 4.0
            || pet.y < 160.0
        {
            return None;
        }
        self.wait = (self.wait - dt).max(0.0);
        if self.wait > 0.0 {
            return None;
        }
        let choices: &[Kind] = if season == Season::Autumn {
            &[Kind::Author, Kind::Ufo, Kind::LeafCrown]
        } else {
            &[Kind::Author, Kind::Ufo]
        };
        let mut index = (self.random() * choices.len() as f32) as usize % choices.len();
        if Some(choices[index]) == self.last {
            index = (index + 1) % choices.len();
        }
        let kind = choices[index];
        self.last = Some(kind);
        let event = Event {
            kind,
            age: 0.0,
            x: pet.x,
            y: pet.y,
            width: pet.width,
            height: pet.height,
            mass: 0.0,
        };
        self.event = Some(event);
        Some(request(event))
    }

    /// Called after the actual cleaner sweeps, with its local-screen x. The
    /// snow coat is borrowed from its conserved load and returned on escape.
    pub fn encounter(
        &mut self,
        season: Season,
        pet: Option<Pet>,
        width: f32,
        floor: f32,
        cleaner: &mut Cleaner,
        local_x: f32,
    ) -> Option<PetRequest> {
        let pet = pet.filter(valid_pet)?;
        if season != Season::Winter
            || !cleaner.active
            || self.event.is_some()
            || self.snow_wait > 0.0
            || self.seen_pass == Some(cleaner.passes)
        {
            return None;
        }
        let front = local_x + cleaner.mound_front_offset().max(52.0);
        if front < pet.x - pet.width * 0.5 || local_x > pet.x + pet.width * 0.5 {
            return None;
        }
        self.seen_pass = Some(cleaner.passes);
        let radius = pet.width * 0.625;
        let mass = std::f32::consts::PI * radius * radius / super::MATERIAL_CELL_WIDTH;
        if !pet.available
            || !pet.grounded
            || pet.on_ledge
            || (pet.y - floor).abs() > 24.0
            || pet.x + radius + 240.0 > width
            || pet.y < radius * 2.0
            || cleaner.material < mass
            || self.random() >= 0.2
        {
            return None;
        }
        cleaner.material -= mass;
        let event = Event {
            kind: Kind::SnowRoll,
            age: 0.0,
            x: pet.x,
            y: pet.y,
            width: pet.width,
            height: pet.height,
            mass,
        };
        self.event = Some(event);
        self.last = Some(Kind::SnowRoll);
        Some(request(event))
    }

    pub fn draw(&self, canvas: &mut Canvas<'_>) {
        let Some(event) = self.event else { return };
        match event.kind {
            Kind::Author => draw_author(canvas, event),
            Kind::Ufo => draw_ufo(canvas, event),
            Kind::SnowRoll if event.age >= ROLL_TIME => {
                let t = event.age - ROLL_TIME;
                for i in 0..12 {
                    let angle = i as f32 * 2.39996;
                    let x = event.x + angle.cos() * (22.0 + t * 55.0);
                    let y = event.y - event.height * 0.5 - angle.sin().abs() * (25.0 + t * 40.0)
                        + t * t * 65.0;
                    canvas.rect(x, y, 3.0, 3.0, 0xffd4efff);
                }
            }
            Kind::LeafCrown | Kind::SnowRoll => {}
        }
    }
}

fn valid_pet(pet: &Pet) -> bool {
    [pet.x, pet.y, pet.width, pet.height]
        .iter()
        .all(|v| v.is_finite())
        && pet.width >= 8.0
        && pet.height >= 5.0
}

fn request(event: Event) -> PetRequest {
    PetRequest::at(
        event.x,
        event.y,
        match event.kind {
            Kind::SnowRoll if event.age < ROLL_TIME => PetAction::SnowRide,
            Kind::SnowRoll => PetAction::SnowEscape,
            Kind::Author => PetAction::Tribute,
            Kind::Ufo if event.age < 4.0 => PetAction::SkyWatch,
            Kind::Ufo => PetAction::Cheer,
            Kind::LeafCrown => PetAction::Royal,
        },
    )
}

fn draw_author(canvas: &mut Canvas<'_>, event: Event) {
    let scale = 2.0;
    let w = portrait::WIDTH as f32 * scale;
    let h = portrait::HEIGHT as f32 * scale;
    let screen_height = canvas.pixels.len().checked_div(canvas.stride).unwrap_or(0) as f32;
    let on_right = event.x + event.width * 0.5 + w + 30.0 < canvas.stride as f32;
    let x = if on_right {
        event.x + event.width * 0.5 + 18.0
    } else {
        event.x - event.width * 0.5 - w - 18.0
    }
    .clamp(8.0, (canvas.stride as f32 - w - 8.0).max(8.0));
    let reveal = (event.age / 0.6).min(1.0).min((8.0 - event.age) / 0.6);
    let y = (event.y - h - 26.0 + (1.0 - reveal) * 18.0)
        .clamp(8.0, (screen_height - h - 28.0).max(8.0));
    // Tiny easel and gilded frame. The plaque intentionally credits the
    // original project, without guessing a real name from an avatar.
    canvas.rect(x + 10.0, y + h + 8.0, 5.0, 18.0, 0xff85583a);
    canvas.rect(x + w - 15.0, y + h + 8.0, 5.0, 18.0, 0xff85583a);
    canvas.rect(x - 6.0, y - 6.0, w + 12.0, h + 26.0, 0xff493528);
    canvas.rect(x - 3.0, y - 3.0, w + 6.0, h + 20.0, 0xffe8bb68);
    for (row, cells) in portrait::PIXELS.iter().enumerate() {
        for (column, &index) in cells.iter().enumerate() {
            canvas.detail_rect(
                x + column as f32 * scale,
                y + row as f32 * scale,
                scale,
                scale,
                portrait::PALETTE[index as usize],
            );
        }
    }
    let label = b"author";
    let left = x + (w - crate::font::width(label) as f32) * 0.5;
    crate::font::draw(label, |column, row| {
        canvas.detail_rect(
            left + column as f32,
            y + h + 5.0 + row as f32,
            1.0,
            1.0,
            0xff493528,
        );
    });
    let glint = (event.age * 3.0) as i32 % 3;
    if glint == 0 {
        star(canvas, x + w + 6.0, y - 5.0, 0xffffe4a0);
    }
}

fn draw_ufo(canvas: &mut Canvas<'_>, event: Event) {
    let t = event.age;
    let approach = ((2.0 - t) / 2.0).max(0.0);
    let depart = ((t - 5.0) / 2.0).max(0.0);
    let x = event.x + approach * 210.0 + depart * 250.0;
    let y = (event.y - event.height - 102.0).max(35.0) - depart * 140.0 + (t * 3.0).sin() * 4.0;
    if (2.0..4.7).contains(&t) {
        // Sparse pixels keep the desktop visible through the tractor beam.
        let bottom = event.y - 12.0;
        let rows = ((bottom - y - 15.0) / 8.0).max(0.0) as usize;
        for row in 0..rows.min(100) {
            let spread = 8.0 + row as f32 * 1.4;
            for side in [-1.0, 1.0] {
                canvas.rect(
                    x + side * spread,
                    y + 15.0 + row as f32 * 8.0,
                    3.0,
                    3.0,
                    0xff87dec9,
                );
            }
        }
        // The visitors return a cookie instead of taking the pet away.
        let fall = ((t - 2.8) / 1.4).clamp(0.0, 1.0);
        let cookie_y = y + 26.0 + (bottom - y - 26.0) * fall;
        canvas.disc(x, cookie_y, 7.0, 0xffe6b375);
        for (dx, dy) in [(-3.0, -2.0), (3.0, 2.0), (-1.0, 4.0)] {
            canvas.rect(x + dx, cookie_y + dy, 2.0, 2.0, 0xff855338);
        }
    }
    canvas.rect(x - 12.0, y - 12.0, 24.0, 13.0, 0xff9adfef);
    canvas.rect(x - 7.0, y - 16.0, 14.0, 4.0, 0xffd5f7ff);
    canvas.rect(x - 28.0, y, 56.0, 9.0, 0xff697a99);
    canvas.rect(x - 20.0, y + 9.0, 40.0, 5.0, 0xff35425d);
    for i in 0..5 {
        canvas.rect(
            x - 20.0 + i as f32 * 10.0,
            y + 3.0,
            4.0,
            4.0,
            if (t * 8.0) as usize % 5 == i {
                0xffffe381
            } else {
                0xffb399fa
            },
        );
    }
    // Two eyes peek from the cockpit.
    canvas.rect(x - 5.0, y - 8.0, 3.0, 4.0, 0xff263547);
    canvas.rect(x + 3.0, y - 8.0, 3.0, 4.0, 0xff263547);
}

fn star(canvas: &mut Canvas<'_>, x: f32, y: f32, color: u32) {
    canvas.rect(x - 4.0, y, 10.0, 2.0, color);
    canvas.rect(x, y - 4.0, 2.0, 10.0, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Input {
        Input {
            width: 1200.0,
            height: 700.0,
            floor: 660.0,
            pointer: None,
            pet: Some(Pet {
                x: 400.0,
                y: 660.0,
                width: 64.0,
                height: 40.0,
                facing: 1,
                available: true,
                grounded: true,
                on_ledge: false,
            }),
        }
    }

    fn roll() -> (EasterEggs, Cleaner, Field, Input) {
        let input = input();
        let mut cleaner = Cleaner::new(0.0);
        cleaner.active = true;
        cleaner.x = 330.0;
        cleaner.material = 4000.0;
        for seed in 0..100 {
            let mut eggs = EasterEggs::new(seed);
            if eggs
                .encounter(
                    Season::Winter,
                    input.pet,
                    input.width,
                    input.floor,
                    &mut cleaner,
                    330.0,
                )
                .is_some()
            {
                let mut field = Field::default();
                field.resize(input.width, input.floor);
                return (eggs, cleaner, field, input);
            }
        }
        panic!("eligible seeds must include a rare cleaner encounter");
    }

    #[test]
    fn roll_returns_all_borrowed_snow_and_releases_the_pet() {
        let (mut eggs, cleaner, mut field, mut input) = roll();
        let mut rode = false;
        let mut recovered = false;
        for _ in 0..120 {
            if let Some(request) = eggs.tick(0.05, Season::Winter, input, &mut field) {
                rode |= request.action == PetAction::SnowRide;
                recovered |= request.action == PetAction::SnowEscape;
                let pet = input.pet.as_mut().unwrap();
                pet.x = request.x;
                pet.y = request.y;
            }
            let carried = eggs.event.map_or(0.0, |event| event.mass);
            assert!((cleaner.material + field.total() + carried - 4000.0).abs() < 0.01);
        }
        assert!(rode && recovered);
        assert_eq!(eggs.active(), None);
        assert!(input.pet.unwrap().x < input.width - 40.0);
    }

    #[test]
    fn grabbing_or_losing_the_pet_cancels_and_returns_snow_once() {
        for unavailable in [true, false] {
            let (mut eggs, cleaner, mut field, mut input) = roll();
            if unavailable {
                input.pet.as_mut().unwrap().available = false;
            } else {
                input.pet = None;
            }
            assert!(eggs.tick(0.05, Season::Winter, input, &mut field).is_none());
            assert!((cleaner.material + field.total() - 4000.0).abs() < 0.01);
            let before = field.total();
            eggs.tick(0.05, Season::Winter, input, &mut field);
            assert_eq!(field.total(), before);
            assert_eq!(eggs.active(), None);
        }
    }

    #[test]
    fn a_low_window_ledge_never_borrows_snow_or_starts_a_surprise() {
        for above_floor in [1.0, 12.0, 24.0] {
            for seed in 0..100 {
                let mut eggs = EasterEggs::new(seed);
                let mut cleaner = Cleaner::new(0.0);
                cleaner.active = true;
                cleaner.material = 4000.0;
                let mut input = input();
                let pet = input.pet.as_mut().unwrap();
                pet.y -= above_floor;
                pet.on_ledge = true;
                assert!(eggs
                    .encounter(
                        Season::Winter,
                        input.pet,
                        input.width,
                        input.floor,
                        &mut cleaner,
                        330.0
                    )
                    .is_none());
                assert_eq!(cleaner.material, 4000.0);
                let mut field = Field::default();
                field.resize(input.width, input.floor);
                eggs.wait = 0.0;
                assert!(eggs.tick(0.05, Season::Autumn, input, &mut field).is_none());
                assert_eq!(eggs.active(), None);
            }
        }
    }

    #[test]
    fn a_pass_only_rolls_the_dice_once_and_never_takes_held_pets() {
        let mut eggs = EasterEggs::new(42);
        let mut cleaner = Cleaner::new(0.0);
        cleaner.active = true;
        cleaner.material = 10_000.0;
        let mut input = input();
        input.pet.as_mut().unwrap().available = false;
        assert!(eggs
            .encounter(
                Season::Winter,
                input.pet,
                input.width,
                input.floor,
                &mut cleaner,
                330.0
            )
            .is_none());
        input.pet.as_mut().unwrap().available = true;
        let rng = eggs.rng;
        for _ in 0..100 {
            assert!(eggs
                .encounter(
                    Season::Winter,
                    input.pet,
                    input.width,
                    input.floor,
                    &mut cleaner,
                    330.0
                )
                .is_none());
        }
        assert_eq!(eggs.rng, rng);
        assert_eq!(cleaner.material, 10_000.0);
    }

    #[test]
    fn surprises_are_minutes_apart_and_stop_for_busy_or_raised_pets() {
        let mut eggs = EasterEggs::new(1);
        let mut field = Field::default();
        let mut input = input();
        field.resize(input.width, input.floor);
        for _ in 0..5900 {
            assert!(eggs.tick(0.05, Season::Autumn, input, &mut field).is_none());
        }
        assert_eq!(eggs.active(), None);
        input.pet.as_mut().unwrap().available = false;
        let wait = eggs.wait;
        for _ in 0..20_000 {
            eggs.tick(0.05, Season::Autumn, input, &mut field);
        }
        assert_eq!(eggs.wait, wait);
        input.pet.as_mut().unwrap().available = true;
        input.pet.as_mut().unwrap().y -= 100.0;
        eggs.wait = 0.0;
        assert!(eggs.tick(0.05, Season::Autumn, input, &mut field).is_none());
        input.pet.as_mut().unwrap().y = input.floor;
        assert!(eggs.tick(0.05, Season::Autumn, input, &mut field).is_some());
        let kind = eggs.active().unwrap();
        assert_ne!(kind, Kind::SnowRoll);
        eggs.cancel(&mut field);
        assert!(eggs.wait >= 600.0);
    }
}

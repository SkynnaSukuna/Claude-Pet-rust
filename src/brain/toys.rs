//! The things around the pet: a ball, food, gifts, a flower he plants, a
//! butterfly, shooting stars and fireworks. Each is a prop the shell draws
//! in its own tiny window.

use super::acts::{self, Act};
use super::{friend, Air, Brain, Gait, Goal, State, GRAVITY, PHYSICS_STEP};
use crate::sprites::{
    self, Bubble, Glyph, Prop, PropKind, FIREWORK_STAGES, MAX_PROPS, PAD_TOP, PAD_X,
};
use crate::sprites::{PROP_SIZE, WIDTH};

/// What moves a prop; `Prop` itself holds only what the shell draws.
#[derive(Clone, Copy, Default)]
pub(super) struct PropSim {
    pub vx: f32,
    pub vy: f32,
    pub age: f32,
    /// Seconds it stays; what that counts from depends on the kind.
    pub life: f32,
    /// Lying still on the floor.
    pub rest: bool,
    /// A timer of the kind's own: a firework's climb, a butterfly's next turn.
    pub timer: f32,
    /// Where a butterfly is heading.
    pub to_x: f32,
    pub to_y: f32,
    /// Which colour.
    pub variant: u8,
    /// What a bird or a cat is up to.
    pub phase: u8,
    /// Seconds left of a small thing it does where it is (a bird's peck).
    pub busy: f32,
}

impl Brain {
    pub(super) fn prop_size(&self) -> f32 {
        PROP_SIZE as f32 * self.unit
    }

    /// Logical footprint of an item. Only the separately rendered Christmas
    /// scenery is larger; ordinary toys keep their original 8-pixel boxes.
    pub(super) fn prop_dimensions(&self, kind: PropKind) -> (f32, f32) {
        crate::sprites::christmas_prop_size(kind)
            .map(|(width, height)| (width as f32 * self.unit, height as f32 * self.unit))
            .unwrap_or_else(|| (self.prop_size(), self.prop_size()))
    }

    /// Where a prop lies on the floor. Ordinary toys use their original size.
    fn prop_floor(&self) -> f32 {
        self.bounds.floor - self.prop_size()
    }

    fn prop_right(&self) -> f32 {
        self.bounds.left.max(self.bounds.right - self.prop_size())
    }

    pub(super) fn find(&self, kind: PropKind) -> Option<usize> {
        self.props[..self.prop_count]
            .iter()
            .position(|prop| prop.kind == kind)
    }

    /// Put a prop on the screen. When all places are taken a toy pushes out
    /// something that only passes by; anything else gives up.
    pub(super) fn add_prop(
        &mut self,
        kind: PropKind,
        x: f32,
        y: f32,
        sim: PropSim,
    ) -> Option<usize> {
        let ordinary_count = self.props[..self.prop_count]
            .iter()
            .filter(|prop| !prop.kind.is_christmas())
            .count();
        if !kind.is_christmas() && ordinary_count >= 4 {
            // Keep the original four-toy budget even though the backing array
            // now also reserves room for four permanent Christmas props.
            let passing: &[PropKind] = match kind {
                PropKind::Ball | PropKind::Cookie | PropKind::Gift => &[
                    PropKind::Firework,
                    PropKind::Star,
                    PropKind::Butterfly,
                    PropKind::Bird,
                    PropKind::Cat,
                    PropKind::Flower,
                ],
                PropKind::Flower => &[
                    PropKind::Firework,
                    PropKind::Star,
                    PropKind::Butterfly,
                    PropKind::Bird,
                ],
                _ => &[],
            };
            let victim = passing
                .iter()
                .find_map(|&passing_kind| self.find(passing_kind))?;
            self.remove_prop(victim);
        }
        if self.prop_count == MAX_PROPS {
            let passing: &[PropKind] = match kind {
                PropKind::Ball | PropKind::Cookie | PropKind::Gift => &[
                    PropKind::Firework,
                    PropKind::Star,
                    PropKind::Butterfly,
                    PropKind::Bird,
                    PropKind::Cat,
                    PropKind::Flower,
                ],
                PropKind::Flower => &[
                    PropKind::Firework,
                    PropKind::Star,
                    PropKind::Butterfly,
                    PropKind::Bird,
                ],
                _ => &[],
            };
            let victim = passing.iter().find_map(|&kind| self.find(kind))?;
            self.remove_prop(victim);
        }
        let index = self.prop_count;
        let (prop_width, prop_height) = self.prop_dimensions(kind);
        let right = self.bounds.left.max(self.bounds.right - prop_width);
        let floor = self.bounds.top.max(self.bounds.floor - prop_height);
        let x = x.max(self.bounds.left).min(right);
        let y = y.max(self.bounds.top).min(floor);
        self.props[index] = Prop {
            kind,
            frame: 0,
            x,
            y,
        };
        self.sims[index] = sim;
        self.prop_count += 1;
        Some(index)
    }

    pub(super) fn remove_prop(&mut self, index: usize) {
        self.prop_count -= 1;
        self.props[index] = self.props[self.prop_count];
        self.sims[index] = self.sims[self.prop_count];
    }

    pub(super) fn keep_props_inside(&mut self) {
        let (left, top) = (self.bounds.left, self.bounds.top);
        let (right_edge, floor_edge) = (self.bounds.right, self.bounds.floor);
        for index in 0..self.prop_count {
            let (width, height) = self.prop_dimensions(self.props[index].kind);
            let prop = &mut self.props[index];
            prop.x = prop.x.max(left).min(left.max(right_edge - width));
            let floor = top.max(floor_edge - height);
            prop.y = prop.y.max(top).min(floor);
            if self.sims[index].rest
                && matches!(
                    prop.kind,
                    PropKind::Ball | PropKind::Cookie | PropKind::Gift
                )
                && prop.y < floor
            {
                self.sims[index].rest = false;
            }
        }
    }

    /// Is this prop moving fast enough to need a full-speed tick?
    pub(super) fn prop_moves(&self, index: usize) -> bool {
        match self.props[index].kind {
            PropKind::Ball | PropKind::Cookie | PropKind::Gift => !self.sims[index].rest,
            PropKind::Flower => false,
            PropKind::Butterfly | PropKind::Star | PropKind::Firework => true,
            PropKind::Bird => matches!(self.sims[index].phase, friend::ARRIVING | friend::LEAVING),
            PropKind::Cat => matches!(
                self.sims[index].phase,
                friend::CAT_WALKING | friend::CAT_LEAVING
            ),
            PropKind::ChristmasTree
            | PropKind::ChristmasPresents
            | PropKind::Snowman
            | PropKind::CandyCane
            | PropKind::ChristmasBell
            | PropKind::ChristmasCandle
            | PropKind::ChristmasStocking
            | PropKind::GingerbreadMan
            | PropKind::SnowGlobe
            | PropKind::ChristmasSleigh => false,
        }
    }

    // ---- handing him things ----

    /// Where a new toy appears: at the mouse, or near him if there is none.
    fn toy_spot(&mut self, nearest: f32, farthest: f32, height: f32) -> (f32, f32) {
        let half = self.prop_size() / 2.0;
        match self.cursor {
            Some((x, y)) => (x - half, y - half),
            None => {
                let away =
                    f32::from(self.rng.side()) * self.rng.range(nearest, farthest) * self.width;
                (
                    self.x + self.width / 2.0 + away - half,
                    self.prop_floor() - height * self.height,
                )
            }
        }
    }

    pub(super) fn throw_ball(&mut self) -> bool {
        let (x, y) = self.toy_spot(0.5, 2.0, 3.0);
        let sim = PropSim {
            vx: f32::from(self.rng.side()) * self.rng.range(150.0, 420.0) * self.k,
            vy: -self.rng.range(100.0, 400.0) * self.k,
            ..PropSim::default()
        };
        if let Some(old) = self.find(PropKind::Ball) {
            self.remove_prop(old);
        }
        if self.add_prop(PropKind::Ball, x, y, sim).is_none() {
            return false;
        }
        self.ball_interest = self.rng.range(18.0, 28.0);
        self.care(0.05);
        self.call_to_toys();
        true
    }

    pub(super) fn drop_cookie(&mut self) -> bool {
        if let Some(index) = self.find(PropKind::Cookie) {
            self.sims[index].life = 60.0;
        } else {
            let (x, y) = self.toy_spot(1.5, 4.0, 3.0);
            let sim = PropSim {
                life: 60.0,
                ..PropSim::default()
            };
            if self.add_prop(PropKind::Cookie, x, y, sim).is_none() {
                return false;
            }
        }
        self.call_to_toys();
        true
    }

    pub(super) fn drop_gift(&mut self) -> bool {
        if let Some(index) = self.find(PropKind::Gift) {
            self.sims[index].life = 90.0;
        } else {
            let (x, y) = self.toy_spot(2.0, 5.0, 7.0);
            let sim = PropSim {
                life: 90.0,
                ..PropSim::default()
            };
            if self.add_prop(PropKind::Gift, x, y, sim).is_none() {
                return false;
            }
        }
        self.call_to_toys();
        true
    }

    pub(super) fn release_butterfly(&mut self) -> bool {
        if self.find(PropKind::Butterfly).is_some() {
            return true;
        }
        let x = if self.rng.side() < 0 {
            self.bounds.left
        } else {
            self.prop_right()
        };
        let sim = PropSim {
            life: self.rng.range(9.0, 14.0),
            variant: self.rng.below(2) as u8,
            ..PropSim::default()
        };
        self.add_prop(PropKind::Butterfly, x, self.y - 1.5 * self.height, sim)
            .is_some()
    }

    /// A new toy is here: unless his hands are full, go and see.
    fn call_to_toys(&mut self) {
        if matches!(self.state, State::Held | State::Fall) || self.wall != 0 {
            return;
        }
        match self.act {
            Some(Act::Sleep | Act::Nap) => self.begin(Act::Wake),
            Some(Act::Crouch | Act::Eat | Act::Open | Act::Kick) => {}
            _ => {
                self.queue = [None; 3];
                self.idle(0.1, 0.3);
            }
        }
    }

    // ---- going to them ----

    /// Food first, then gifts, then the ball while it still amuses him.
    pub(super) fn seek_toys(&mut self) -> bool {
        if self.find(PropKind::Cookie).is_some() {
            return self.go_to(PropKind::Cookie, Goal::Cookie);
        }
        if self.find(PropKind::Gift).is_some() {
            return self.go_to(PropKind::Gift, Goal::Gift);
        }
        if self.ball_interest > 0.0 && self.find(PropKind::Ball).is_some() {
            return self.go_to(PropKind::Ball, Goal::Ball);
        }
        false
    }

    fn go_to(&mut self, kind: PropKind, goal: Goal) -> bool {
        if self.support.is_some() {
            // Toys lie on the floor, so first he gets down.
            let towards_right = self
                .find(kind)
                .is_some_and(|index| self.props[index].x >= self.x);
            self.hop_down(if towards_right { 1 } else { -1 });
            return true;
        }
        self.state = State::Walk;
        self.act = None;
        self.gait = Gait::Run;
        self.goal = goal;
        self.target_x = None;
        self.paused = false;
        self.state_left = 10.0;
        self.steer();
        if self.state == State::Walk && self.target_x.is_some_and(|x| (x - self.x).abs() < 1.0) {
            self.arrive();
        }
        true
    }

    /// Keep a walk pointed at what it is after.
    pub(super) fn steer(&mut self) {
        match self.goal {
            Goal::Cookie | Goal::Gift => {
                let kind = if self.goal == Goal::Cookie {
                    PropKind::Cookie
                } else {
                    PropKind::Gift
                };
                let Some(index) = self.find(kind) else {
                    self.idle(0.3, 1.0);
                    return;
                };
                // He stops beside it, on the side he comes from.
                let size = self.prop_size();
                let prop_x = self.props[index].x;
                let from_left = self.x + self.width / 2.0 <= prop_x + size / 2.0;
                let beside = if from_left {
                    prop_x - self.width + 2.0 * self.unit
                } else {
                    prop_x + size - 2.0 * self.unit
                };
                let (low, high) = self.lane();
                let target = beside.max(low).min(high);
                if self.target_x != Some(target) {
                    self.target_x = Some(target);
                    self.facing = if target >= self.x { 1 } else { -1 };
                }
            }
            Goal::Christmas(kind) => self.steer_christmas(kind),
            Goal::Ball => self.play_ball(),
            Goal::Pounce => self.keep_stalking(),
            _ => {}
        }
        if self.state == State::Walk && self.gait == Gait::Follow {
            self.follow_cursor();
        }
    }

    /// Chasing the ball: run under it, kick it when it is low, jump to head
    /// it when it comes down.
    fn play_ball(&mut self) {
        let Some(index) = self.find(PropKind::Ball) else {
            self.idle(0.3, 1.0);
            return;
        };
        if self.ball_interest <= 0.0 {
            self.idle(0.5, 1.5);
            return;
        }
        let size = self.prop_size();
        let ball = self.props[index];
        let gap = ball.x + size / 2.0 - (self.x + self.width / 2.0);
        self.facing = if gap >= 0.0 { 1 } else { -1 };
        let low = ball.y + size >= self.bounds.floor - self.height * 0.8;
        if low && gap.abs() < self.width * 0.55 {
            self.begin(Act::Kick);
            return;
        }
        let above = self.y - (ball.y + size);
        let coming_down = self.sims[index].vy > 0.0;
        let in_reach = above > self.height * 0.3 && above < self.height * 1.6;
        if coming_down && in_reach && gap.abs() < self.width * 0.35 {
            self.pending = Air::Jump;
            self.facing = 0;
            self.launch();
        } else if gap.abs() < self.width * 0.25 {
            self.paused = true;
        }
    }

    /// The kick itself: away from him, or back over his head by a wall.
    pub(super) fn kick_ball(&mut self) {
        let Some(index) = self.find(PropKind::Ball) else {
            return;
        };
        let size = self.prop_size();
        let ball = self.props[index];
        let side: i8 = if ball.x + size / 2.0 >= self.x + self.width / 2.0 {
            1
        } else {
            -1
        };
        let room = if side > 0 {
            self.bounds.right - (ball.x + size)
        } else {
            ball.x - self.bounds.left
        };
        let lob = room < 2.0 * self.width;
        let (along, up) = if lob {
            (-self.rng.range(200.0, 380.0), self.rng.range(700.0, 900.0))
        } else {
            (self.rng.range(380.0, 620.0), self.rng.range(450.0, 760.0))
        };
        self.facing = side;
        let sim = &mut self.sims[index];
        sim.vx = f32::from(side) * along * self.k;
        sim.vy = -up * self.k;
        sim.rest = false;
        self.care(0.03);
    }

    pub(super) fn face_prop(&mut self, kind: PropKind) {
        if let Some(index) = self.find(kind) {
            let centre = self.props[index].x + self.prop_size() / 2.0;
            self.facing = if centre >= self.x + self.width / 2.0 {
                1
            } else {
                -1
            };
        }
    }

    /// At a prop: use it if it has landed, else wait for it.
    pub(super) fn reach_prop(&mut self, kind: PropKind, act: Act) {
        match self.find(kind) {
            Some(index) if self.sims[index].rest => self.begin(act),
            Some(_) => self.begin(Act::Await),
            None => self.idle(0.3, 1.0),
        }
    }

    // ---- using them ----

    /// The column of the canvas just past his box on the side he faces.
    fn front_column(&self) -> f32 {
        if self.facing >= 0 {
            (PAD_X + WIDTH) as f32
        } else {
            PAD_X as f32 - 1.0
        }
    }

    /// Eating: the cookie shrinks bite by bite, crumbs fly, then "yum".
    pub(super) fn munch(&mut self, dt: f32) {
        let Some(index) = self.find(PropKind::Cookie) else {
            if self.act_t < acts::EAT_TIME {
                self.state_left = 0.0;
            }
            return;
        };
        let bites = (self.act_t / (acts::EAT_TIME / 4.0)) as u8;
        self.props[index].frame = self.props[index].frame.max(bites.min(3));
        if self.every(0.2, dt, true) {
            let (vx, vy) = (self.rng.range(-5.0, 5.0), -self.rng.range(4.0, 12.0));
            let crumb = Glyph::Bit(sprites::TAN);
            self.spawn_low(
                crumb,
                self.front_column(),
                PAD_TOP as f32 + 6.0,
                vx,
                vy,
                50.0,
                0.5,
            );
        }
        if self.passed(acts::EAT_TIME, dt) {
            self.remove_prop(index);
            self.say(Bubble::Yum, 1.1);
            self.care(0.2);
        }
    }

    /// Opening a gift: it wobbles, then the lid is off in a burst of confetti.
    pub(super) fn unwrap_gift(&mut self, dt: f32) {
        let Some(index) = self.find(PropKind::Gift) else {
            self.state_left = 0.0;
            return;
        };
        if self.act_t < acts::OPEN_AT {
            self.props[index].frame = (self.act_t / 0.2) as u8 % 2;
        }
        if self.passed(acts::OPEN_AT, dt) {
            self.props[index].frame = 2;
            self.confetti(self.front_column(), PAD_TOP as f32 + 3.0, 9);
            self.care(0.2);
        }
    }

    /// The gift is open: put it away and be happy about it.
    pub(super) fn enjoy_gift(&mut self) {
        if let Some(index) = self.find(PropKind::Gift) {
            self.remove_prop(index);
        }
        match self.rng.below(7) {
            0 => self.begin(Act::Love),
            1 => self.begin(Act::Jacks),
            2 => {
                self.pending = Air::Flip;
                self.begin(Act::Crouch);
            }
            3 => self.begin(Act::Spin),
            4 => self.begin(Act::Cartwheel),
            5 => self.begin(Act::Juggle),
            _ => self.begin(Act::Skip),
        }
        self.say(Bubble::Heart, 1.5);
    }

    pub(super) fn plant_flower(&mut self) {
        let x = if self.facing >= 0 {
            self.x + self.width - self.unit
        } else {
            self.x - self.prop_size() + self.unit
        };
        let sim = PropSim {
            life: self.rng.range(50.0, 110.0),
            rest: true,
            ..PropSim::default()
        };
        self.add_prop(PropKind::Flower, x, self.prop_floor(), sim);
    }

    /// A shooting star across the sky above him.
    pub(super) fn shoot_star(&mut self) {
        let side = f32::from(self.rng.side());
        let x = self.x + self.width / 2.0 - side * self.rng.range(3.0, 6.0) * self.width;
        let y = self.y - self.rng.range(3.5, 6.0) * self.height;
        let sim = PropSim {
            vx: side * 520.0 * self.k,
            vy: 190.0 * self.k,
            life: 0.9,
            ..PropSim::default()
        };
        self.add_prop(PropKind::Star, x, y, sim);
    }

    /// A rocket from this spot (the middle of its window) that climbs for
    /// about `climb` seconds and bursts.
    pub(super) fn launch_firework(&mut self, x: f32, y: f32, climb: f32) {
        let half = self.prop_size() / 2.0;
        let sim = PropSim {
            vy: -self.rng.range(600.0, 820.0) * self.k,
            timer: climb * self.rng.range(0.8, 1.2),
            variant: self.rng.below(4) as u8,
            ..PropSim::default()
        };
        self.add_prop(PropKind::Firework, x - half, y - half, sim);
    }

    /// Watching a butterfly, and jumping at it when it comes close.
    pub(super) fn watch_butterfly(&mut self, dt: f32) {
        let Some((gap, above)) = self.butterfly_offset() else {
            self.state_left = 0.0;
            return;
        };
        if gap.abs() > 8.0 * self.width {
            self.state_left = 0.0;
            return;
        }
        let close = gap.abs() < 0.8 * self.width;
        let in_reach = above > 0.2 * self.height && above < 2.2 * self.height;
        if self.act_t > 0.8 && close && in_reach && self.rng.chance(dt * 1.5) {
            let rise = (above + 0.3 * self.height).min(2.0 * self.height) / self.k;
            self.pending = Air::Reach;
            self.pending_vy = -(2.0 * GRAVITY * rise).sqrt();
            self.facing = 0;
            self.cool_watch = 1.0;
            self.begin(Act::Crouch);
        }
    }

    // ---- moving them ----

    pub(super) fn tick_props(&mut self, dt: f32) {
        if self.ball_interest > 0.0 {
            self.ball_interest -= dt;
            if self.ball_interest <= 0.0 {
                if let Some(index) = self.find(PropKind::Ball) {
                    self.sims[index].life = self.rng.range(6.0, 10.0);
                }
            }
        }
        let mut index = 0;
        while index < self.prop_count {
            if self.tick_prop(index, dt) {
                index += 1;
            } else {
                self.remove_prop(index);
            }
        }
    }

    /// Move one prop; false when it is gone.
    fn tick_prop(&mut self, index: usize, dt: f32) -> bool {
        let mut prop = self.props[index];
        let mut sim = self.sims[index];
        let size = self.prop_size();
        let (prop_width, prop_height) = self.prop_dimensions(prop.kind);
        let (left, right) = (
            self.bounds.left,
            self.bounds.left.max(self.bounds.right - prop_width),
        );
        let (top, floor) = (
            self.bounds.top,
            self.bounds.top.max(self.bounds.floor - prop_height),
        );
        let pull = GRAVITY * self.k;
        sim.age += dt;

        let keep = match prop.kind {
            PropKind::Ball => {
                let steps = (dt / PHYSICS_STEP).ceil().max(1.0);
                for _ in 0..steps as u32 {
                    self.ball_step(&mut prop, &mut sim, dt / steps);
                }
                prop.frame = (prop.x / (1.5 * self.unit)).rem_euclid(4.0) as u8;
                if self.ball_interest <= 0.0 {
                    sim.life -= dt;
                }
                self.ball_interest > 0.0 || sim.life > 0.0
            }
            PropKind::Cookie | PropKind::Gift => {
                if !sim.rest {
                    sim.vy += pull * dt;
                    prop.y += sim.vy * dt;
                    if prop.y >= floor {
                        sim.rest = true;
                        sim.vy = 0.0;
                    }
                }
                let in_use = matches!(self.act, Some(Act::Eat | Act::Open | Act::Await));
                if !in_use {
                    sim.life -= dt;
                }
                sim.life > 0.0
            }
            PropKind::Flower => {
                prop.frame = if sim.age < 1.2 {
                    0
                } else if sim.age < 2.6 {
                    1
                } else if sim.age < 4.2 {
                    2
                } else if sim.age < sim.life - 5.0 {
                    3
                } else {
                    4
                };
                prop.y = floor;
                sim.age < sim.life
            }
            PropKind::Butterfly => {
                let leaving = sim.age > sim.life;
                sim.timer -= dt;
                if leaving {
                    sim.to_x = prop.x + if sim.vx >= 0.0 { 3.0 } else { -3.0 } * self.width;
                    sim.to_y = top - size;
                } else if sim.timer <= 0.0 {
                    // Another spot to flutter to, somewhere around his head.
                    sim.timer = self.rng.range(0.8, 1.6);
                    sim.to_x = self.x + self.width / 2.0 + self.rng.range(-3.0, 3.0) * self.width;
                    sim.to_y = self.y - self.rng.range(0.3, 2.2) * self.height;
                }
                let (dx, dy) = (sim.to_x - prop.x, sim.to_y - prop.y);
                let far = dx.hypot(dy).max(1.0);
                let speed = 130.0 * self.k;
                let turn = (3.0 * dt).min(1.0);
                sim.vx += (dx / far * speed - sim.vx) * turn;
                sim.vy += (dy / far * speed - sim.vy) * turn;
                // He jumps at it; it darts up out of reach.
                let (gap, above) = (
                    prop.x + size / 2.0 - (self.x + self.width / 2.0),
                    self.y - prop.y,
                );
                let jumped_at = self.state == State::Fall && self.air == Air::Reach;
                if jumped_at && gap.abs() < self.width && above < 1.5 * self.height {
                    sim.vy = -260.0 * self.k;
                }
                prop.x += sim.vx * dt;
                prop.y += (sim.vy + (sim.age * 11.0).sin() * 25.0 * self.k) * dt;
                prop.frame = (sim.age / 0.12) as u8 % 2 + 2 * sim.variant;
                !(leaving && (prop.y <= top + 1.0 || sim.age > sim.life + 6.0))
            }
            PropKind::Star => {
                prop.x += sim.vx * dt;
                prop.y += sim.vy * dt;
                prop.frame = (sim.age / 0.1) as u8 % 2;
                sim.age < sim.life && prop.x > left && prop.x < right && prop.y < floor
            }
            PropKind::Firework => {
                let stage = if sim.age < sim.timer {
                    prop.y += sim.vy * dt;
                    0
                } else {
                    prop.y += 20.0 * self.k * dt;
                    1 + ((sim.age - sim.timer) / 0.16) as u8
                };
                prop.frame = stage.min(FIREWORK_STAGES - 1) + FIREWORK_STAGES * sim.variant;
                stage < FIREWORK_STAGES
            }
            PropKind::ChristmasTree
            | PropKind::ChristmasPresents
            | PropKind::Snowman
            | PropKind::CandyCane
            | PropKind::ChristmasBell
            | PropKind::ChristmasCandle
            | PropKind::ChristmasStocking
            | PropKind::GingerbreadMan
            | PropKind::SnowGlobe
            | PropKind::ChristmasSleigh => false,
            PropKind::Bird => self.tick_bird(&mut prop, &mut sim, dt),
            PropKind::Cat => self.tick_cat(&mut prop, &mut sim, dt),
        };
        prop.x = prop.x.max(left).min(right);
        prop.y = prop.y.max(top).min(floor);
        self.props[index] = prop;
        self.sims[index] = sim;
        keep
    }

    /// One step of the ball: gravity, walls, floor, and his head.
    fn ball_step(&mut self, prop: &mut Prop, sim: &mut PropSim, dt: f32) {
        if sim.rest {
            return;
        }
        let size = self.prop_size();
        let (left, right) = (self.bounds.left, self.prop_right());
        let floor = self.prop_floor();
        sim.vy += GRAVITY * self.k * dt;
        prop.x += sim.vx * dt;
        prop.y += sim.vy * dt;
        if prop.x < left {
            prop.x = left;
            sim.vx = sim.vx.abs() * 0.75;
        } else if prop.x > right {
            prop.x = right;
            sim.vx = -sim.vx.abs() * 0.75;
        }
        if prop.y < self.bounds.top {
            prop.y = self.bounds.top;
            sim.vy = sim.vy.abs() * 0.5;
        }

        // Coming down on his head it bounces off again.
        let middle = prop.x + size / 2.0;
        let bottom = prop.y + size;
        let over_him = middle > self.x - 0.1 * self.width && middle < self.x + 1.1 * self.width;
        let at_head = bottom >= self.y && bottom <= self.y + 0.5 * self.height;
        if sim.vy > 0.0 && over_him && at_head {
            prop.y = self.y - size;
            sim.vy = -self.rng.range(520.0, 760.0) * self.k;
            let off_centre = (middle - (self.x + self.width / 2.0)) / self.width;
            sim.vx = (off_centre * 500.0 + self.rng.range(-60.0, 60.0)) * self.k + self.vx * 0.3;
            if !matches!(self.state, State::Held | State::Fall) && self.wall == 0 {
                self.land_left = self.land_left.max(0.1);
            }
            self.spawn(
                Glyph::Star,
                PAD_X as f32 + 6.5,
                PAD_TOP as f32 - 3.0,
                0.0,
                -4.0,
                0.4,
            );
            if self.ball_interest > 0.0 {
                self.care(0.02);
            }
        }

        if prop.y >= floor {
            prop.y = floor;
            if sim.vy > 160.0 * self.k {
                sim.vy = -sim.vy * 0.62;
                sim.vx *= 0.85;
            } else {
                sim.vy = 0.0;
                sim.vx *= (1.0 - 2.5 * dt).max(0.0);
                if sim.vx.abs() < 8.0 * self.k {
                    sim.vx = 0.0;
                    sim.rest = true;
                }
            }
        }
    }
}

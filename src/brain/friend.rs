//! His visitors. A small bird drops by: it lands near him or on his head,
//! hops and pecks about, rides along if he walks, and flies off again. A cat
//! wanders in along the floor, sits by him to be stroked, curls up beside
//! him when he sleeps, and slips out past the edge of the screen.

use super::acts::Act;
use super::toys::PropSim;
use super::{Brain, Gait, Goal, State};
use crate::sprites::{self, Prop, PropKind, BIRD_POSES, CAT_POSES, HAT_ROWS};

pub(super) const ARRIVING: u8 = 0;
pub(super) const ON_GROUND: u8 = 1;
pub(super) const ON_HEAD: u8 = 2;
pub(super) const LEAVING: u8 = 3;

pub(super) const CAT_WALKING: u8 = 0;
const CAT_SITTING: u8 = 1;
const CAT_ASLEEP: u8 = 2;
pub(super) const CAT_LEAVING: u8 = 3;

const FLY_SPEED: f32 = 300.0;
const PECK_TIME: f32 = 0.25;
/// The share of its visit a bird spends on the ground before moving on.
const GROUND_SHARE: f32 = 0.4;

impl Brain {
    pub(super) fn call_bird(&mut self) -> bool {
        if self.find(PropKind::Bird).is_some() {
            return true;
        }
        let from_left = self.rng.side() < 0;
        let x = if from_left {
            self.bounds.left
        } else {
            self.bounds.right
        };
        let y = self.y - self.rng.range(2.0, 4.0) * self.height;
        let beside = f32::from(self.rng.side()) * self.rng.range(1.2, 2.5) * self.width;
        let sim = PropSim {
            vx: if from_left { 1.0 } else { -1.0 },
            life: self.rng.range(14.0, 24.0),
            // Whether it makes straight for his head.
            rest: self.rng.chance(0.5),
            to_x: self.x + self.width / 2.0 + beside,
            variant: self.rng.below(3) as u8,
            ..PropSim::default()
        };
        self.add_prop(PropKind::Bird, x, y, sim).is_some()
    }

    pub(super) fn bird_on_head(&self) -> bool {
        self.find(PropKind::Bird)
            .is_some_and(|index| self.sims[index].phase == ON_HEAD)
    }

    /// Is the bird on his head pecking at it right now?
    pub(super) fn pecked(&self) -> bool {
        self.find(PropKind::Bird)
            .is_some_and(|index| self.sims[index].phase == ON_HEAD && self.sims[index].busy > 0.0)
    }

    /// Where a bird's window goes when it sits on top of his head (or his
    /// hat, or the band of his headphones).
    fn head_perch(&self) -> (f32, f32) {
        let view = &self.view;
        let (wear_rows, wear_cols) = if self.wears_hat() {
            (HAT_ROWS as f32, 2.0)
        } else if self.music {
            (2.0, 0.0)
        } else {
            (0.0, 0.0)
        };
        let rows = sprites::head_top(view.pose) as f32 + f32::from(view.dy) - wear_rows;
        let cols = f32::from(view.dx) + wear_cols;
        let (x, y) = self.position();
        let size = self.prop_size();
        (
            x + self.width / 2.0 - size / 2.0 + cols * self.unit,
            y + rows * self.unit - size,
        )
    }

    /// Too wild a ride for a bird: in the air, in a hand, on a wall, turned over.
    fn shakes_birds_off(&self) -> bool {
        matches!(self.state, State::Held | State::Fall)
            || self.wall != 0
            || self.view.tilt != 0
            || self.view.flip
    }

    /// Move the bird; false when it is gone.
    pub(super) fn tick_bird(&mut self, prop: &mut Prop, sim: &mut PropSim, dt: f32) -> bool {
        let size = self.prop_size();
        let wild = self.shakes_birds_off();
        sim.timer -= dt;
        sim.busy = (sim.busy - dt).max(0.0);
        let mut pose = 2;
        match sim.phase {
            ARRIVING | LEAVING => {
                let leaving = sim.phase == LEAVING;
                if !leaving && sim.rest && wild {
                    // Nowhere to sit up there: the floor below will do.
                    sim.rest = false;
                    sim.to_x = prop.x;
                }
                let (to_x, to_y) = if leaving {
                    (sim.to_x, self.bounds.top - size)
                } else if sim.rest {
                    self.head_perch()
                } else {
                    (
                        sim.to_x.max(self.bounds.left).min(self.bounds.right - size),
                        self.bounds.floor - size,
                    )
                };
                let (dx, dy) = (to_x - prop.x, to_y - prop.y);
                let far = dx.hypot(dy);
                let step = FLY_SPEED * self.k * dt;
                if dx.abs() > self.unit {
                    sim.vx = dx.signum();
                }
                if !leaving && far <= step {
                    (prop.x, prop.y) = (to_x, to_y);
                    sim.phase = if sim.rest { ON_HEAD } else { ON_GROUND };
                    sim.age = 0.0;
                    sim.timer = self.rng.range(0.5, 1.2);
                    self.bird_landed(sim.phase == ON_HEAD, prop.x);
                } else {
                    prop.x += dx / far.max(1.0) * step;
                    prop.y += dy / far.max(1.0) * step;
                    pose = (sim.age / 0.12) as u8 % 2;
                }
                if leaving && (prop.y <= self.bounds.top + 1.0 || sim.age > 8.0) {
                    return false;
                }
            }
            ON_GROUND => {
                prop.y = self.bounds.floor - size;
                let gap = prop.x + size / 2.0 - (self.x + self.width / 2.0);
                let charged = self.state == State::Walk && self.gait == Gait::Run;
                if sim.timer <= 0.0 {
                    sim.timer = self.rng.range(0.5, 1.4);
                    if self.rng.chance(0.5) {
                        sim.vx = f32::from(self.rng.side());
                        prop.x += sim.vx * 4.0 * self.unit;
                    } else {
                        sim.busy = PECK_TIME;
                    }
                }
                let cat_near = self
                    .find(PropKind::Cat)
                    .is_some_and(|cat| (self.props[cat].x - prop.x).abs() < 2.0 * self.width);
                if (charged && gap.abs() < 1.5 * self.width) || cat_near {
                    self.bird_leaves(prop, sim);
                } else if sim.age > sim.life * GROUND_SHARE {
                    // Up onto his head if he keeps still, else away.
                    let still = self.state == State::Idle || self.act.is_some_and(Act::is_restful);
                    if still && !wild && self.rng.chance(0.6) {
                        sim.phase = ARRIVING;
                        sim.rest = true;
                    } else {
                        self.bird_leaves(prop, sim);
                    }
                }
            }
            _ => {
                (prop.x, prop.y) = self.head_perch();
                if sim.timer <= 0.0 {
                    sim.timer = self.rng.range(1.5, 4.0);
                    if self.rng.chance(0.5) {
                        sim.busy = PECK_TIME;
                    } else {
                        sim.vx = -sim.vx;
                    }
                }
                if wild || sim.age > sim.life * (1.0 - GROUND_SHARE) {
                    self.bird_leaves(prop, sim);
                }
            }
        }
        if sim.busy > 0.0 {
            pose = 3;
        }
        prop.frame =
            pose + if sim.vx < 0.0 { BIRD_POSES } else { 0 } + 2 * BIRD_POSES * sim.variant;
        true
    }

    fn bird_leaves(&mut self, prop: &Prop, sim: &mut PropSim) {
        sim.phase = LEAVING;
        sim.age = 0.0;
        sim.busy = 0.0;
        if sim.vx == 0.0 {
            sim.vx = 1.0;
        }
        sim.to_x = prop.x + sim.vx.signum() * 4.0 * self.width;
    }

    /// The bird has come down: he says hello to it, or holds still under it.
    fn bird_landed(&mut self, on_head: bool, bird_x: f32) {
        let free =
            self.state == State::Idle || (self.state == State::Walk && self.goal == Goal::None);
        if !free || self.music {
            return;
        }
        if on_head {
            self.begin(Act::Perch);
        } else {
            self.facing = if bird_x >= self.x { 1 } else { -1 };
            self.begin(Act::Greet);
        }
    }

    // ---- the cat ----

    pub(super) fn call_cat(&mut self) -> bool {
        if self.find(PropKind::Cat).is_some() {
            return true;
        }
        let from_left = self.rng.side() < 0;
        let x = if from_left {
            self.bounds.left
        } else {
            self.bounds.right
        };
        let sim = PropSim {
            vx: if from_left { 1.0 } else { -1.0 },
            life: self.rng.range(25.0, 45.0),
            to_x: self.cat_spot(x),
            variant: self.rng.below(3) as u8,
            ..PropSim::default()
        };
        self.add_prop(PropKind::Cat, x, self.bounds.floor, sim)
            .is_some()
    }

    /// The place right beside him on the side the cat comes from, or on the
    /// other side when there is no room.
    fn cat_spot(&self, cat_x: f32) -> f32 {
        let size = self.prop_size();
        let (left, right) = (self.x - size, self.x + self.width);
        let fits_left = left >= self.bounds.left;
        let fits_right = right + size <= self.bounds.right;
        if fits_left && (cat_x < self.x || !fits_right) {
            left
        } else {
            right
        }
    }

    /// Is a cat here sitting right beside him, down on the same floor?
    fn cat_is_beside(&self, cat_x: f32) -> bool {
        let size = self.prop_size();
        let near = |spot: f32| (cat_x - spot).abs() < self.unit;
        self.support.is_none()
            && self.wall == 0
            && !matches!(self.state, State::Held | State::Fall)
            && (near(self.x - size) || near(self.x + self.width))
    }

    /// Move the cat; false when it is gone.
    pub(super) fn tick_cat(&mut self, prop: &mut Prop, sim: &mut PropSim, dt: f32) -> bool {
        let size = self.prop_size();
        let (left, right) = (
            self.bounds.left,
            self.bounds.left.max(self.bounds.right - size),
        );
        prop.y = self.bounds.floor - size;
        sim.timer -= dt;
        sim.busy = (sim.busy - dt).max(0.0);
        let asleep = self.state == State::Act && matches!(self.act, Some(Act::Sleep | Act::Nap));
        let charged = self.state == State::Walk
            && self.gait == Gait::Run
            && (prop.x - self.x).abs() < 2.0 * self.width;
        let mut pose = 2;
        match sim.phase {
            CAT_WALKING | CAT_LEAVING => {
                let leaving = sim.phase == CAT_LEAVING;
                let to_x = sim.to_x.max(left).min(right);
                let gap = to_x - prop.x;
                let step = if leaving { 110.0 } else { 60.0 } * self.k * dt;
                if gap.abs() > step {
                    sim.vx = gap.signum();
                    prop.x += sim.vx * step;
                    pose = (sim.age / 0.18) as u8 % 2;
                } else if !leaving {
                    prop.x = to_x;
                    sim.phase = CAT_SITTING;
                    sim.timer = self.rng.range(2.0, 5.0);
                    self.cat_sat(prop.x, sim);
                } else if !sim.rest {
                    // At the edge: out of sight bit by bit.
                    prop.x = to_x;
                    sim.rest = true;
                    sim.busy = 0.4;
                    pose = 4;
                } else if sim.busy > 0.0 {
                    pose = if sim.busy > 0.2 { 4 } else { 5 };
                } else {
                    return false;
                }
            }
            CAT_SITTING => {
                let stroked = self.state == State::Act && self.act == Some(Act::Stroke);
                if sim.age > sim.life && !asleep && !stroked {
                    let to_left =
                        prop.x + size / 2.0 < (self.bounds.left + self.bounds.right) / 2.0;
                    sim.phase = CAT_LEAVING;
                    sim.rest = false;
                    sim.to_x = if to_left { left } else { right };
                    sim.vx = if to_left { -1.0 } else { 1.0 };
                } else if sim.timer <= 0.0 && !stroked {
                    let beside = self.cat_is_beside(prop.x);
                    if beside && (asleep || self.rng.chance(0.3)) {
                        sim.phase = CAT_ASLEEP;
                        sim.timer = self.rng.range(6.0, 12.0);
                    } else {
                        // Off somewhere else, back to him more often than not.
                        sim.to_x = if !beside && (asleep || self.rng.chance(0.6)) {
                            self.cat_spot(prop.x)
                        } else {
                            prop.x + self.rng.range(-3.0, 3.0) * self.width
                        };
                        sim.phase = CAT_WALKING;
                    }
                }
            }
            _ => {
                pose = 3;
                if asleep {
                    // It stays for as long as he sleeps.
                    sim.age -= dt;
                }
                if (!asleep && sim.timer <= 0.0) || charged {
                    sim.phase = CAT_SITTING;
                    sim.timer = self.rng.range(1.0, 2.5);
                }
            }
        }
        prop.frame = pose + if sim.vx < 0.0 { CAT_POSES } else { 0 } + 2 * CAT_POSES * sim.variant;
        true
    }

    /// The cat has sat down: if it is beside him and he is free, he strokes it.
    fn cat_sat(&mut self, cat_x: f32, sim: &mut PropSim) {
        if !self.cat_is_beside(cat_x) {
            return;
        }
        let side: i8 = if cat_x >= self.x { 1 } else { -1 };
        // It sits facing him.
        sim.vx = -f32::from(side);
        let free =
            self.state == State::Idle || (self.state == State::Walk && self.goal == Goal::None);
        if free && !self.music {
            self.begin(Act::Stroke);
            self.facing = side;
            sim.timer = sim.timer.max(3.0);
        }
    }
}

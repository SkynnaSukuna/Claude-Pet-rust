//! Noticing the world: the user and the mouse, the clock, the machine, and
//! the pet's own mood.

use super::acts::{Act, Cmd, HIGH_MOOD};
use super::{Air, Brain, Gait, Goal, State, GRAVITY, JUMP_SPEED};
use crate::sprites::Bubble;
use std::f32::consts::PI;

/// Seconds without the user before he lies down for a proper sleep.
pub(super) const AWAY_AFTER: f32 = 180.0;
/// Seconds without attention before his mood starts to sink.
const IGNORED_AFTER: f32 = 240.0;
/// How busy the processor must be, and for how long, to make him sweat.
const HOT_LOAD: f32 = 0.85;
const HOT_AFTER: f32 = 6.0;
/// The mouse must come at him at least this fast (pixels a second) to scare him.
const RUSH_SPEED: f32 = 1800.0;
/// How far from the mouse he leaps at it, in his own widths.
const POUNCE_REACH: f32 = 1.8;

impl Brain {
    pub(super) fn notice(&mut self, dt: f32) {
        for timer in [
            &mut self.cool_rush,
            &mut self.cool_reach,
            &mut self.cool_follow,
            &mut self.cool_greet,
            &mut self.cool_sweat,
            &mut self.cool_watch,
            &mut self.cool_party,
            &mut self.cool_pounce,
        ] {
            *timer = (*timer - dt).max(0.0);
        }
        if self.bubble_left > 0.0 {
            self.bubble_left -= dt;
            if self.bubble_left <= 0.0 {
                self.bubble = Bubble::None;
            }
        }
        self.watch_cursor(dt);
        self.feel(dt);
        self.watch_clock(dt);
        let senses = self.senses;
        if senses.cpu_load > HOT_LOAD {
            self.hot_time += dt;
        } else if senses.cpu_load < HOT_LOAD - 0.15 {
            self.hot_time = 0.0;
        }
        if !senses.battery_low {
            self.battery_told = false;
        }

        if self.pat.active() || matches!(self.state, State::Held | State::Fall) || self.wall != 0 {
            return;
        }
        if self.act == Some(Act::Nap) {
            // The user is back: up, a stretch, and hello.
            if senses.idle_seconds < 5.0 {
                self.chain(Act::Wake, &[Act::Stretch, Act::Greet]);
            }
            return;
        }
        // Music wins over everything he would do from boredom.
        if self.music || !self.calm() {
            return;
        }
        if senses.idle_seconds > AWAY_AFTER {
            self.chain(Act::Yawn, &[Act::Nap]);
        } else if self.morning_due {
            self.morning_due = false;
            self.chain(Act::Yawn, &[Act::Stretch, Act::Greet]);
        } else if self.party_time() && self.cool_party <= 0.0 {
            self.cool_party = self.rng.range(7.0, 16.0);
            self.begin(Act::Fireworks);
        } else if self.hot_time > HOT_AFTER && self.cool_sweat <= 0.0 {
            self.cool_sweat = self.rng.range(25.0, 45.0);
            self.begin(Act::Sweat);
        } else if senses.battery_low && !self.battery_told {
            self.battery_told = true;
            self.begin(Act::Tired);
        } else if self.chime_due {
            self.chime_due = false;
            if self.state == State::Idle {
                self.begin(Act::Chime);
            }
            self.say(Bubble::Hour(senses.hour), 3.0);
        } else if !self.react_to_cursor() {
            let near = self
                .butterfly_offset()
                .is_some_and(|(gap, _)| gap.abs() < 6.0 * self.width);
            if near && self.state == State::Idle && self.cool_watch <= 0.0 {
                self.begin(Act::Watch);
            }
        }
    }

    /// Something kind was done to him.
    pub(super) fn care(&mut self, amount: f32) {
        self.mood = (self.mood + amount).min(1.0);
        self.since_care = 0.0;
    }

    /// The slow drift of his mood: music lifts it, being ignored sinks it,
    /// and great joy settles back to plain content.
    fn feel(&mut self, dt: f32) {
        self.since_care += dt;
        let away = self.senses.idle_seconds > AWAY_AFTER;
        if self.state == State::Act && self.act == Some(Act::Dance) {
            self.mood = self.mood.max((self.mood + dt * 0.002).min(0.85));
        } else if self.since_care > IGNORED_AFTER && !away {
            self.mood = (self.mood - dt * 0.0002).max(0.0);
        } else if self.since_care > 60.0 && self.mood > 0.7 {
            self.mood -= dt * 0.001;
        }
    }

    fn party_time(&self) -> bool {
        let now = self.senses;
        (now.month == 12 && now.day == 31 && now.hour == 23 && now.minute >= 50)
            || (now.month == 1 && now.day == 1 && now.hour == 0 && now.minute < 20)
    }

    /// The hour striking, the first morning hour of a day, New Year's night.
    fn watch_clock(&mut self, dt: f32) {
        let now = self.senses;
        if now.minute != 0 {
            self.minute_seen = true;
            self.chimed = u8::MAX;
            self.chime_due = false;
        } else if self.minute_seen && self.chimed != now.hour {
            self.chimed = now.hour;
            self.chime_due = true;
        }

        if !(6..=9).contains(&now.hour) {
            self.morning_due = false;
        } else if self.morning_day != now.day {
            self.morning_day = now.day;
            self.morning_due = true;
        }

        if !self.party_time() {
            self.midnight_done = false;
            return;
        }
        // Rockets go up all over the screen whatever he is doing.
        self.party_left -= dt;
        if self.party_left <= 0.0 {
            self.party_left = self.rng.range(1.2, 3.5);
            let x = self.rng.range(self.bounds.left, self.bounds.right);
            self.launch_firework(x, self.bounds.floor, 0.9);
        }
        if now.month == 1 && now.minute == 0 && !self.midnight_done {
            self.midnight_done = true;
            self.say(Bubble::Yay, 4.0);
            self.cool_party = 0.0;
        }
    }

    /// Keep track of how the mouse moves: its speed, how long it has been
    /// still, how far it has circled him, whether it strolls along the floor.
    fn watch_cursor(&mut self, dt: f32) {
        let Some((x, y)) = self.cursor else {
            self.cursor_before = None;
            self.cursor_vx = 0.0;
            self.cursor_vy = 0.0;
            self.still_time = 0.0;
            self.circled = 0.0;
            self.last_angle = None;
            self.follow_time = 0.0;
            self.far_time += dt;
            return;
        };
        if let (Some((old_x, old_y)), true) = (self.cursor_before, dt > 0.0) {
            let blend = (dt * 14.0).min(1.0);
            self.cursor_vx += ((x - old_x) / dt - self.cursor_vx) * blend;
            self.cursor_vy += ((y - old_y) / dt - self.cursor_vy) * blend;
            if (x - old_x).abs() + (y - old_y).abs() < 0.5 {
                self.still_time += dt;
            } else {
                self.still_time = 0.0;
                self.reach_tries = 0;
            }
        }
        self.cursor_before = Some((x, y));

        let (centre_x, centre_y) = self.centre();
        let (dx, dy) = (x - centre_x, y - centre_y);
        let distance = dx.hypot(dy);
        if distance > 0.7 * self.width && distance < 5.0 * self.width {
            let angle = dy.atan2(dx);
            if let Some(last) = self.last_angle {
                let mut turn = angle - last;
                if turn > PI {
                    turn -= 2.0 * PI;
                } else if turn < -PI {
                    turn += 2.0 * PI;
                }
                if turn.abs() < 1.2 {
                    self.circled += turn;
                }
            }
            self.last_angle = Some(angle);
        } else {
            self.last_angle = None;
            self.circled = 0.0;
        }
        self.circled -= self.circled * (0.25 * dt).min(1.0);

        let along = self.cursor_vx.abs();
        let strolling = self.strolls_low(y)
            && along > 25.0 * self.k
            && along < 260.0 * self.k
            && self.cursor_vy.abs() < 120.0 * self.k;
        self.follow_time = if strolling {
            self.follow_time + dt
        } else {
            (self.follow_time - 2.0 * dt).max(0.0)
        };

        if distance > 6.0 * self.width {
            self.far_time += dt;
        } else if distance < 2.5 * self.width {
            self.greet_due = self.far_time > if self.mood > HIGH_MOOD { 20.0 } else { 45.0 };
            self.far_time = 0.0;
        }
    }

    /// Is the mouse down at his level, where he could walk beside it?
    fn strolls_low(&self, cursor_y: f32) -> bool {
        cursor_y > self.y - 0.5 * self.height
    }

    /// What the mouse makes him do; true if it made him do something.
    fn react_to_cursor(&mut self) -> bool {
        let Some((x, y)) = self.cursor else {
            return false;
        };
        let (centre_x, centre_y) = self.centre();
        // From the mouse to him.
        let (dx, dy) = (centre_x - x, centre_y - y);
        let distance = dx.hypot(dy);
        let speed = self.cursor_vx.hypot(self.cursor_vy);

        // Rushed at: duck, or run for it.
        let in_range = distance > 0.9 * self.width && distance < 5.0 * self.width;
        if self.cool_rush <= 0.0 && speed > RUSH_SPEED * self.k && in_range {
            let heading = (self.cursor_vx * dx + self.cursor_vy * dy) / (speed * distance);
            if heading > 0.85 {
                self.cool_rush = 6.0;
                let away: i8 = if dx >= 0.0 { 1 } else { -1 };
                let (low, high) = self.lane();
                let room = if away > 0 {
                    high - self.x
                } else {
                    self.x - low
                };
                if room > 2.0 * self.width && self.rng.chance(0.4) {
                    self.perform(Cmd::Walk(Gait::Run));
                    self.facing = away;
                    self.state_left = self.rng.range(0.7, 1.1);
                } else {
                    self.begin(Act::Duck);
                }
                self.say(Bubble::Bang, 0.7);
                return true;
            }
        }

        // Circled twice: his head spins.
        if self.circled.abs() > 4.0 * PI {
            self.circled = 0.0;
            self.begin(Act::Dizzy);
            return true;
        }

        // Held still above him: jump for it.
        let above = self.y - y;
        let overhead =
            dx.abs() < 0.7 * self.width && above > 0.5 * self.height && above < 4.5 * self.height;
        if self.state == State::Idle && self.cool_reach <= 0.0 && self.still_time > 1.2 && overhead
        {
            self.reach_tries += 1;
            if self.reach_tries > 3 {
                // Out of reach after all.
                self.reach_tries = 0;
                self.cool_reach = 25.0;
                self.begin(Act::Look);
                self.say(Bubble::Ask, 1.5);
            } else {
                self.cool_reach = self.rng.range(2.5, 4.5);
                // Only as high as his legs can take him.
                let rise = (above + 0.3 * self.height).min(2.0 * self.height) / self.k;
                self.pending = Air::Reach;
                self.pending_vy = -(2.0 * GRAVITY * rise).sqrt();
                self.facing = 0;
                self.begin(Act::Crouch);
            }
            return true;
        }

        // Lying still down at his level, a little way off: stalk it.
        let level = self.strolls_low(y) && y < self.y + 1.5 * self.height;
        let off = dx.abs() > 2.2 * self.width && dx.abs() < 7.0 * self.width;
        let idle = self.state == State::Idle;
        if idle && self.cool_pounce <= 0.0 && self.still_time > 2.5 && level && off && self.stalk(x)
        {
            self.cool_pounce = self.rng.range(40.0, 70.0);
            return true;
        }

        // Strolling along the bottom: walk beside it.
        let plain_walk = self.state == State::Walk && self.gait == Gait::Walk;
        let free = self.state == State::Idle || plain_walk;
        if free && self.cool_follow <= 0.0 && self.follow_time > 1.0 && dx.abs() < 7.0 * self.width
        {
            self.state = State::Walk;
            self.act = None;
            self.gait = Gait::Follow;
            self.goal = Goal::None;
            self.target_x = None;
            self.facing = if dx <= 0.0 { 1 } else { -1 };
            self.state_left = self.rng.range(6.0, 12.0);
            return true;
        }

        // Back after a while away: hello.
        if self.greet_due {
            self.greet_due = false;
            if self.cool_greet <= 0.0 && self.mood > 0.5 {
                self.cool_greet = 90.0;
                self.begin(Act::Greet);
                return true;
            }
        }
        false
    }

    /// Creep up to a spot a leap short of the mouse; false if he can't get there.
    fn stalk(&mut self, cursor_x: f32) -> bool {
        let side: i8 = if cursor_x >= self.x + self.width / 2.0 {
            1
        } else {
            -1
        };
        let target = cursor_x - self.width / 2.0 - f32::from(side) * POUNCE_REACH * self.width;
        let (low, high) = self.lane();
        if target < low || target > high {
            return false;
        }
        self.queue = [None; 3];
        self.state = State::Walk;
        self.act = None;
        self.gait = Gait::Sneak;
        self.goal = Goal::Pounce;
        self.target_x = Some(target);
        self.facing = side;
        self.state_left = 14.0;
        true
    }

    /// On the way to a pounce: if the mouse stirs, the game is up.
    pub(super) fn keep_stalking(&mut self) {
        if self.cursor.is_none() || self.still_time < 0.3 {
            self.begin(Act::Look);
            self.say(Bubble::Ask, 1.2);
        }
    }

    /// The leap itself, a flat one that comes down on the mouse.
    pub(super) fn pounce(&mut self) {
        let up = 0.7 * JUMP_SPEED;
        let air_time = 2.0 * up / GRAVITY;
        self.pending = Air::Pounce;
        self.pending_vx = f32::from(self.facing) * POUNCE_REACH * self.width / self.k / air_time;
        self.pending_vy = -up;
        self.launch();
    }

    /// Down from a pounce: did he get it?
    pub(super) fn pounced(&mut self) {
        let caught = self
            .cursor
            .is_some_and(|(x, _)| (x - self.centre().0).abs() < self.width);
        if caught && self.still_time > 0.3 {
            self.care(0.05);
            self.begin(Act::Cheer);
            self.say(Bubble::Yay, 1.2);
        } else {
            self.begin(Act::Look);
            self.say(Bubble::Ask, 1.2);
        }
    }

    /// Walking beside the mouse: turn to it, stop when level with it, give
    /// up when it stops or leaves.
    pub(super) fn follow_cursor(&mut self) {
        let Some((x, y)) = self.cursor else {
            self.idle(0.5, 1.5);
            return;
        };
        let gap = x - (self.x + self.width / 2.0);
        if !self.strolls_low(y) || self.still_time > 0.8 || gap.abs() > 8.0 * self.width {
            self.cool_follow = 6.0;
            self.facing = 0;
            self.idle(0.5, 1.5);
            return;
        }
        self.facing = if gap >= 0.0 { 1 } else { -1 };
        self.paused = gap.abs() < 0.4 * self.width;
    }
}

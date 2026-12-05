//! Dancing: keeping time with the music and choosing moves that suit it.

use super::acts::Act;
use super::{Air, Brain, State, DEFAULT_BEAT};
use crate::sprites::{Glyph, PAD_TOP, PAD_X};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Move {
    Bounce,
    Sway,
    Hands,
    Hop,
    Step,
    Spin,
    Wave,
    Bang,
    Headbang,
    Conga,
    ArmWave,
    Twirl,
    /// Playing a tiny guitar.
    Strum,
    Sing,
}

pub(super) const DANCE_MOVES: &[Move] = &[
    Move::Bounce,
    Move::Sway,
    Move::Hands,
    Move::Hop,
    Move::Step,
    Move::Spin,
    Move::Wave,
    Move::Bang,
    Move::Headbang,
    Move::Conga,
    Move::ArmWave,
    Move::Twirl,
    Move::Strum,
    Move::Sing,
];
pub(super) const CALM_MOVES: &[Move] = &[
    Move::Sway,
    Move::Wave,
    Move::Bounce,
    Move::Step,
    Move::ArmWave,
    Move::Strum,
    Move::Sing,
];
pub(super) const WILD_MOVES: &[Move] = &[
    Move::Hop,
    Move::Spin,
    Move::Bang,
    Move::Hands,
    Move::Bounce,
    Move::Headbang,
    Move::Conga,
    Move::Twirl,
];

impl Brain {
    pub(super) fn dancing(&self) -> bool {
        self.state == State::Act && matches!(self.act, Some(Act::Dance | Act::Hum))
    }

    pub fn set_music(&mut self, playing: bool) {
        if playing == self.music {
            return;
        }
        self.music = playing;
        let busy = matches!(self.state, State::Held | State::Fall)
            || self.act == Some(Act::Crouch)
            || self.wall != 0;
        if !busy {
            if playing {
                let asleep = matches!(self.act, Some(Act::Sleep | Act::Nap));
                self.begin(if asleep { Act::Wake } else { Act::Dance });
            } else if self.act == Some(Act::Dance) {
                self.begin(Act::Cheer);
            }
        }
        self.refresh();
    }

    /// Report a beat heard in the music; the pet's moves land on these.
    pub fn beat(&mut self, strength: f32) {
        let interval = (self.clock - self.last_beat) as f32;
        self.last_beat = self.clock;
        if (0.24..=1.5).contains(&interval) {
            self.beat_period += (interval - self.beat_period) * 0.3;
        }
        self.on_beat(strength);
        // A hard hit after a break in the music is a drop: jump for it.
        let settled = self.dancing() && self.beat_i > 8;
        if settled && strength >= 2.0 && interval > 2.5 * self.beat_period && interval < 12.0 {
            let (left, top) = (PAD_X as f32, PAD_TOP as f32);
            self.spawn(Glyph::Star, left + 2.0, top - 3.0, -6.0, 0.0, 0.5);
            self.spawn(Glyph::Star, left + 11.0, top - 3.0, 6.0, 0.0, 0.5);
            self.pending = Air::Flip;
            self.begin(Act::Crouch);
        }
        self.refresh();
    }

    /// The music changed to another song: start it with a fresh move and a
    /// burst of notes.
    pub fn new_song(&mut self) {
        if !self.dancing() {
            return;
        }
        self.pick_move();
        self.accent = true;
        self.beat_age = 0.0;
        for (glyph, x) in [
            (Glyph::NoteB, -2.0),
            (Glyph::NoteP, 5.0),
            (Glyph::NoteY, 12.0),
        ] {
            self.spawn(
                glyph,
                PAD_X as f32 + x,
                PAD_TOP as f32 - 5.0,
                (x - 5.0) * 0.6,
                -8.0,
                1.2,
            );
        }
        self.refresh();
    }

    /// Loudness of the music next to its usual level: 0 quiet, 0.5 usual, 1 loud.
    pub fn set_energy(&mut self, energy: f32) {
        if energy.is_finite() {
            self.energy = energy.clamp(0.0, 1.0);
        }
    }

    pub(super) fn tick_beat(&mut self, dt: f32) {
        self.beat_age += dt;
        // With no beats reported from outside, keep time alone.
        let quiet = self.clock - self.last_beat > f64::from(2.0 * self.beat_period);
        if self.dancing() && quiet && self.beat_age >= self.beat_period {
            self.on_beat(1.0);
        }
    }

    pub(super) fn start_dance(&mut self, humming: bool) {
        self.pick_move();
        self.beat_i = 0;
        self.beat_age = 0.0;
        self.accent = false;
        if humming {
            self.beat_period = self.rng.range(0.42, 0.6);
        } else if self.clock - self.last_beat > 3.0 {
            self.beat_period = DEFAULT_BEAT;
        }
    }

    fn on_beat(&mut self, strength: f32) {
        self.beat_age = 0.0;
        self.beat_i += 1;
        self.accent = strength >= 1.5;
        if !self.dancing() {
            return;
        }
        if self.beat_i.is_multiple_of(4) {
            self.pick_move();
        }
        let (left, top) = (PAD_X as f32, PAD_TOP as f32);
        if self.beat_i.is_multiple_of(2) {
            let glyph = self.rng.pick(&[Glyph::NoteB, Glyph::NoteP, Glyph::NoteY]);
            let x = left + self.rng.range(-3.0, 14.0);
            let drift = self.rng.range(-2.0, 2.0);
            self.spawn(glyph, x, top - 5.0, drift, -7.0, 1.2);
        }
        if strength >= 2.0 || self.dance_move == Move::Headbang {
            let x = left + self.rng.range(-2.0, 13.0);
            self.spawn(Glyph::Star, x, top - 3.0, 0.0, -4.0, 0.4);
        }
        let stepping = match self.dance_move {
            Move::Step => true,
            Move::Conga => self.beat_i % 4 != 3,
            _ => false,
        };
        if stepping {
            let (low, high) = self.lane();
            let x = self.x + f32::from(self.dance_dir) * self.unit * 2.0;
            if x < low || x > high {
                self.dance_dir = -self.dance_dir;
            }
            self.x = x.max(low).min(high);
        }
    }

    /// Choose the next dance move to suit the music: gentle when slow or
    /// quiet, wild when fast or loud.
    pub(super) fn pick_move(&mut self) {
        let mut moves = DANCE_MOVES;
        if self.act == Some(Act::Dance) {
            if self.beat_period > 0.63 || self.energy < 0.3 {
                moves = CALM_MOVES;
            } else if self.beat_period < 0.43 || self.energy > 0.75 {
                moves = WILD_MOVES;
            }
        }
        let before = self.dance_move;
        while self.dance_move == before {
            self.dance_move = self.rng.pick(moves);
        }
        self.dance_dir = self.rng.side();
    }
}

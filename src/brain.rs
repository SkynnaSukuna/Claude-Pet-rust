//! The pet's behaviour, with no Windows code, so it is tested on any machine.
//!
//! Speeds and distances below are for a scale of 6 screen pixels per sprite
//! pixel and grow with the scale.

mod acts;
mod christmas;
mod dance;
mod friend;
mod look;
mod notice;
mod rng;
mod seasonal;
#[cfg(test)]
mod tests;
mod toys;

use crate::christmas::{ChristmasAction, ChristmasEvent, ChristmasTarget, DecorationId};
use crate::sprites::{self, Bubble, Glyph, Prop, PropKind, Speck, View, MAX_PARTICLES, MAX_PROPS};
use crate::sprites::{PAD_TOP, PAD_X};
use acts::Act;
use dance::Move;
use rng::Rng;
use toys::PropSim;

const WALK_SPEED: f32 = 70.0;
const RUN_SPEED: f32 = 240.0;
const MOONWALK_SPEED: f32 = 45.0;
const SNEAK_SPEED: f32 = 28.0;
const DRAG_SPEED: f32 = 32.0;
const GRAVITY: f32 = 2400.0;
const JUMP_SPEED: f32 = 640.0;
const THROW_LIMIT: f32 = 2600.0;
const STEP_TIME: f32 = 0.16;
const RUN_STEP_TIME: f32 = 0.08;
const BLINK_TIME: f32 = 0.12;
const LAND_TIME: f32 = 0.14;
const DEFAULT_BEAT: f32 = 0.5;
const SNOW_EVERY: f32 = 0.9;
/// The longest step the physics takes at once; slower ticks are split up.
const PHYSICS_STEP: f32 = 0.017;
/// Particles the brain keeps moving; the last few places are kept for snow.
const MAX_SIM: usize = 20;
const MAX_SNOW: usize = 5;
const MAX_LEDGES: usize = 16;
/// The highest ledge he will jump for, in sprite pixels above his feet.
const MAX_RISE: f32 = 40.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bounds {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub floor: f32,
}

/// Something the pet can stand on besides the floor: the top edge of a
/// window, in screen pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ledge {
    pub left: f32,
    pub right: f32,
    pub y: f32,
}

/// What the shell tells the brain about the outside world on every tick.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Senses {
    /// Mouse position in screen pixels.
    pub cursor: Option<(f32, f32)>,
    /// Seconds since the user last touched the mouse or keyboard.
    pub idle_seconds: f32,
    /// The keyboard is in use right now (only that fact, never which keys).
    pub typing: bool,
    /// At least one model turn is running in DeepSeek Harness.
    pub dsh_working: bool,
    /// How busy the processor is, 0..1.
    pub cpu_load: f32,
    pub on_battery: bool,
    pub battery_low: bool,
    /// Local time and date.
    pub hour: u8,
    pub minute: u8,
    pub month: u8,
    pub day: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum State {
    Idle,
    Walk,
    Act,
    Held,
    Fall,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Gait {
    Walk,
    Run,
    Moonwalk,
    Sneak,
    /// Dragging his feet: low battery or low spirits.
    Drag,
    /// Keeping beside a slowly moving mouse.
    Follow,
}

/// Why he is in the air.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Air {
    Drop,
    Throw,
    Jump,
    Flip,
    /// Straight up after something overhead.
    Reach,
    /// Up onto a ledge.
    Ledge,
    /// Off the ledge he stands on.
    Hop,
    /// Onto a mouse that lies still.
    Pounce,
}

/// What he is walking towards.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Goal {
    None,
    /// The mouse; he cheers when he gets there.
    Cheer,
    Cookie,
    Gift,
    Christmas(DecorationId),
    Seasonal(crate::seasonal::PetAction),
    Ball,
    /// A spot short of a mouse that lies still, to pounce on it from.
    Pounce,
    /// A side of the screen to hide behind: -1 left, 1 right.
    Hide(i8),
    Ledge(Ledge),
    /// A side of the screen to climb: -1 left, 1 right.
    Wall(i8),
}

#[derive(Clone, Copy)]
struct Particle {
    glyph: Glyph,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    /// Downward pull in sprite pixels per second squared.
    pull: f32,
    life: f32,
}

const NO_PARTICLE: Particle = Particle {
    glyph: Glyph::None,
    x: 0.0,
    y: 0.0,
    vx: 0.0,
    vy: 0.0,
    pull: 0.0,
    life: 0.0,
};

pub struct Brain {
    bounds: Bounds,
    snow_profile: Option<crate::seasonal::SnowProfile>,
    unit: f32,
    width: f32,
    height: f32,
    /// How much bigger than the scale the speeds were written for.
    k: f32,
    rng: Rng,

    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    facing: i8,
    state: State,
    state_left: f32,
    act: Option<Act>,
    act_t: f32,
    /// A choice made when the action started (which ending, which side).
    act_n: u8,
    /// Actions to do next, in order.
    queue: [Option<Act>; 3],
    clock: f64,
    next_blink: f32,
    blink_left: f32,
    land_left: f32,
    particles: [Particle; MAX_SIM],
    particle_count: usize,

    senses: Senses,
    cursor: Option<(f32, f32)>,
    night: bool,
    hat: bool,
    christmas: bool,
    christmas_wait: f32,
    christmas_next: DecorationId,
    christmas_action: Option<ChristmasAction>,
    christmas_targets: Vec<ChristmasTarget>,
    christmas_events: Vec<ChristmasEvent>,
    seasonal_request: Option<crate::seasonal::PetRequest>,
    seasonal_cooldown: f32,
    seasonal_jump: bool,
    energy: f32,

    gait: Gait,
    target_x: Option<f32>,
    goal: Goal,
    /// Standing still for a moment in the middle of a walk.
    paused: bool,
    pending: Air,
    pending_vx: f32,
    pending_vy: f32,

    air: Air,
    air_t: f32,
    air_time: f32,
    bounces: u8,
    dizzy_pending: bool,
    /// Height of the ledge he is hopping off, which must not catch him.
    air_ignore: Option<f32>,
    /// Falling because the ground went away.
    air_shock: bool,

    was_asleep: bool,
    hold_x: f32,
    hold_y: f32,
    hold_vx: f32,
    hold_vy: f32,
    shakes: u8,
    shake_dir: i8,
    stroked: f32,
    pat: crate::patpat::Animation,

    music: bool,
    beat_period: f32,
    beat_age: f32,
    beat_i: u32,
    last_beat: f64,
    accent: bool,
    dance_move: Move,
    dance_dir: i8,

    ledges: [Ledge; MAX_LEDGES],
    ledge_count: usize,
    /// The ledge under his feet; none on the floor.
    support: Option<Ledge>,
    /// The side of the screen he clings to: -1 left, 1 right, 0 none.
    wall: i8,
    climb_to: f32,
    /// A ledge by the wall he is climbing to step onto.
    climb_onto: Option<Ledge>,

    props: [Prop; MAX_PROPS],
    sims: [PropSim; MAX_PROPS],
    prop_count: usize,
    ball_interest: f32,

    bubble: Bubble,
    bubble_left: f32,
    /// 0 miserable, 1 delighted.
    mood: f32,
    since_care: f32,

    cursor_before: Option<(f32, f32)>,
    cursor_vx: f32,
    cursor_vy: f32,
    still_time: f32,
    /// How far the mouse has gone round him lately, in radians.
    circled: f32,
    last_angle: Option<f32>,
    follow_time: f32,
    far_time: f32,
    greet_due: bool,
    reach_tries: u8,
    hot_time: f32,
    typing_quiet: f32,
    battery_told: bool,
    chimed: u8,
    minute_seen: bool,
    chime_due: bool,
    morning_day: u8,
    morning_due: bool,
    midnight_done: bool,
    party_left: f32,
    cool_rush: f32,
    cool_reach: f32,
    cool_follow: f32,
    cool_greet: f32,
    cool_sweat: f32,
    cool_watch: f32,
    cool_party: f32,
    cool_pounce: f32,

    view: View,
}

impl Brain {
    /// `scale` is screen pixels per sprite pixel; the pet's box is
    /// `sprites::WIDTH * scale` by `sprites::HEIGHT * scale`.
    pub fn new(bounds: Bounds, scale: f32, seed: u64) -> Brain {
        let unit = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let width = unit * sprites::WIDTH as f32;
        let height = unit * sprites::HEIGHT as f32;
        let mut rng = Rng::new(seed);
        let x = rng.range(bounds.left, bounds.left.max(bounds.right - width));
        let state_left = rng.range(1.0, 3.0);
        let next_blink = rng.range(1.5, 4.0);
        let no_prop = Prop {
            kind: PropKind::Ball,
            frame: 0,
            x: 0.0,
            y: 0.0,
        };
        let mut brain = Brain {
            bounds,
            snow_profile: None,
            unit,
            width,
            height,
            k: unit / 6.0,
            rng,
            x,
            y: bounds.floor - height,
            vx: 0.0,
            vy: 0.0,
            facing: 0,
            state: State::Idle,
            state_left,
            act: None,
            act_t: 0.0,
            act_n: 0,
            queue: [None; 3],
            clock: 0.0,
            next_blink,
            blink_left: 0.0,
            land_left: 0.0,
            particles: [NO_PARTICLE; MAX_SIM],
            particle_count: 0,
            senses: Senses::default(),
            cursor: None,
            night: false,
            hat: false,
            christmas: false,
            christmas_wait: 0.0,
            christmas_next: 0,
            christmas_action: None,
            christmas_targets: Vec::new(),
            christmas_events: Vec::new(),
            seasonal_request: None,
            seasonal_cooldown: 0.0,
            seasonal_jump: false,
            energy: 0.5,
            gait: Gait::Walk,
            target_x: None,
            goal: Goal::None,
            paused: false,
            pending: Air::Jump,
            pending_vx: 0.0,
            pending_vy: 0.0,
            air: Air::Drop,
            air_t: 0.0,
            air_time: 0.0,
            bounces: 0,
            dizzy_pending: false,
            air_ignore: None,
            air_shock: false,
            was_asleep: false,
            hold_x: x,
            hold_y: bounds.floor - height,
            hold_vx: 0.0,
            hold_vy: 0.0,
            shakes: 0,
            shake_dir: 0,
            stroked: 0.0,
            pat: crate::patpat::Animation::default(),
            music: false,
            beat_period: DEFAULT_BEAT,
            beat_age: 0.0,
            beat_i: 0,
            last_beat: -10.0,
            accent: false,
            dance_move: Move::Bounce,
            dance_dir: 1,
            ledges: [Ledge {
                left: 0.0,
                right: 0.0,
                y: 0.0,
            }; MAX_LEDGES],
            ledge_count: 0,
            support: None,
            wall: 0,
            climb_to: 0.0,
            climb_onto: None,
            props: [no_prop; MAX_PROPS],
            sims: [PropSim::default(); MAX_PROPS],
            prop_count: 0,
            ball_interest: 0.0,
            bubble: Bubble::None,
            bubble_left: 0.0,
            mood: 0.6,
            since_care: 0.0,
            cursor_before: None,
            cursor_vx: 0.0,
            cursor_vy: 0.0,
            still_time: 0.0,
            circled: 0.0,
            last_angle: None,
            follow_time: 0.0,
            far_time: 0.0,
            greet_due: false,
            reach_tries: 0,
            hot_time: 0.0,
            typing_quiet: 0.0,
            battery_told: false,
            chimed: u8::MAX,
            minute_seen: false,
            chime_due: false,
            morning_day: u8::MAX,
            morning_due: false,
            midnight_done: false,
            party_left: 0.0,
            cool_rush: 0.0,
            cool_reach: 0.0,
            cool_follow: 0.0,
            cool_greet: 0.0,
            cool_sweat: 0.0,
            cool_watch: 0.0,
            cool_party: 0.0,
            cool_pounce: 0.0,
            view: View::default(),
        };
        brain.refresh();
        brain
    }

    // ---- time ----

    pub fn tick(&mut self, dt: f32, senses: &Senses) {
        // A stalled shell must not turn into one giant leap.
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.25)
        } else {
            0.0
        };
        self.pat.tick(dt);
        self.senses = *senses;
        self.cursor = senses.cursor;
        self.night = senses.hour >= 23 || senses.hour < 7;
        if senses.dsh_working
            && !matches!(self.state, State::Held | State::Fall)
            && self.act != Some(Act::Laptop)
        {
            self.begin(Act::Laptop);
        }
        self.clock += f64::from(dt);
        let before = (self.x, self.y);
        self.land_left = (self.land_left - dt).max(0.0);
        self.stroked = (self.stroked - dt * self.width).max(0.0);
        self.tick_beat(dt);
        self.tick_christmas(dt);
        self.tick_seasonal(dt);
        if self.wears_hat() && self.every(SNOW_EVERY, dt, false) {
            self.snow();
        }
        self.notice(dt);

        let grounded = !matches!(self.state, State::Held | State::Fall) && self.wall == 0;
        let previous_floor = self.floor_y();
        if grounded && !self.on_seasonal_ride() && (self.y - self.ground_y()).abs() > 0.5 {
            self.drop_off(false);
        }
        match self.state {
            State::Held => self.held(dt),
            State::Fall => self.fall(dt),
            _ if self.pat.active() && self.wall == 0 => {
                // Stay under the hand. Typing and the little hearts keep going.
                if matches!(self.act, Some(Act::Love | Act::Laptop)) {
                    self.act_tick(dt);
                }
            }
            _ => {
                self.blink(dt);
                self.state_left -= dt;
                match self.state {
                    State::Walk => self.walk(dt),
                    State::Act => self.act_tick(dt),
                    _ => {}
                }
                if self.state_left <= 0.0 && !matches!(self.state, State::Held | State::Fall) {
                    self.finish();
                }
            }
        }
        if !matches!(self.state, State::Held | State::Fall) && self.wall == 0 {
            let (low, high) = self.lane();
            self.x = self.x.clamp(low, high);
        }

        self.follow_snow_floor(previous_floor);
        self.tick_props(dt);
        self.tick_particles(dt, self.x - before.0, self.y - before.1);
        self.refresh();
    }

    // ---- what the outside world does to the pet ----

    /// Update the local snow surface independently of one-way window ledges.
    /// Small settling and slopes carry a grounded pet; a removed drift lets him fall.
    pub fn set_snow_profile(&mut self, profile: Option<crate::seasonal::SnowProfile>) {
        let previous_floor = self.floor_y();
        self.snow_profile = profile.filter(|profile| {
            (profile.floor - self.bounds.floor).abs() < 0.5
                && profile.covers(self.x + self.width * 0.5)
        });
        self.follow_snow_floor(previous_floor);
        self.refresh();
    }

    fn follow_snow_floor(&mut self, previous_floor: f32) {
        if self.support.is_some()
            || self.wall != 0
            || matches!(self.state, State::Held | State::Fall)
            || self.on_seasonal_ride()
            || (self.y - previous_floor).abs() > 0.5
        {
            return;
        }
        let next = self.floor_y();
        if next - self.y > 12.0_f32.max(self.unit * 2.0) {
            self.drop_off(false);
        } else {
            self.y = next;
        }
    }

    /// The screen changed size or the taskbar moved.
    pub fn set_bounds(&mut self, bounds: Bounds) {
        self.bounds = bounds;
        self.snow_profile = None;
        self.x = self.x.clamp(bounds.left, self.right_edge());
        self.keep_ledges_that_fit();
        self.check_support();
        match self.state {
            State::Held | State::Fall => self.y = self.y.max(bounds.top).min(self.floor_y()),
            _ if self.wall != 0 => self.y = self.y.max(bounds.top).min(self.floor_y()),
            _ => self.y = self.ground_y(),
        }
        self.keep_props_inside();
        self.sync_christmas();
        self.refresh();
    }

    /// The current window tops to stand on; called whenever they change.
    pub fn set_ledges(&mut self, ledges: &[Ledge]) {
        self.ledge_count = 0;
        for ledge in ledges {
            if self.ledge_count < MAX_LEDGES {
                self.ledges[self.ledge_count] = *ledge;
                self.ledge_count += 1;
            }
        }
        self.keep_ledges_that_fit();
        self.check_support();
        self.refresh();
    }

    /// True while the pet is attached to a side wall (climbing, hanging, or sliding).
    pub fn climbing_wall(&self) -> bool {
        self.wall != 0
    }

    /// Screen pixels of the top-left corner of the pet's box.
    pub fn position(&self) -> (f32, f32) {
        // Sitting on an edge he is lower than standing on it, legs hanging.
        let sink = if self.act == Some(Act::Dangle) {
            2.0 * self.unit
        } else {
            0.0
        };
        (self.x, self.y + sink)
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// Up to `sprites::MAX_PROPS` things lying around the screen.
    pub fn props(&self) -> &[Prop] {
        &self.props[..self.prop_count]
    }

    /// True while something is moving and the shell should tick at full
    /// speed; false when a slow tick (about 10 a second) loses nothing.
    pub fn lively(&self) -> bool {
        let resting = match self.state {
            State::Idle => self.land_left <= 0.0,
            State::Act => self.act.is_some_and(Act::is_restful),
            _ => false,
        };
        let slow = |particle: &Particle| matches!(particle.glyph, Glyph::Snow | Glyph::Zzz);
        self.pat.active()
            || !resting
            || !self.particles[..self.particle_count].iter().all(slow)
            || (0..self.prop_count).any(|index| self.prop_moves(index))
    }

    /// Ctrl + left click: a friendly pat, without picking him up.
    pub fn start_pat(&mut self) {
        if self.state == State::Held {
            return;
        }
        self.pat.start();
        self.care(0.06);
        if self.state != State::Fall && self.wall == 0 && self.act != Some(Act::Laptop) {
            self.begin(Act::Love);
        }
        self.refresh();
    }

    /// Releasing either key lets the current stroke lift off naturally.
    pub fn end_pat(&mut self) {
        self.pat.release();
    }

    /// Hiding, losing capture or dragging must never leave a hand stuck on him.
    pub fn cancel_pat(&mut self) {
        self.pat.cancel();
        self.refresh();
    }

    pub fn grab(&mut self) {
        self.pat.cancel();
        self.was_asleep =
            matches!(self.act, Some(Act::Sleep | Act::Nap)) && self.state == State::Act;
        self.state = State::Held;
        self.act = None;
        self.queue = [None; 3];
        self.wall = 0;
        self.goal = Goal::None;
        self.target_x = None;
        self.vx = 0.0;
        self.vy = 0.0;
        self.hold_x = self.x;
        self.hold_y = self.y;
        self.hold_vx = 0.0;
        self.hold_vy = 0.0;
        self.shakes = 0;
        self.shake_dir = 0;
        self.since_care = 0.0;
        self.refresh();
    }

    pub fn drag_to(&mut self, x: f32, y: f32) {
        if self.state != State::Held {
            return;
        }
        let x = x.max(self.bounds.left).min(self.right_edge());
        let y = y.max(self.bounds.top).min(self.floor_y());
        if x != self.x || y != self.y {
            self.support = None;
        }
        self.x = x;
        self.y = y;
        self.refresh();
    }

    /// Let go: the pet drops, or flies off if the mouse was moving.
    pub fn release(&mut self) {
        if self.state != State::Held {
            return;
        }
        let limit = THROW_LIMIT * self.k;
        let vx = self.hold_vx.clamp(-limit, limit);
        let vy = self.hold_vy.clamp(-limit, limit);
        let speed = vx.hypot(vy);
        let thrown = speed > 300.0 * self.k;
        self.state = State::Fall;
        self.air = if thrown { Air::Throw } else { Air::Drop };
        (self.vx, self.vy) = if thrown { (vx, vy) } else { (0.0, 0.0) };
        self.air_t = 0.0;
        self.bounces = 0;
        self.air_ignore = None;
        self.air_shock = false;
        self.support = None;
        self.dizzy_pending = self.shakes >= 5 || speed > 1800.0 * self.k;
        self.refresh();
    }

    /// A click without dragging.
    pub fn poke(&mut self) {
        if self.state != State::Held {
            return;
        }
        if (self.y - self.ground_y()).abs() > 1.0 {
            self.release();
            return;
        }
        self.y = self.ground_y();
        if self.was_asleep {
            self.begin(Act::Wake);
        } else if self.mood < acts::LOW_MOOD || self.rng.chance(0.6) {
            self.begin(Act::Love);
        } else {
            self.spawn(
                Glyph::Bang,
                PAD_X as f32 + 7.0,
                PAD_TOP as f32 - 6.0,
                0.0,
                0.0,
                0.6,
            );
            self.pending = Air::Jump;
            self.begin(Act::Crouch);
        }
        self.refresh();
    }

    /// The mouse moved this many pixels over the pet without pressing;
    /// enough of it is petting.
    pub fn stroke(&mut self, distance: f32) {
        let busy = matches!(self.state, State::Held | State::Fall)
            || matches!(self.act, Some(Act::Love | Act::Crouch))
            || self.wall != 0;
        if busy || !distance.is_finite() {
            return;
        }
        self.stroked += distance.abs();
        if self.stroked > 2.5 * self.width {
            self.stroked = 0.0;
            self.begin(Act::Love);
            self.refresh();
        }
    }

    pub fn hat(&self) -> bool {
        self.hat
    }

    pub fn set_hat(&mut self, on: bool) {
        self.hat = on;
        self.refresh();
    }

    // ---- where he stands ----

    fn right_edge(&self) -> f32 {
        self.bounds.left.max(self.bounds.right - self.width)
    }

    /// Where the top of his box is when he stands on the floor.
    fn floor_y(&self) -> f32 {
        let surface = self
            .snow_profile
            .as_ref()
            .filter(|profile| (profile.floor - self.bounds.floor).abs() < 0.5)
            .and_then(|profile| profile.surface_at(self.x + self.width * 0.5))
            .unwrap_or(self.bounds.floor);
        (surface - self.height).max(self.bounds.top)
    }

    fn ground_y(&self) -> f32 {
        match self.support {
            Some(ledge) => ledge.y - self.height,
            None => self.floor_y(),
        }
    }

    /// How far left and right he can stand on a ledge with his feet on it.
    fn lane_of(&self, ledge: &Ledge) -> (f32, f32) {
        let low = self.bounds.left.max(ledge.left - 3.0 * self.unit);
        let high = self.right_edge().min(ledge.right - 13.0 * self.unit);
        (low, high)
    }

    /// How far left and right he can walk where he stands now.
    fn lane(&self) -> (f32, f32) {
        match self.support {
            Some(ledge) => {
                let (low, high) = self.lane_of(&ledge);
                if low <= high {
                    (low, high)
                } else {
                    (self.x, self.x)
                }
            }
            None => (self.bounds.left, self.right_edge()),
        }
    }

    fn centre(&self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    fn keep_ledges_that_fit(&mut self) {
        let mut kept = 0;
        for index in 0..self.ledge_count {
            let ledge = self.ledges[index];
            let sound = ledge.left.is_finite() && ledge.right.is_finite() && ledge.y.is_finite();
            let (low, high) = self.lane_of(&ledge);
            let headroom = ledge.y - self.height >= self.bounds.top;
            let above_floor = ledge.y <= self.bounds.floor - self.height * 0.5;
            if sound && high - low >= 2.0 * self.unit && headroom && above_floor {
                self.ledges[kept] = ledge;
                kept += 1;
            }
        }
        self.ledge_count = kept;
    }

    /// The ledge at this height that would hold him where he is.
    fn ledge_under(&self, y: f32) -> Option<Ledge> {
        self.ledges[..self.ledge_count]
            .iter()
            .copied()
            .find(|ledge| {
                let (low, high) = self.lane_of(ledge);
                (ledge.y - y).abs() < 0.5 && self.x >= low - 0.5 && self.x <= high + 0.5
            })
    }

    /// After the ledges changed: is the one under his feet still there?
    fn check_support(&mut self) {
        let Some(old) = self.support else { return };
        self.support = self.ledge_under(old.y);
        if self.support.is_none() && self.state != State::Held {
            self.say(Bubble::Bang, 0.7);
            self.drop_off(true);
        }
    }

    /// The ground is gone: fall from where he is.
    fn drop_off(&mut self, shocked: bool) {
        self.state = State::Fall;
        self.act = None;
        self.queue = [None; 3];
        self.goal = Goal::None;
        self.target_x = None;
        self.air = Air::Drop;
        self.air_t = 0.0;
        self.bounces = 0;
        self.vx = 0.0;
        self.vy = 0.0;
        self.support = None;
        self.air_ignore = None;
        self.air_shock = shocked;
        self.dizzy_pending = false;
    }

    // ---- states ----

    fn held(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        let vx = (self.x - self.hold_x) / dt;
        let vy = (self.y - self.hold_y) / dt;
        self.hold_x = self.x;
        self.hold_y = self.y;
        self.hold_vx += (vx - self.hold_vx) * 0.35;
        self.hold_vy += (vy - self.hold_vy) * 0.35;
        let swing = 400.0 * self.k;
        let direction = if vx > swing {
            1
        } else if vx < -swing {
            -1
        } else {
            0
        };
        if direction != 0 && direction != self.shake_dir {
            if self.shake_dir != 0 {
                self.shakes = self.shakes.saturating_add(1);
            }
            self.shake_dir = direction;
        }
    }

    fn fall(&mut self, dt: f32) {
        self.air_t += dt;
        let steps = (dt / PHYSICS_STEP).ceil().max(1.0);
        for _ in 0..steps as u32 {
            if self.fall_step(dt / steps) {
                break;
            }
        }
    }

    /// One step through the air; true once he has landed for good.
    fn fall_step(&mut self, dt: f32) -> bool {
        let before = self.y;
        self.vy += GRAVITY * self.k * dt;
        self.x += self.vx * dt;
        self.y += self.vy * dt;
        let right_edge = self.right_edge();
        if self.x < self.bounds.left {
            self.x = self.bounds.left;
            self.vx = self.vx.abs() * 0.5;
        } else if self.x > right_edge {
            self.x = right_edge;
            self.vx = -self.vx.abs() * 0.5;
        }
        if self.y < self.bounds.top {
            self.y = self.bounds.top;
            self.vy = self.vy.abs() * 0.3;
        }

        // Ledges only catch him on the way down, so he can jump up through one.
        let mut landing: Option<Ledge> = None;
        let snow_floor = self.floor_y();
        if self.vy > 0.0 {
            for ledge in &self.ledges[..self.ledge_count] {
                let level = ledge.y - self.height;
                if level > snow_floor + 0.01 {
                    continue;
                }
                let ignored = self.air_ignore.is_some_and(|y| (y - ledge.y).abs() < 0.5);
                let crossed = before <= level + 0.01 && self.y >= level;
                let (low, high) = self.lane_of(ledge);
                let higher = landing.is_none_or(|best| ledge.y < best.y);
                if !ignored && crossed && self.x >= low && self.x <= high && higher {
                    landing = Some(*ledge);
                }
            }
        }
        if landing.is_none() && self.y < self.floor_y() {
            return false;
        }

        self.support = landing;
        let impact = self.vy;
        self.y = self.ground_y();
        if impact > 500.0 * self.k {
            self.dust();
        }
        if self.air == Air::Throw && impact > 700.0 * self.k && self.bounces < 2 {
            self.bounces += 1;
            self.vy = -impact * 0.4;
            self.vx *= 0.7;
            self.support = None;
            return false;
        }
        self.vx = 0.0;
        self.vy = 0.0;
        self.land_left = LAND_TIME;
        self.facing = 0;
        self.air_ignore = None;
        self.air_shock = false;
        if self.dizzy_pending {
            self.dizzy_pending = false;
            self.begin(Act::Dizzy);
        } else if self.air == Air::Pounce {
            self.pounced();
        } else {
            self.idle(0.4, 1.5);
        }
        true
    }

    fn walk(&mut self, dt: f32) {
        self.paused = false;
        self.steer();
        if self.state != State::Walk {
            return;
        }
        let speed = self.k
            * match self.gait {
                Gait::Walk => WALK_SPEED,
                Gait::Run => RUN_SPEED,
                Gait::Moonwalk => MOONWALK_SPEED,
                Gait::Sneak => SNEAK_SPEED,
                Gait::Drag => DRAG_SPEED,
                Gait::Follow => (self.cursor_vx.abs() / self.k * 1.1).clamp(40.0, 150.0),
            };
        if !self.paused {
            self.x += f32::from(self.facing) * speed * dt;
        }
        let (low, high) = self.lane();
        if self.x <= low {
            self.x = low;
            if self.gait != Gait::Follow {
                self.facing = 1;
            }
        } else if self.x >= high {
            self.x = high;
            if self.gait != Gait::Follow {
                self.facing = -1;
            }
        }
        if self.gait == Gait::Run && !self.paused && self.every(0.22, dt, false) {
            let behind = if self.facing > 0 {
                PAD_X as f32 - 2.0
            } else {
                (PAD_X + sprites::WIDTH) as f32
            };
            self.spawn(Glyph::Dust, behind, self.feet_row(), 0.0, -2.0, 0.3);
        }
        if let Some(target) = self.target_x {
            if (target - self.x) * f32::from(self.facing) <= 0.0 {
                self.arrive();
                return;
            }
        }
        // Now and then a run with nowhere to be ends on his face.
        if self.gait == Gait::Run && self.goal == Goal::None && self.rng.chance(dt * 0.06) {
            self.begin(Act::Trip);
        }
    }

    fn blink(&mut self, dt: f32) {
        if self.blink_left > 0.0 {
            self.blink_left -= dt;
            return;
        }
        self.next_blink -= dt;
        if self.next_blink <= 0.0 {
            self.blink_left = BLINK_TIME;
            self.next_blink = self.rng.range(1.5, 4.5);
        }
    }

    /// Start an action, dropping whatever was planned after the last one.
    fn begin(&mut self, act: Act) {
        self.queue = [None; 3];
        self.start(act);
    }

    /// Start an action with others to follow it.
    fn chain(&mut self, first: Act, then: &[Act]) {
        self.begin(first);
        for (slot, &act) in self.queue.iter_mut().zip(then) {
            *slot = Some(act);
        }
    }

    fn start(&mut self, act: Act) {
        self.state = State::Act;
        self.act = Some(act);
        self.act_t = 0.0;
        self.act_n = 0;
        let (shortest, longest) = act.times();
        self.state_left = if longest > shortest {
            self.rng.range(shortest, longest)
        } else {
            shortest
        };
        self.gait = Gait::Walk;
        self.target_x = None;
        self.goal = Goal::None;
        if !act.on_wall() {
            self.wall = 0;
        }
        // Activity speech ends here; a release notice belongs to the app.
        if self.bubble != Bubble::Update {
            self.bubble_left = 0.0;
        }
        self.on_start(act);
    }

    fn idle(&mut self, shortest: f32, longest: f32) {
        self.gait = Gait::Walk;
        self.target_x = None;
        self.goal = Goal::None;
        self.wall = 0;
        if let Some(next) = self.queue[0] {
            self.queue = [self.queue[1], self.queue[2], None];
            self.start(next);
            return;
        }
        if self.seek_christmas_priority() {
            return;
        }
        if self.seek_toys() {
            return;
        }
        if self.seek_christmas() {
            return;
        }
        if self.music {
            self.start(Act::Dance);
            return;
        }
        self.state = State::Idle;
        self.act = None;
        self.state_left = self.rng.range(shortest, longest);
    }

    fn finish(&mut self) {
        match self.state {
            State::Idle => self.choose_next(),
            State::Walk => {
                if self.gait == Gait::Follow {
                    self.cool_follow = 10.0;
                }
                if self.gait == Gait::Run && self.goal == Goal::None && self.facing != 0 {
                    self.begin(Act::Skid);
                } else {
                    self.facing = self.rng.pick(&[self.facing, 0, 0]);
                    self.idle(1.0, 4.0);
                }
            }
            State::Act => self.finish_act(),
            State::Held | State::Fall => {}
        }
    }

    /// Leave the ground the way `pending` says.
    fn launch(&mut self) {
        let air = self.pending;
        self.state = State::Fall;
        self.act = None;
        self.air = air;
        self.air_t = 0.0;
        self.bounces = 0;
        self.air_shock = false;
        self.dizzy_pending = false;
        let run_up = f32::from(self.facing) * self.rng.range(40.0, 180.0);
        let (vx, vy) = match air {
            Air::Jump if self.seasonal_jump => (self.pending_vx, -JUMP_SPEED * 0.9),
            Air::Flip => (run_up, -JUMP_SPEED * 1.15),
            Air::Reach | Air::Ledge => (0.0, self.pending_vy),
            Air::Pounce => (self.pending_vx, self.pending_vy),
            Air::Hop => (self.pending_vx, -260.0),
            _ => (run_up, -JUMP_SPEED * self.rng.range(0.75, 1.0)),
        };
        self.vx = vx * self.k;
        self.vy = vy * self.k;
        self.air_time = 2.0 * -self.vy / (GRAVITY * self.k);
        self.air_ignore = if air == Air::Hop {
            self.support.map(|ledge| ledge.y)
        } else {
            None
        };
        self.support = None;
    }

    // ---- particles ----

    fn feet_row(&self) -> f32 {
        (PAD_TOP + sprites::HEIGHT) as f32 - 1.0
    }

    /// True on the tick where the action (or, with `in_act` false, the
    /// clock) passes another `period` seconds.
    fn every(&self, period: f32, dt: f32, in_act: bool) -> bool {
        if in_act {
            (self.act_t / period) as i32 != ((self.act_t - dt) / period) as i32
        } else {
            let period = f64::from(period);
            (self.clock / period) as i64 != ((self.clock - f64::from(dt)) / period) as i64
        }
    }

    /// True on the tick where the action passes this moment.
    fn passed(&self, moment: f32, dt: f32) -> bool {
        self.act_t >= moment && self.act_t - dt < moment
    }

    /// True on the tick where the action has this many seconds left.
    fn ending(&self, left: f32, dt: f32) -> bool {
        self.state_left <= left && self.state_left + dt > left
    }

    fn flick<T>(&self, period: f32, first: T, second: T) -> T {
        if (self.clock / f64::from(period)) as i64 % 2 == 0 {
            first
        } else {
            second
        }
    }

    fn snow(&mut self) {
        let falling = self.particles[..self.particle_count]
            .iter()
            .filter(|p| p.glyph == Glyph::Snow)
            .count();
        if falling < MAX_SNOW && self.particle_count < MAX_SIM {
            let x = self.rng.range(0.0, sprites::CANVAS_W as f32 - 1.0);
            let vx = self.rng.range(-1.5, 1.5);
            let vy = self.rng.range(6.0, 9.0);
            self.particles[self.particle_count] = Particle {
                glyph: Glyph::Snow,
                x,
                y: 0.0,
                vx,
                vy,
                pull: 0.0,
                life: 3.6,
            };
            self.particle_count += 1;
        }
    }

    /// A particle above or beside the head; it starts above the hat, not behind it.
    fn spawn(&mut self, glyph: Glyph, x: f32, y: f32, vx: f32, vy: f32, life: f32) {
        let lift = if self.hat && glyph != Glyph::Dust {
            sprites::HAT_ROWS as f32 - 1.0
        } else {
            0.0
        };
        self.spawn_low(glyph, x, y - lift, vx, vy, 0.0, life);
    }

    /// A particle exactly where asked, with a downward pull.
    #[allow(clippy::too_many_arguments)]
    fn spawn_low(&mut self, glyph: Glyph, x: f32, y: f32, vx: f32, vy: f32, pull: f32, life: f32) {
        if self.particle_count < MAX_SIM - MAX_SNOW {
            self.particles[self.particle_count] = Particle {
                glyph,
                x,
                y,
                vx,
                vy,
                pull,
                life,
            };
            self.particle_count += 1;
        }
    }

    fn dust(&mut self) {
        let feet = self.feet_row();
        self.spawn(Glyph::Dust, PAD_X as f32 - 2.0, feet, -8.0, 0.0, 0.3);
        self.spawn(
            Glyph::Dust,
            (PAD_X + sprites::WIDTH) as f32,
            feet,
            8.0,
            0.0,
            0.3,
        );
    }

    fn tick_particles(&mut self, dt: f32, moved_x: f32, moved_y: f32) {
        // Particles stay where they were on the screen while the pet moves away.
        let shift_x = moved_x / self.unit;
        let shift_y = moved_y / self.unit;
        let mut kept = 0;
        for index in 0..self.particle_count {
            let mut particle = self.particles[index];
            particle.life -= dt;
            particle.vy += particle.pull * dt;
            particle.x += particle.vx * dt - shift_x;
            particle.y += particle.vy * dt - shift_y;
            if particle.life > 0.0 {
                self.particles[kept] = particle;
                kept += 1;
            }
        }
        self.particle_count = kept;
    }

    /// Announce a newer release when the pet can show an unobstructed bubble.
    pub fn notify_update(&mut self) -> bool {
        if self.bubble_left > 0.0
            || self.pat.active()
            || matches!(self.state, State::Held | State::Fall)
            || self.wall != 0
            || self.act == Some(Act::Nap)
        {
            return false;
        }
        self.say(Bubble::Update, 8.0);
        self.refresh();
        true
    }

    fn say(&mut self, bubble: Bubble, seconds: f32) {
        if self.bubble == Bubble::Update && self.bubble_left > 0.0 {
            return;
        }
        self.bubble = bubble;
        self.bubble_left = seconds;
    }

    // ---- what to draw ----

    /// Bring `view` up to date with everything else.
    fn refresh(&mut self) {
        let look = self.look();
        let facing = look.eye.unwrap_or_else(|| self.eye_dir());
        let mid_flip = self.state == State::Fall
            && self.air == Air::Flip
            && self.air_t > 0.25 * self.air_time
            && self.air_t < 0.75 * self.air_time;
        let cell = |value: f32| value.round().clamp(-100.0, 100.0) as i8;

        let mut specks = [Speck::default(); MAX_PARTICLES];
        for (speck, particle) in specks
            .iter_mut()
            .zip(&self.particles[..self.particle_count])
        {
            *speck = Speck {
                glyph: particle.glyph,
                x: cell(particle.x),
                y: cell(particle.y),
            };
        }
        let mut used = self.particle_count;
        for extra in self.juggled() {
            if used < MAX_PARTICLES && extra.glyph != Glyph::None {
                specks[used] = extra;
                used += 1;
            }
        }

        let wears_hat = self.wears_hat();
        let view = &mut self.view;
        view.pose = look.pose;
        view.facing = facing;
        view.dx = look.dx;
        view.dy = look.dy;
        view.flip = look.flip || mid_flip;
        view.tilt = look.tilt;
        view.mouth = look.mouth;
        view.item = look.item;
        view.item_frame = look.frame;
        view.pat = self.pat.frame();
        view.bubble = if self.bubble_left > 0.0 && !self.pat.active() {
            self.bubble
        } else {
            Bubble::None
        };
        view.hat = wears_hat;
        view.headphones = self.music;
        view.snowball = if self.act == Some(Act::Seasonal(crate::seasonal::PetAction::SnowRide))
            && self.state == State::Act
        {
            1 + (self.act_t / 0.12) as u8 % 4
        } else {
            0
        };
        view.leaf_crown = self.act == Some(Act::Seasonal(crate::seasonal::PetAction::Royal))
            && self.state == State::Act;
        view.particles = specks;
    }
}

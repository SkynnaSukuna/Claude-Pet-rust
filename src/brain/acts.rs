//! The pet's actions: how long each lasts, what happens during it, and how
//! he chooses what to do next.

use super::{Air, Brain, Gait, Goal, Ledge, State, GRAVITY, LAND_TIME, MAX_RISE, RUN_SPEED};
use crate::sprites::{self, Bubble, Glyph, PropKind, PAD_TOP, PAD_X};

/// Rows a second that rain falls.
const RAIN_SPEED: f32 = 45.0;

pub(super) const LOW_MOOD: f32 = 0.25;
pub(super) const HIGH_MOOD: f32 = 0.75;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(super) enum Act {
    Wave,
    Look,
    Sit,
    Sleep,
    Wake,
    Stretch,
    Spin,
    Crouch,
    Peek,
    Love,
    Dizzy,
    Think,
    Cheer,
    Tap,
    Hum,
    Dance,
    Sneeze,
    Yawn,
    Hiccup,
    Trip,
    Skid,
    DoubleTake,
    Roll,
    Cartwheel,
    Pushups,
    Bow,
    Juggle,
    Gum,
    Read,
    Phone,
    Doze,
    Stargaze,
    /// Watching a butterfly.
    Watch,
    Plant,
    Shiver,
    /// Catching a snowflake.
    Catch,
    /// The deep sleep while the user is away.
    Nap,
    Laptop,
    Sweat,
    /// Sitting down worn out, with the low-battery sign.
    Tired,
    Duck,
    Sulk,
    Sigh,
    /// Happy little hops with hearts.
    Skip,
    Jacks,
    /// Waving with a "hi!".
    Greet,
    Eat,
    /// A short reaction to one of the Christmas decorations.
    Christmas(crate::christmas::DecorationId),
    /// Working with seasonal material or riding a seasonal toy.
    Seasonal(crate::seasonal::PetAction),
    /// Opening a gift.
    Open,
    Kick,
    /// Looking up at something still on its way down.
    Await,
    /// Sitting on the edge of a ledge, legs swinging.
    Dangle,
    Climb,
    Hang,
    Slide,
    Fireworks,
    /// Looking up as the hour strikes.
    Chime,
    Coffee,
    Balloon,
    Yoyo,
    /// Skipping rope.
    Rope,
    Weights,
    Hoop,
    /// A shower passes and he has an umbrella for it.
    Umbrella,
    /// Blowing soap bubbles.
    Bubbles,
    Meditate,
    /// Taking a picture of whoever is at the screen.
    Photo,
    Fish,
    Skate,
    /// Keeping still with a bird on his head.
    Perch,
    /// Shaking his tail before a pounce.
    Wiggle,
    /// Stroking the cat.
    Stroke,
    /// Hide and seek behind the edge of the screen.
    Hide,
}

const FOREVER: (f32, f32) = (f32::INFINITY, f32::INFINITY);

impl Act {
    /// How long the action lasts, in seconds (shortest, longest).
    pub(super) fn times(self) -> (f32, f32) {
        match self {
            Act::Wave => (1.4, 2.4),
            Act::Look => (2.2, 2.2),
            Act::Sit => (3.0, 7.0),
            Act::Sleep => (15.0, 45.0),
            Act::Wake => (0.5, 0.5),
            Act::Stretch => (1.4, 1.4),
            Act::Spin => (0.72, 0.72),
            Act::Crouch => (0.14, 0.14),
            Act::Peek => (PEEK_TIME, PEEK_TIME),
            Act::Love => (1.6, 1.6),
            Act::Dizzy => (1.8, 2.6),
            Act::Think => (1.8, 2.6),
            Act::Cheer => (1.0, 1.0),
            Act::Tap => (1.5, 2.5),
            Act::Hum => (4.0, 8.0),
            Act::Dance | Act::Nap | Act::Climb | Act::Slide | Act::Perch => FOREVER,
            Act::Wiggle => (0.7, 0.7),
            Act::Stroke => (2.4, 2.4),
            Act::Hide => (HIDE_BACK + 0.9, HIDE_BACK + 0.9),
            Act::Sneeze => (1.3, 1.3),
            Act::Yawn => (1.6, 1.6),
            Act::Hiccup => (2.6, 3.6),
            Act::Trip => (1.3, 1.3),
            Act::Skid => (SKID_TIME, SKID_TIME),
            Act::DoubleTake => (1.6, 1.6),
            Act::Roll => (0.96, 0.96),
            Act::Cartwheel => (1.28, 1.28),
            Act::Pushups => (3.2, 4.8),
            Act::Bow => (1.3, 1.3),
            Act::Juggle => (3.0, 4.5),
            Act::Gum => (GUM_POP + 0.8, GUM_POP + 0.8),
            Act::Read => (5.0, 9.0),
            Act::Phone => (4.0, 7.0),
            Act::Doze => (3.4, 5.1),
            Act::Stargaze => (6.0, 8.0),
            Act::Watch => (6.0, 10.0),
            Act::Plant => (2.4, 2.4),
            Act::Shiver => (1.8, 1.8),
            Act::Catch => (1.8, 1.8),
            Act::Laptop => (8.0, 14.0),
            Act::Sweat => (3.2, 3.2),
            Act::Tired => (3.0, 5.0),
            Act::Duck => (1.0, 1.0),
            Act::Sulk => (8.0, 14.0),
            Act::Sigh => (1.8, 1.8),
            Act::Skip => (1.35, 1.35),
            Act::Jacks => (2.4, 2.4),
            Act::Greet => (1.6, 2.2),
            Act::Eat => (EAT_TIME + 1.2, EAT_TIME + 1.2),
            Act::Christmas(_) => (4.5, 4.5),
            Act::Seasonal(
                crate::seasonal::PetAction::Swing | crate::seasonal::PetAction::Slide,
            ) => (12.0, 12.0),
            Act::Seasonal(
                crate::seasonal::PetAction::Tribute
                | crate::seasonal::PetAction::SkyWatch
                | crate::seasonal::PetAction::Royal,
            ) => (10.0, 10.0),
            Act::Seasonal(crate::seasonal::PetAction::SnowEscape) => (1.8, 1.8),
            Act::Seasonal(crate::seasonal::PetAction::Sad) => (0.85, 0.85),
            Act::Seasonal(_) => (1.3, 1.3),
            Act::Open => (2.4, 2.4),
            Act::Kick => (0.3, 0.3),
            Act::Await => (0.4, 0.4),
            Act::Dangle => (4.0, 8.0),
            Act::Hang => (2.0, 4.0),
            Act::Fireworks => (4.0, 4.0),
            Act::Chime => (1.6, 1.6),
            Act::Coffee => (6.0, 10.0),
            Act::Balloon => (4.0, 6.0),
            Act::Yoyo => (3.6, 5.4),
            Act::Rope => (3.2, 4.8),
            Act::Weights => (LIFTS_END + 1.2, LIFTS_END + 1.2),
            Act::Hoop => (3.5, 5.5),
            Act::Umbrella => (5.0, 7.0),
            Act::Bubbles => (4.0, 6.0),
            Act::Meditate => (6.0, 10.0),
            Act::Photo => (2.6, 2.6),
            Act::Fish => (6.0, 11.0),
            Act::Skate => (2.6, 4.0),
        }
    }

    /// Done while clinging to a side of the screen.
    pub(super) fn on_wall(self) -> bool {
        matches!(self, Act::Climb | Act::Hang | Act::Slide)
    }

    /// So still that a slow tick shows it just as well.
    pub(super) fn is_restful(self) -> bool {
        matches!(
            self,
            Act::Sit
                | Act::Sleep
                | Act::Nap
                | Act::Read
                | Act::Sulk
                | Act::Tired
                | Act::Stargaze
                | Act::Dangle
                | Act::Coffee
                | Act::Meditate
                | Act::Fish
                | Act::Perch
        )
    }

    /// Light enough to drop when something catches his eye.
    fn is_light(self) -> bool {
        matches!(
            self,
            Act::Sit
                | Act::Look
                | Act::Think
                | Act::Tap
                | Act::Read
                | Act::Phone
                | Act::Stargaze
                | Act::Doze
                | Act::Dangle
                | Act::Chime
                | Act::Coffee
                | Act::Meditate
                | Act::Fish
                | Act::Perch
        )
    }
}

pub(super) const PEEK_TIME: f32 = 3.2;
pub(super) const SKID_TIME: f32 = 0.45;
pub(super) const GUM_POP: f32 = 2.6;
pub(super) const EAT_TIME: f32 = 2.2;
pub(super) const TRIP_FALL: f32 = 0.25;
pub(super) const SNEEZE_AT: f32 = 0.6;
pub(super) const PLANT_AT: f32 = 1.2;
pub(super) const OPEN_AT: f32 = 1.0;
pub(super) const STAR_AT: f32 = 2.2;
pub(super) const DOZE_CYCLE: f32 = 1.7;
pub(super) const DOZE_JOLT: f32 = 1.2;
pub(super) const HICCUP_EVERY: f32 = 0.8;
pub(super) const LIFT_TIME: f32 = 1.2;
pub(super) const LIFTS_END: f32 = 3.0 * LIFT_TIME;
pub(super) const SIP_EVERY: f32 = 3.0;
pub(super) const SIP_TIME: f32 = 0.8;
pub(super) const UMBRELLA_AT: f32 = 1.0;
pub(super) const SHUTTER_AT: f32 = 1.2;
/// Seconds before the end of fishing that the float dips, and that the
/// fish is out of the water.
pub(super) const BITE_LEFT: f32 = 2.2;
pub(super) const CATCH_LEFT: f32 = 1.5;
/// Seconds before the end that a balloon is let go, or bursts.
pub(super) const BALLOON_LEFT: f32 = 0.6;
/// When he is back from behind the edge of the screen.
pub(super) const HIDE_BACK: f32 = 5.6;
pub(super) const OLLIE_AT: f32 = 1.0;
pub(super) const OLLIE_TIME: f32 = 0.4;

/// Something the pet can be asked, or can decide, to do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Cmd {
    Walk(Gait),
    Chase,
    Jump,
    Flip,
    Act(Act),
    Ball,
    Cookie,
    Gift,
    Butterfly,
    Bird,
    Cat,
    /// Go to a side of the screen and hide behind it.
    Hide,
    /// Jump up onto a ledge nearby.
    Ledge,
    HopDown,
    Climb,
}

/// Every name `do_action` knows.
pub(super) const COMMANDS: &[(&str, Cmd)] = &[
    ("walk", Cmd::Walk(Gait::Walk)),
    ("run", Cmd::Walk(Gait::Run)),
    ("moonwalk", Cmd::Walk(Gait::Moonwalk)),
    ("sneak", Cmd::Walk(Gait::Sneak)),
    ("drag", Cmd::Walk(Gait::Drag)),
    ("chase", Cmd::Chase),
    ("jump", Cmd::Jump),
    ("flip", Cmd::Flip),
    ("dance", Cmd::Act(Act::Hum)),
    ("hum", Cmd::Act(Act::Hum)),
    ("wave", Cmd::Act(Act::Wave)),
    ("look", Cmd::Act(Act::Look)),
    ("sit", Cmd::Act(Act::Sit)),
    ("sleep", Cmd::Act(Act::Sleep)),
    ("wake", Cmd::Act(Act::Wake)),
    ("stretch", Cmd::Act(Act::Stretch)),
    ("spin", Cmd::Act(Act::Spin)),
    ("crouch", Cmd::Act(Act::Crouch)),
    ("peek", Cmd::Act(Act::Peek)),
    ("love", Cmd::Act(Act::Love)),
    ("dizzy", Cmd::Act(Act::Dizzy)),
    ("think", Cmd::Act(Act::Think)),
    ("cheer", Cmd::Act(Act::Cheer)),
    ("tap", Cmd::Act(Act::Tap)),
    ("sneeze", Cmd::Act(Act::Sneeze)),
    ("yawn", Cmd::Act(Act::Yawn)),
    ("hiccup", Cmd::Act(Act::Hiccup)),
    ("trip", Cmd::Act(Act::Trip)),
    ("skid", Cmd::Act(Act::Skid)),
    ("doubletake", Cmd::Act(Act::DoubleTake)),
    ("roll", Cmd::Act(Act::Roll)),
    ("cartwheel", Cmd::Act(Act::Cartwheel)),
    ("pushups", Cmd::Act(Act::Pushups)),
    ("bow", Cmd::Act(Act::Bow)),
    ("juggle", Cmd::Act(Act::Juggle)),
    ("gum", Cmd::Act(Act::Gum)),
    ("read", Cmd::Act(Act::Read)),
    ("phone", Cmd::Act(Act::Phone)),
    ("doze", Cmd::Act(Act::Doze)),
    ("stargaze", Cmd::Act(Act::Stargaze)),
    ("plant", Cmd::Act(Act::Plant)),
    ("shiver", Cmd::Act(Act::Shiver)),
    ("catch", Cmd::Act(Act::Catch)),
    ("nap", Cmd::Act(Act::Nap)),
    ("laptop", Cmd::Act(Act::Laptop)),
    ("sweat", Cmd::Act(Act::Sweat)),
    ("tired", Cmd::Act(Act::Tired)),
    ("duck", Cmd::Act(Act::Duck)),
    ("sulk", Cmd::Act(Act::Sulk)),
    ("sigh", Cmd::Act(Act::Sigh)),
    ("skip", Cmd::Act(Act::Skip)),
    ("jacks", Cmd::Act(Act::Jacks)),
    ("greet", Cmd::Act(Act::Greet)),
    ("fireworks", Cmd::Act(Act::Fireworks)),
    ("dangle", Cmd::Act(Act::Dangle)),
    ("coffee", Cmd::Act(Act::Coffee)),
    ("balloon", Cmd::Act(Act::Balloon)),
    ("yoyo", Cmd::Act(Act::Yoyo)),
    ("rope", Cmd::Act(Act::Rope)),
    ("weights", Cmd::Act(Act::Weights)),
    ("hoop", Cmd::Act(Act::Hoop)),
    ("umbrella", Cmd::Act(Act::Umbrella)),
    ("bubbles", Cmd::Act(Act::Bubbles)),
    ("meditate", Cmd::Act(Act::Meditate)),
    ("photo", Cmd::Act(Act::Photo)),
    ("fish", Cmd::Act(Act::Fish)),
    ("skate", Cmd::Act(Act::Skate)),
    ("ball", Cmd::Ball),
    ("cookie", Cmd::Cookie),
    ("gift", Cmd::Gift),
    ("butterfly", Cmd::Butterfly),
    ("bird", Cmd::Bird),
    ("cat", Cmd::Cat),
    ("hide", Cmd::Hide),
    ("stroke", Cmd::Act(Act::Stroke)),
    ("ledge", Cmd::Ledge),
    ("hopdown", Cmd::HopDown),
    ("climb", Cmd::Climb),
];

impl Brain {
    /// The labels and names for the "Do" menu: (label, name for `do_action`).
    pub fn menu_actions() -> &'static [(&'static str, &'static str)] {
        &[
            ("Throw a ball", "ball"),
            ("Give a cookie", "cookie"),
            ("Give a gift", "gift"),
            ("Call a bird", "bird"),
            ("Call a cat", "cat"),
            ("Dance", "hum"),
            ("Jump", "jump"),
            ("Flip", "flip"),
            ("Spin", "spin"),
            ("Cartwheel", "cartwheel"),
            ("Roll", "roll"),
            ("Wave", "wave"),
            ("Run", "run"),
            ("Moonwalk", "moonwalk"),
            ("Peek", "peek"),
            ("Stretch", "stretch"),
            ("Push-ups", "pushups"),
            ("Climb the wall", "climb"),
            ("Hide and seek", "hide"),
            ("Juggle", "juggle"),
            ("Bubble gum", "gum"),
            ("Blow bubbles", "bubbles"),
            ("Balloon", "balloon"),
            ("Yo-yo", "yoyo"),
            ("Jump rope", "rope"),
            ("Hula hoop", "hoop"),
            ("Skateboard", "skate"),
            ("Lift weights", "weights"),
            ("Go fishing", "fish"),
            ("Take a photo", "photo"),
            ("Umbrella", "umbrella"),
            ("Plant a flower", "plant"),
            ("Coffee break", "coffee"),
            ("Meditate", "meditate"),
            ("Read", "read"),
            ("Sit", "sit"),
            ("Sleep", "sleep"),
        ]
    }

    /// How the "Do" menu is split up: each group's title and how many of
    /// `menu_actions`, in order, belong to it.
    pub fn menu_groups() -> &'static [(&'static str, usize)] {
        &[
            ("Give and call", 5),
            ("Moves", 14),
            ("Play", 13),
            ("Rest", 5),
        ]
    }

    /// Start an action by name. False if the pet can't right now.
    pub fn do_action(&mut self, name: &str) -> bool {
        let Some(&(_, cmd)) = COMMANDS.iter().find(|(known, _)| *known == name) else {
            return false;
        };
        let done = self.perform(cmd);
        self.refresh();
        done
    }

    pub(super) fn perform(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Ball => return self.throw_ball(),
            Cmd::Cookie => return self.drop_cookie(),
            Cmd::Gift => return self.drop_gift(),
            Cmd::Butterfly => return self.release_butterfly(),
            Cmd::Bird => return self.call_bird(),
            Cmd::Cat => return self.call_cat(),
            _ => {}
        }
        if matches!(self.state, State::Held | State::Fall) || self.wall != 0 {
            return false;
        }
        match cmd {
            Cmd::Walk(gait) => self.stroll(gait),
            Cmd::Chase => {
                self.stroll(Gait::Walk);
                if let Some((cursor_x, _)) = self.cursor {
                    let (low, high) = self.lane();
                    let target = (cursor_x - self.width / 2.0).max(low).min(high);
                    self.target_x = Some(target);
                    self.goal = Goal::Cheer;
                    self.facing = if target >= self.x { 1 } else { -1 };
                    self.gait = Gait::Run;
                    self.state_left = 8.0;
                }
            }
            Cmd::Jump | Cmd::Flip => {
                self.pending = if cmd == Cmd::Flip {
                    Air::Flip
                } else {
                    Air::Jump
                };
                self.begin(Act::Crouch);
            }
            Cmd::Act(act) => {
                let able = match act {
                    Act::Dangle => self.support.is_some(),
                    Act::Plant => self.support.is_none() && self.find(PropKind::Flower).is_none(),
                    _ => true,
                };
                if !able {
                    return false;
                }
                self.begin(act);
            }
            Cmd::Ledge => return self.seek_ledge(),
            Cmd::HopDown => {
                if self.support.is_none() {
                    return false;
                }
                let side = self.rng.side();
                self.hop_down(side);
            }
            Cmd::Climb => return self.seek_wall(),
            Cmd::Hide => return self.seek_edge(),
            Cmd::Ball | Cmd::Cookie | Cmd::Gift | Cmd::Butterfly | Cmd::Bird | Cmd::Cat => {}
        }
        true
    }

    fn stroll(&mut self, gait: Gait) {
        self.queue = [None; 3];
        self.state = State::Walk;
        self.act = None;
        self.gait = gait;
        self.goal = Goal::None;
        self.target_x = None;
        self.facing = self.rng.side();
        self.state_left = match gait {
            Gait::Run => self.rng.range(1.0, 2.5),
            Gait::Moonwalk | Gait::Sneak => self.rng.range(2.0, 4.0),
            _ => self.rng.range(2.0, 6.0),
        };
    }

    /// Light enough on his feet to turn to something new.
    pub(super) fn calm(&self) -> bool {
        match self.state {
            State::Idle => true,
            State::Walk => self.goal == Goal::None,
            State::Act => self.act.is_some_and(Act::is_light),
            State::Held | State::Fall => false,
        }
    }

    pub(super) fn choose_next(&mut self) {
        if self.seek_christmas_priority() {
            return;
        }
        if self.seek_toys() {
            return;
        }
        if self.seek_christmas() {
            return;
        }
        let mut table = [(Cmd::Jump, 0.0f32); 96];
        let mut count = 0;
        let mut add = |cmd: Cmd, weight: f32| {
            if weight > 0.0 {
                table[count] = (cmd, weight);
                count += 1;
            }
        };
        let act = Cmd::Act;
        let senses = self.senses;
        let low = self.mood < LOW_MOOD;
        let high = self.mood > HIGH_MOOD;
        let tired = senses.battery_low;
        let on_ledge = self.support.is_some();
        let bouncy = if low || tired { 0.3 } else { 1.0 };
        let glad = if high { 1.0 } else { 0.0 };

        add(
            Cmd::Walk(if low || tired { Gait::Drag } else { Gait::Walk }),
            30.0,
        );
        add(Cmd::Walk(Gait::Run), 6.0 * bouncy);
        add(Cmd::Walk(Gait::Moonwalk), 2.0 * bouncy);
        add(Cmd::Walk(Gait::Sneak), 3.0);
        add(Cmd::Jump, (8.0 + 6.0 * glad) * bouncy);
        add(Cmd::Flip, (4.0 + 3.0 * glad) * bouncy);
        add(act(Act::Wave), 5.0 + 4.0 * glad);
        add(act(Act::Look), 7.0);
        add(act(Act::Sit), if self.night { 10.0 } else { 5.0 });
        add(act(Act::Sleep), if self.night { 14.0 } else { 2.0 });
        add(act(Act::Stretch), 5.0);
        add(act(Act::Spin), 4.0 * bouncy);
        add(act(Act::Peek), 3.0);
        add(act(Act::Think), 4.0);
        add(act(Act::Tap), if senses.typing { 10.0 } else { 4.0 });
        add(act(Act::Hum), (4.0 + 4.0 * glad) * bouncy);

        add(act(Act::Sneeze), 2.0);
        add(act(Act::Hiccup), 1.5);
        add(act(Act::DoubleTake), 3.0);
        add(act(Act::Roll), 2.5 * bouncy);
        add(act(Act::Cartwheel), (2.5 + 2.0 * glad) * bouncy);
        add(act(Act::Pushups), 2.0 * bouncy);
        add(act(Act::Bow), 2.0);
        add(act(Act::Juggle), 2.5 * bouncy);
        add(act(Act::Gum), 2.5);
        add(act(Act::Read), 2.5);
        add(act(Act::Phone), 2.5);
        add(act(Act::Jacks), 2.0 * bouncy);
        add(act(Act::Skip), 6.0 * glad);
        add(act(Act::Sulk), if low { 30.0 } else { 0.0 });
        add(act(Act::Sigh), if low { 10.0 } else { 0.0 });
        add(act(Act::Tired), if tired { 10.0 } else { 0.0 });
        add(
            act(Act::Laptop),
            if senses.typing || senses.dsh_working {
                9.0
            } else {
                0.0
            },
        );

        add(
            act(Act::Coffee),
            if (6..11).contains(&senses.hour) {
                6.0
            } else {
                2.0
            },
        );
        add(act(Act::Balloon), 2.0 + 2.0 * glad);
        add(act(Act::Yoyo), 2.5);
        add(act(Act::Rope), 2.5 * bouncy);
        add(act(Act::Weights), 2.0 * bouncy);
        add(act(Act::Hoop), 2.5 * bouncy);
        add(act(Act::Umbrella), 1.5);
        add(act(Act::Bubbles), 2.5);
        add(act(Act::Meditate), if self.night { 4.0 } else { 2.0 });
        add(
            act(Act::Photo),
            if self.cursor.is_some() { 2.0 } else { 0.5 },
        );
        add(act(Act::Fish), if on_ledge { 4.0 } else { 2.5 });
        add(act(Act::Skate), if on_ledge { 0.0 } else { 2.5 * bouncy });
        if self.find(PropKind::Cat).is_none() {
            add(Cmd::Cat, 2.0);
        }
        if !on_ledge {
            add(Cmd::Hide, 2.5);
        }
        if self.night {
            add(act(Act::Doze), 8.0);
            add(act(Act::Stargaze), 6.0);
        } else {
            if self.find(PropKind::Butterfly).is_none() {
                add(Cmd::Butterfly, 1.5);
            }
            if self.find(PropKind::Bird).is_none() {
                add(Cmd::Bird, 3.0);
            }
        }
        if self.wears_hat() {
            add(act(Act::Shiver), 4.0);
            add(act(Act::Catch), 4.0);
            if self.find(PropKind::Gift).is_none() {
                add(Cmd::Gift, 0.5);
            }
        }
        if on_ledge {
            add(act(Act::Dangle), 8.0);
            add(Cmd::HopDown, 9.0);
        } else {
            add(Cmd::Climb, 2.0 * bouncy);
            if self.find(PropKind::Flower).is_none() {
                add(act(Act::Plant), 1.5);
            }
        }
        if self.ledge_count > 0 {
            add(Cmd::Ledge, 5.0 * bouncy);
        }
        if let Some((cursor_x, _)) = self.cursor {
            add(Cmd::Chase, 7.0 * bouncy);
            if (cursor_x - self.x).abs() < self.width * 4.0 {
                add(act(Act::Wave), 6.0);
            }
        }

        let total: f32 = table[..count].iter().map(|(_, weight)| weight).sum();
        let mut roll = self.rng.unit() * total;
        let mut chosen = table[0].0;
        for &(cmd, weight) in &table[..count] {
            chosen = cmd;
            if roll < weight {
                break;
            }
            roll -= weight;
        }
        // Before lying down for the night he yawns.
        if chosen == act(Act::Sleep) {
            self.chain(Act::Yawn, &[Act::Sleep]);
        } else if !self.perform(chosen) {
            self.stroll(Gait::Walk);
        }
    }

    /// What happens the moment an action starts.
    pub(super) fn on_start(&mut self, act: Act) {
        let (left, top) = (PAD_X as f32, PAD_TOP as f32);
        match act {
            Act::Think => {
                let life = self.state_left.min(1.6);
                self.spawn(Glyph::Ask, left + 6.0, top - 6.0, 0.0, 0.0, life);
            }
            Act::Wake => self.spawn(Glyph::Bang, left + 7.0, top - 6.0, 0.0, 0.0, 0.5),
            Act::Dance => self.start_dance(false),
            Act::Hum => self.start_dance(true),
            Act::Love => {
                self.care(0.12);
                if self.mood > HIGH_MOOD && self.rng.chance(0.4) {
                    self.say(Bubble::Heart, 1.4);
                }
            }
            Act::Roll
            | Act::Cartwheel
            | Act::Skid
            | Act::Trip
            | Act::DoubleTake
            | Act::Sneeze
            | Act::Plant
            | Act::Sigh
            | Act::Skate
                if self.facing == 0 =>
            {
                self.facing = self.rng.side();
            }
            Act::Nap => self.say(Bubble::Zzz, 2.5),
            Act::Shiver => self.say(Bubble::Brr, 1.5),
            Act::Tired => self.say(Bubble::Battery, 3.0),
            Act::Sulk => self.say(Bubble::Dots, 2.0),
            Act::Greet => self.say(Bubble::Hi, 1.5),
            Act::Juggle | Act::Rope => self.act_n = u8::from(self.rng.chance(0.25)),
            // Now and then the balloon bursts, and the fish don't bite.
            Act::Balloon | Act::Fish => self.act_n = u8::from(self.rng.chance(0.3)),
            Act::Meditate => self.say(Bubble::Om, 2.0),
            Act::Laptop => self.typing_quiet = 0.0,
            Act::Catch => {
                let lift = if self.wears_hat() {
                    sprites::HAT_ROWS as f32
                } else {
                    0.0
                };
                self.spawn_low(
                    Glyph::Snow,
                    left + 7.5,
                    top - 10.0 - lift,
                    0.0,
                    16.0,
                    0.0,
                    0.55,
                );
            }
            Act::Christmas(id) => self.christmas_started(id),
            Act::Kick => self.kick_ball(),
            Act::Eat => self.face_prop(PropKind::Cookie),
            Act::Open => self.face_prop(PropKind::Gift),
            _ => {}
        }
    }

    /// What happens while an action runs.
    pub(super) fn act_tick(&mut self, dt: f32) {
        self.act_t += dt;
        let Some(act) = self.act else { return };
        let t = self.act_t;
        let (left, top) = (PAD_X as f32, PAD_TOP as f32);
        let dir = f32::from(self.facing);
        // The column just in front of him, the way he faces.
        let front = if self.facing >= 0 {
            left + sprites::WIDTH as f32 - 1.0
        } else {
            left - 1.0
        };
        let feet = self.feet_row();
        match act {
            Act::Sleep if self.every(1.3, dt, true) => {
                self.spawn(Glyph::Zzz, left + 13.0, top, 1.5, -3.5, 2.2);
            }
            Act::Nap if self.every(1.6, dt, true) => {
                self.spawn_low(Glyph::Zzz, left + 13.0, top + 1.0, 1.5, -3.5, 0.0, 2.2);
            }
            Act::Love if self.every(0.3, dt, true) => {
                let x = left + self.rng.range(0.0, 11.0);
                self.spawn(Glyph::Heart, x, top - 6.0, 0.0, -6.0, 1.0);
            }
            Act::Dizzy if self.every(0.35, dt, true) => {
                let side = f32::from(self.rng.side());
                let x = left + self.rng.range(2.0, 11.0);
                self.spawn(Glyph::Star, x, top - 3.0, 6.0 * side, 0.0, 0.5);
            }
            Act::Sneeze if self.passed(SNEEZE_AT, dt) => {
                self.x -= dir * 2.0 * self.unit;
                self.spawn_low(Glyph::Puff, front, top + 4.0, dir * 12.0, 0.0, 0.0, 0.45);
            }
            Act::Hiccup if t >= HICCUP_EVERY && self.every(HICCUP_EVERY, dt, true) => {
                if t < 2.0 * HICCUP_EVERY {
                    self.say(Bubble::Hic, 0.6);
                }
            }
            Act::Trip => {
                if t < TRIP_FALL {
                    self.x += dir * RUN_SPEED * 0.6 * self.k * dt;
                } else if t < 0.6 {
                    self.x += dir * 60.0 * self.k * dt;
                }
                if self.passed(TRIP_FALL, dt) {
                    self.dust();
                    self.spawn(Glyph::Star, left + 6.0, top + 1.0, dir * 4.0, -5.0, 0.6);
                }
            }
            Act::Skid => {
                let slowing = (1.0 - t / SKID_TIME).max(0.0);
                self.x += dir * RUN_SPEED * self.k * slowing * dt;
                if self.every(0.09, dt, true) {
                    self.spawn_low(Glyph::Dust, front, feet, dir * 7.0, -1.0, 0.0, 0.3);
                }
            }
            Act::DoubleTake if self.passed(0.9, dt) => {
                self.spawn(Glyph::Bang, left + 7.0, top - 6.0, 0.0, 0.0, 0.5);
            }
            Act::Roll | Act::Cartwheel => {
                let speed = if act == Act::Roll { 150.0 } else { 110.0 };
                self.x += dir * speed * self.k * dt;
                let (low, high) = self.lane();
                if self.x <= low || self.x >= high {
                    self.facing = if self.x <= low { 1 } else { -1 };
                }
            }
            Act::Pushups if self.every(1.6, dt, true) => {
                self.spawn_low(Glyph::Drop, left + 14.0, top + 3.0, 2.0, 0.0, 30.0, 0.5);
            }
            Act::Gum if self.passed(GUM_POP, dt) => {
                self.spawn_low(Glyph::Pop, left + 5.5, top + 2.0, 0.0, 0.0, 0.0, 0.22);
                for side in [-1.0, 1.0] {
                    let pink = Glyph::Bit(sprites::PINK);
                    self.spawn_low(pink, left + 7.5, top + 4.0, side * 9.0, -9.0, 50.0, 0.5);
                }
            }
            Act::Doze => {
                let cycle = t % DOZE_CYCLE;
                if cycle >= DOZE_JOLT && cycle - dt < DOZE_JOLT {
                    self.spawn(Glyph::Bang, left + 7.0, top - 6.0, 0.0, 0.0, 0.35);
                }
            }
            Act::Stargaze => {
                if self.passed(STAR_AT, dt) {
                    self.shoot_star();
                }
                if self.passed(STAR_AT + 1.0, dt) {
                    self.spawn(Glyph::Star, left + 6.5, top - 2.0, 0.0, -3.0, 0.8);
                }
            }
            Act::Watch => self.watch_butterfly(dt),
            Act::Plant => {
                if t < PLANT_AT && self.every(0.3, dt, true) {
                    self.spawn_low(Glyph::Dust, front, feet, dir * 5.0, -4.0, 20.0, 0.3);
                }
                if self.passed(PLANT_AT, dt) {
                    self.plant_flower();
                }
            }
            Act::Laptop => {
                self.typing_quiet = if self.senses.typing || self.senses.dsh_working {
                    0.0
                } else {
                    self.typing_quiet + dt
                };
                if self.senses.dsh_working {
                    self.state_left = self.state_left.max(0.1);
                } else if self.typing_quiet > 1.5 && t > 2.5 {
                    self.state_left = 0.0;
                }
            }
            Act::Sweat if self.every(0.5, dt, true) => {
                let x = left + self.rng.pick(&[3.0, 12.0]);
                self.spawn_low(Glyph::Drop, x, top + 1.0, 0.0, 4.0, 30.0, 0.55);
            }
            Act::Sigh if self.passed(0.8, dt) => {
                self.spawn_low(Glyph::Puff, front, top + 5.0, dir * 4.0, 2.0, 0.0, 0.7);
            }
            Act::Skip if self.every(0.45, dt, true) => {
                let x = left + self.rng.range(2.0, 11.0);
                self.spawn(Glyph::SmallHeart, x, top - 4.0, 0.0, -6.0, 0.8);
            }
            Act::Eat => self.munch(dt),
            Act::Open => self.unwrap_gift(dt),
            Act::Fireworks => {
                for moment in [0.1, 0.9, 1.7, 2.6] {
                    if self.passed(moment, dt) {
                        let x = self.x + self.width / 2.0 + self.rng.range(-5.0, 5.0) * self.width;
                        self.launch_firework(x, self.y - self.height * 0.5, 0.6);
                    }
                }
                if self.every(0.25, dt, true) {
                    let x = left + self.rng.range(0.0, 15.0);
                    self.confetti(x, top - 2.0, 1);
                }
            }
            Act::Coffee if t % SIP_EVERY < SIP_EVERY - SIP_TIME && self.every(0.5, dt, true) => {
                let x = left + self.rng.range(7.0, 9.0);
                self.spawn_low(Glyph::Bit(sprites::GREY), x, top + 5.0, 0.0, -5.0, 0.0, 0.7);
            }
            Act::Balloon if self.act_n == 1 && self.ending(BALLOON_LEFT, dt) => {
                self.spawn_low(Glyph::Pop, left + 11.5, top - 8.0, 0.0, 0.0, 0.0, 0.22);
                for side in [-1.0, 1.0] {
                    let red = Glyph::Bit(sprites::RED);
                    self.spawn_low(red, left + 14.0, top - 5.0, side * 9.0, -6.0, 50.0, 0.5);
                }
            }
            Act::Weights if t < LIFTS_END && self.every(LIFT_TIME, dt, true) => {
                self.spawn_low(Glyph::Drop, left + 14.0, top + 2.0, 2.0, 0.0, 30.0, 0.5);
            }
            Act::Umbrella if self.state_left > 0.8 && self.every(0.07, dt, true) => {
                let x = self.rng.range(0.0, sprites::CANVAS_W as f32 - 1.0);
                // Under the umbrella the rain stops at its top.
                let covered = t > UMBRELLA_AT && x > left - 1.0 && x < left + sprites::WIDTH as f32;
                let rows = if covered {
                    top - 8.0
                } else {
                    sprites::CANVAS_H as f32 - 1.0
                };
                self.spawn_low(Glyph::Drop, x, 0.0, 0.0, RAIN_SPEED, 0.0, rows / RAIN_SPEED);
            }
            Act::Bubbles if t > 0.5 && self.state_left > 0.8 && self.every(0.45, dt, true) => {
                let (vx, vy) = (self.rng.range(-3.0, 8.0), self.rng.range(-9.0, -4.0));
                let life = self.rng.range(1.2, 2.2);
                self.spawn_low(Glyph::Soap, left + 14.0, top - 2.0, vx, vy, 0.0, life);
            }
            Act::Photo if self.passed(SHUTTER_AT, dt) => {
                self.spawn_low(Glyph::Flash, left + 8.0, top + 2.0, 0.0, 0.0, 0.0, 0.15);
            }
            Act::Fish if self.act_n == 0 => {
                if self.ending(BITE_LEFT, dt) {
                    self.spawn(Glyph::Bang, left + 7.0, top - 6.0, 0.0, 0.0, 0.5);
                }
                if self.ending(CATCH_LEFT, dt) {
                    self.say(Bubble::Yay, 1.2);
                }
            }
            Act::Perch if !self.bird_on_head() => self.state_left = 0.0,
            Act::Stroke if t < 1.8 && self.every(0.45, dt, true) => {
                let x = if self.facing >= 0 {
                    front + 1.0
                } else {
                    front - 3.0
                };
                self.spawn_low(Glyph::SmallHeart, x, top + 3.0, 0.0, -6.0, 0.0, 0.8);
            }
            Act::Hide if self.passed(HIDE_BACK, dt) => self.say(Bubble::Hi, 0.9),
            Act::Skate => {
                self.x += dir * 190.0 * self.k * dt;
                let (low, high) = self.lane();
                if self.x <= low || self.x >= high {
                    self.facing = if self.x <= low { 1 } else { -1 };
                }
                if self.every(0.3, dt, true) {
                    let behind = if self.facing > 0 {
                        left - 2.0
                    } else {
                        left + sprites::WIDTH as f32
                    };
                    self.spawn_low(Glyph::Dust, behind, feet, 0.0, -2.0, 0.0, 0.3);
                }
            }
            Act::Christmas(id) => self.christmas_reaction(id, dt),
            Act::Seasonal(action) => self.seasonal_reaction(action, dt),
            Act::Climb => {
                self.pin_to_wall();
                self.y = (self.y - 55.0 * self.k * dt).max(self.bounds.top);
                if self.y <= self.climb_to.max(self.bounds.top) {
                    // Level with a ledge he was making for: step onto it.
                    let ledge = self
                        .climb_onto
                        .take()
                        .and_then(|ledge| self.ledge_under(ledge.y));
                    if ledge.is_some() {
                        self.support = ledge;
                        self.y = self.ground_y();
                        self.land_left = LAND_TIME;
                        self.idle(0.4, 1.5);
                    } else {
                        self.start(Act::Hang);
                    }
                }
            }
            Act::Hang => self.pin_to_wall(),
            Act::Slide => {
                self.pin_to_wall();
                self.y += 300.0 * self.k * dt;
                if self.every(0.1, dt, true) {
                    let x = if self.wall < 0 {
                        left - 1.0
                    } else {
                        left + sprites::WIDTH as f32 - 1.0
                    };
                    self.spawn_low(Glyph::Dust, x, feet - 6.0, 0.0, -6.0, 0.0, 0.25);
                }
                if self.y >= self.floor_y() {
                    self.y = self.floor_y();
                    self.land_left = LAND_TIME;
                    self.dust();
                    self.idle(0.4, 1.5);
                }
            }
            _ => {}
        }
    }

    /// An action's time is up.
    pub(super) fn finish_act(&mut self) {
        let Some(act) = self.act else {
            self.idle(0.5, 2.5);
            return;
        };
        match act {
            Act::Crouch => self.launch(),
            Act::Sleep => self.begin(Act::Stretch),
            Act::Sit
                if self.queue[0].is_none()
                    && self.rng.chance(if self.night { 0.7 } else { 0.25 }) =>
            {
                self.chain(Act::Yawn, &[Act::Sleep]);
            }
            Act::Doze if self.rng.chance(0.5) => self.chain(Act::Yawn, &[Act::Sleep]),
            Act::Trip => self.begin(Act::Dizzy),
            Act::Juggle if self.act_n == 1 => {
                self.spawn(
                    Glyph::Star,
                    PAD_X as f32 + 6.5,
                    PAD_TOP as f32 - 3.0,
                    0.0,
                    0.0,
                    0.5,
                );
                self.begin(Act::Dizzy);
            }
            Act::Skid => {
                self.facing = self.rng.pick(&[self.facing, 0, 0]);
                self.idle(1.0, 4.0);
            }
            Act::Sulk => {
                self.mood = (self.mood + 0.12).min(1.0);
                self.idle(0.5, 2.5);
            }
            Act::Watch => {
                self.cool_watch = self.rng.range(6.0, 12.0);
                self.idle(0.5, 2.5);
            }
            Act::Christmas(id) => self.finish_christmas(id),
            Act::Open => self.enjoy_gift(),
            Act::Rope if self.act_n == 1 => self.begin(Act::Trip),
            Act::Fish if self.act_n == 1 => self.begin(Act::Sigh),
            Act::Skate => self.begin(Act::Skid),
            // The bird is off again: a wave after it.
            Act::Perch => self.begin(Act::Wave),
            Act::Wiggle => self.pounce(),
            Act::Meditate => {
                self.land_left = LAND_TIME;
                self.idle(0.5, 2.5);
            }
            Act::Hang => {
                if self.rng.chance(0.5) {
                    self.start(Act::Slide);
                } else {
                    // Push off the wall and drop.
                    self.pending = Air::Hop;
                    self.pending_vx = -f32::from(self.wall) * self.rng.range(120.0, 260.0);
                    self.wall = 0;
                    self.launch();
                }
            }
            _ => self.idle(0.5, 2.5),
        }
    }

    /// He got where he was walking to.
    pub(super) fn arrive(&mut self) {
        match self.goal {
            Goal::None | Goal::Cheer => self.begin(Act::Cheer),
            Goal::Cookie => self.reach_prop(PropKind::Cookie, Act::Eat),
            Goal::Gift => self.reach_prop(PropKind::Gift, Act::Open),
            Goal::Christmas(kind) => self.reach_christmas(kind),
            Goal::Seasonal(action) => self.seasonal_arrive(action),
            Goal::Ball => self.idle(0.1, 0.3),
            Goal::Pounce => self.begin(Act::Wiggle),
            Goal::Hide(side) => {
                self.begin(Act::Hide);
                self.facing = side;
            }
            Goal::Ledge(ledge) => {
                let rise = self.y + self.height - ledge.y;
                let (low, high) = self.lane_of(&ledge);
                let still_there = self.ledges[..self.ledge_count].contains(&ledge);
                if still_there && self.x >= low && self.x <= high && rise > 0.0 {
                    self.pending = Air::Ledge;
                    let reach = rise / self.k + 2.0 * 6.0;
                    self.pending_vy = -(2.0 * GRAVITY * reach).sqrt();
                    self.facing = 0;
                    self.begin(Act::Crouch);
                } else {
                    self.begin(Act::Think);
                }
            }
            Goal::Wall(side) => {
                self.wall = side;
                let top = self.bounds.top + self.height * 0.5;
                self.climb_to = (self.floor_y() - self.rng.range(2.5, 5.5) * self.height).max(top);
                // A ledge that reaches this wall is a place to climb to.
                self.climb_onto = None;
                let mut found = 0;
                for index in 0..self.ledge_count {
                    let ledge = self.ledges[index];
                    let (low, high) = self.lane_of(&ledge);
                    let high_enough = ledge.y < self.bounds.floor - 2.0 * self.height;
                    if self.x >= low && self.x <= high && high_enough {
                        found += 1;
                        if self.rng.below(found) == 0 {
                            self.climb_onto = Some(ledge);
                        }
                    }
                }
                if let Some(ledge) = self.climb_onto.filter(|_| self.rng.chance(0.7)) {
                    self.climb_to = ledge.y - self.height;
                } else {
                    self.climb_onto = None;
                }
                self.begin(Act::Climb);
            }
        }
    }

    /// Walk under the nearest ledge a jump can reach, then jump onto it.
    fn seek_ledge(&mut self) -> bool {
        let feet = self.y + self.height;
        let (lane_low, lane_high) = self.lane();
        let mut best: Option<(f32, Ledge, f32)> = None;
        for ledge in &self.ledges[..self.ledge_count] {
            let rise = feet - ledge.y;
            let (low, high) = self.lane_of(ledge);
            let spot = self.x.max(low).min(high);
            let walk = (spot - self.x).abs();
            let reachable = rise >= self.height * 0.6
                && rise <= MAX_RISE * self.unit
                && spot >= lane_low
                && spot <= lane_high
                && walk <= 8.0 * self.width;
            if reachable && best.is_none_or(|(least, _, _)| walk < least) {
                best = Some((walk, *ledge, spot));
            }
        }
        let Some((_, ledge, spot)) = best else {
            return false;
        };
        self.queue = [None; 3];
        self.state = State::Walk;
        self.act = None;
        self.gait = Gait::Walk;
        self.goal = Goal::Ledge(ledge);
        self.target_x = Some(spot);
        self.facing = if spot >= self.x { 1 } else { -1 };
        self.state_left = 10.0;
        if spot == self.x {
            self.arrive();
        }
        true
    }

    /// Walk to the nearer side of the screen and climb it.
    fn seek_wall(&mut self) -> bool {
        let room = self.floor_y() - self.bounds.top;
        if self.support.is_some() || room < 3.5 * self.height {
            return false;
        }
        let (low, high) = self.lane();
        let side: i8 = if self.x - low <= high - self.x { -1 } else { 1 };
        let target = if side < 0 { low } else { high };
        self.queue = [None; 3];
        self.state = State::Walk;
        self.act = None;
        self.gait = if (target - self.x).abs() > 3.0 * self.width {
            Gait::Run
        } else {
            Gait::Walk
        };
        self.goal = Goal::Wall(side);
        self.target_x = Some(target);
        self.facing = side;
        self.state_left = 10.0;
        if target == self.x {
            self.arrive();
        }
        true
    }

    /// Walk to the nearer side of the screen and hide behind it.
    fn seek_edge(&mut self) -> bool {
        if self.support.is_some() {
            return false;
        }
        let (low, high) = self.lane();
        let side: i8 = if self.x - low <= high - self.x { -1 } else { 1 };
        let target = if side < 0 { low } else { high };
        self.queue = [None; 3];
        self.state = State::Walk;
        self.act = None;
        self.gait = if (target - self.x).abs() > 3.0 * self.width {
            Gait::Run
        } else {
            Gait::Sneak
        };
        self.goal = Goal::Hide(side);
        self.target_x = Some(target);
        self.facing = side;
        self.state_left = 14.0;
        if target == self.x {
            self.arrive();
        }
        true
    }

    /// Hop off the ledge he stands on, towards `side`.
    pub(super) fn hop_down(&mut self, side: i8) {
        self.pending = Air::Hop;
        self.pending_vx = f32::from(side) * self.rng.range(50.0, 130.0);
        self.facing = side;
        self.begin(Act::Crouch);
    }

    fn pin_to_wall(&mut self) {
        self.x = if self.wall < 0 {
            self.bounds.left
        } else {
            self.right_edge()
        };
        self.y = self.y.max(self.bounds.top).min(self.floor_y());
    }

    /// A burst of coloured specks from a spot in the canvas.
    pub(super) fn confetti(&mut self, x: f32, y: f32, count: usize) {
        const TINTS: [u8; 5] = [
            sprites::RED,
            sprites::YELLOW,
            sprites::BLUE,
            sprites::GREEN,
            sprites::VIOLET,
        ];
        for _ in 0..count {
            let tint = self.rng.pick(&TINTS);
            let vx = self.rng.range(-9.0, 9.0);
            let vy = self.rng.range(-22.0, -10.0);
            let life = self.rng.range(0.7, 1.1);
            self.spawn_low(Glyph::Bit(tint), x, y, vx, vy, 45.0, life);
        }
    }
}

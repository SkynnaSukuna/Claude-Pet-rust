//! Which picture shows what the pet is doing right now.

use super::acts::{self, Act};
use super::dance::Move;
use super::{Air, Brain, Gait, Goal, State, RUN_STEP_TIME, STEP_TIME};
use crate::christmas::{ChristmasAction, TreeTask};
use crate::sprites::{self, Glyph, Item, Mouth, Pose, PropKind, Speck, PAD_TOP, PAD_X};

const PEEK_DEPTH: f32 = 5.0;

/// A pose with everything that goes with it. `eye` is the direction the
/// eyes look; none leaves it to the mouse.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub pose: Pose,
    pub dx: i8,
    pub dy: i8,
    pub eye: Option<i8>,
    pub mouth: Mouth,
    pub item: Item,
    pub frame: u8,
    pub tilt: i8,
    pub flip: bool,
}

impl Look {
    fn of(pose: Pose) -> Look {
        Look {
            pose,
            dx: 0,
            dy: 0,
            eye: None,
            mouth: Mouth::None,
            item: Item::None,
            frame: 0,
            tilt: 0,
            flip: false,
        }
    }

    /// Looking straight ahead.
    fn front(pose: Pose) -> Look {
        Look::of(pose).eye(0)
    }

    fn eye(mut self, eye: i8) -> Look {
        self.eye = Some(eye);
        self
    }

    fn shift(mut self, dx: i8, dy: i8) -> Look {
        self.dx = dx;
        self.dy = dy;
        self
    }

    fn mouth(mut self, mouth: Mouth) -> Look {
        self.mouth = mouth;
        self
    }

    fn item(mut self, item: Item, frame: u8) -> Look {
        self.item = item;
        self.frame = frame;
        self
    }

    fn tilt(mut self, tilt: i8) -> Look {
        self.tilt = tilt;
        self
    }

    fn flip(mut self) -> Look {
        self.flip = true;
        self
    }
}

impl Brain {
    pub(super) fn look(&self) -> Look {
        if self.pat.active()
            && !matches!(self.state, State::Held | State::Fall)
            && self.wall == 0
            && self.act != Some(Act::Laptop)
        {
            return Look::front(Pose::Happy);
        }
        match self.state {
            State::Held => {
                if self.music && self.beat_age < 0.18 {
                    return Look::front(if self.beat_i % 2 == 1 {
                        Pose::HeldB
                    } else {
                        Pose::HeldA
                    });
                }
                if self.shakes >= 5 {
                    return Look::front(self.flick(0.12, Pose::DizzyA, Pose::DizzyB));
                }
                if self.hold_vx.abs() + self.hold_vy.abs() > 150.0 * self.k {
                    return Look::front(self.flick(0.12, Pose::HeldA, Pose::HeldB));
                }
                Look::front(Pose::Held)
            }
            State::Fall => {
                let fast = self.air == Air::Throw && self.vx.hypot(self.vy) > 900.0 * self.k;
                Look::front(if fast || self.air_shock {
                    Pose::Surprised
                } else if self.air == Air::Reach {
                    Pose::Reach
                } else {
                    Pose::Held
                })
            }
            _ if self.land_left > 0.0 && self.wall == 0 => Look::of(Pose::Squash),
            State::Walk => self.walk_look(),
            State::Act => self.act_look(),
            State::Idle => {
                let sad = self.mood < acts::LOW_MOOD;
                if self.blink_left > 0.0 {
                    Look::of(if sad { Pose::Hug } else { Pose::Blink })
                } else if self.cursor_is_overhead() {
                    Look::front(Pose::LookUp)
                } else {
                    Look::of(if sad { Pose::Sad } else { Pose::Stand })
                }
            }
        }
    }

    fn walk_look(&self) -> Look {
        if self.paused {
            let waiting_for_ball = self.goal == Goal::Ball;
            return Look::of(if waiting_for_ball {
                Pose::LookUp
            } else {
                Pose::Stand
            });
        }
        Look::of(match self.gait {
            Gait::Run => self.flick(RUN_STEP_TIME, Pose::WalkA, Pose::WalkB),
            Gait::Sneak => self.flick(0.3, Pose::TiptoeA, Pose::TiptoeB),
            Gait::Drag => self.flick(0.32, Pose::DragA, Pose::DragB),
            _ => self.flick(STEP_TIME, Pose::WalkA, Pose::WalkB),
        })
    }

    fn act_look(&self) -> Look {
        let t = self.act_t;
        let dir = if self.facing < 0 { -1 } else { 1 };
        let Some(act) = self.act else {
            return Look::of(Pose::Stand);
        };
        // Counts up through the action in steps of `period` seconds.
        let step = |period: f32| (t / period) as i32;
        match act {
            Act::Dance | Act::Hum => self.dance_look(),
            Act::Wave => Look::of(self.flick(0.14, Pose::WaveA, Pose::WaveB)),
            Act::Greet => {
                let wink = t > 0.5 && t < 0.9;
                Look::of(if wink {
                    Pose::Wink
                } else {
                    self.flick(0.14, Pose::WaveA, Pose::WaveB)
                })
            }
            Act::Look => Look::of(Pose::Stand).eye([-1, -1, 1, 1, 0][step(0.45).min(4) as usize]),
            Act::Sit => Look::of(if self.blink_left > 0.0 {
                Pose::Sleep
            } else {
                Pose::Sit
            }),
            Act::Sleep => Look::front(Pose::Sleep),
            Act::Nap => Look::front(Pose::Lie),
            Act::Wake => Look::front(Pose::Surprised).shift(0, if t < 0.15 { -1 } else { 0 }),
            Act::Stretch => Look::front(if t < 0.3 {
                Pose::Crouch
            } else if t < 1.1 {
                Pose::Stretch
            } else {
                Pose::Stand
            }),
            Act::Spin => turned(step(0.09), 0),
            Act::Crouch => Look::of(Pose::Crouch),
            Act::Peek => {
                let end = acts::PEEK_TIME;
                if t < 0.5 {
                    Look::front(Pose::Stand).shift(0, (t / 0.5 * PEEK_DEPTH) as i8)
                } else if t > end - 0.3 {
                    Look::front(Pose::Stand).shift(0, ((end - t) / 0.3 * PEEK_DEPTH).max(0.0) as i8)
                } else {
                    let eye = [-1, 1, 0][((t - 0.5) / 0.8) as usize % 3];
                    Look::of(Pose::Stand).shift(0, PEEK_DEPTH as i8).eye(eye)
                }
            }
            Act::Love => {
                let up = step(0.15) % 2;
                Look::front(if up == 1 { Pose::Cheer } else { Pose::Happy }).shift(0, -up as i8)
            }
            Act::Cheer | Act::Fireworks => {
                Look::front(Pose::Cheer).shift(0, -(step(0.12) % 2) as i8)
            }
            Act::Dizzy => Look::front(self.flick(0.18, Pose::DizzyA, Pose::DizzyB))
                .shift([-1, 0, 1, 0][step(0.2) as usize % 4], 0),
            Act::Think => Look::of(Pose::LookUp).eye(self.facing),
            Act::Chime | Act::Await => Look::front(Pose::LookUp),
            Act::Tap => {
                let period = if self.senses.typing { 0.09 } else { 0.18 };
                Look::of(self.flick(period, Pose::Tap, Pose::Stand))
            }

            Act::Sneeze => {
                if t < 0.3 {
                    Look::front(Pose::Held)
                } else if t < acts::SNEEZE_AT {
                    Look::front(Pose::Stretch).shift(0, -1).mouth(Mouth::Small)
                } else if t < acts::SNEEZE_AT + 0.3 {
                    let hop = if t < acts::SNEEZE_AT + 0.1 { -1 } else { 0 };
                    Look::front(Pose::Nod).shift(0, hop).mouth(Mouth::Open)
                } else {
                    Look::front(Pose::Blink)
                }
            }
            Act::Yawn => {
                if t < 0.25 || t > 1.35 {
                    Look::front(Pose::Blink)
                } else {
                    Look::front(Pose::Stretch).mouth(Mouth::Open)
                }
            }
            Act::Hiccup => {
                let jolt = t >= acts::HICCUP_EVERY && t % acts::HICCUP_EVERY < 0.15;
                if jolt {
                    Look::front(Pose::Surprised)
                        .shift(0, -1)
                        .mouth(Mouth::Small)
                } else {
                    Look::of(Pose::Stand)
                }
            }
            Act::Trip => {
                if t < acts::TRIP_FALL {
                    Look::front(Pose::Surprised).tilt(dir)
                } else if t < 0.95 {
                    Look::front(Pose::Lie)
                } else {
                    Look::front(Pose::Squash)
                }
            }
            Act::Skid => Look::of(Pose::Squash).shift(-dir, 0).eye(dir),
            Act::DoubleTake => {
                if t < 0.5 {
                    Look::of(Pose::Stand).eye(dir)
                } else if t < 0.9 {
                    Look::front(Pose::Stand)
                } else {
                    let hop = if t < 1.0 { -1 } else { 0 };
                    Look::of(Pose::Surprised).eye(dir).shift(0, hop)
                }
            }
            Act::Roll => rolled(Pose::Squash, step(0.12), dir, 0, 2),
            Act::Cartwheel => rolled(Pose::Cheer, step(0.16), dir, -1, 1),
            Act::Pushups => {
                if self.state_left < 0.5 {
                    Look::front(Pose::Lie)
                } else {
                    Look::front(if step(0.4) % 2 == 0 {
                        Pose::PlankDown
                    } else {
                        Pose::PlankUp
                    })
                }
            }
            Act::Bow => Look::front(if t < 0.2 {
                Pose::Stand
            } else if t < 0.95 {
                Pose::Bow
            } else {
                Pose::Happy
            }),
            Act::Juggle => {
                if self.state_left < 0.4 {
                    Look::front(Pose::Cheer)
                } else {
                    let pose = if step(0.3) % 2 == 0 {
                        Pose::DanceL
                    } else {
                        Pose::DanceR
                    };
                    Look::front(pose)
                }
            }
            Act::Gum => {
                if t < 1.0 {
                    let chew = if step(0.16) % 2 == 0 {
                        Mouth::Small
                    } else {
                        Mouth::None
                    };
                    Look::front(Pose::Stand).mouth(chew)
                } else if t < acts::GUM_POP {
                    let size = (((t - 1.0) / 0.4) as u8).min(3);
                    Look::front(if size == 3 {
                        Pose::LookDown
                    } else {
                        Pose::Stand
                    })
                    .item(Item::Gum, size)
                } else if t < acts::GUM_POP + 0.45 {
                    Look::front(Pose::Surprised)
                } else {
                    Look::front(Pose::Blink).mouth(Mouth::Small)
                }
            }
            Act::Read => {
                let pose = if self.blink_left > 0.0 {
                    Pose::Sleep
                } else {
                    Pose::SitDown
                };
                Look::front(pose).item(Item::Book, step(1.7) as u8)
            }
            Act::Phone => {
                let amused = t % 2.6 > 2.0;
                let pose = if amused { Pose::Happy } else { Pose::LookDown };
                Look::front(pose).item(Item::Phone, u8::from(amused))
            }
            Act::Doze => {
                let cycle = t % acts::DOZE_CYCLE;
                if cycle < 0.5 {
                    Look::front(Pose::Blink)
                } else if cycle < acts::DOZE_JOLT {
                    Look::front(Pose::Nod)
                } else {
                    let hop = if cycle < acts::DOZE_JOLT + 0.12 {
                        -1
                    } else {
                        0
                    };
                    Look::front(Pose::Surprised).shift(0, hop)
                }
            }
            Act::Stargaze => {
                let wishing = t > acts::STAR_AT + 0.9 && t < acts::STAR_AT + 2.2;
                let watching = t > acts::STAR_AT && !wishing;
                Look::of(if wishing { Pose::SitHappy } else { Pose::SitUp }).eye(if watching {
                    i8::from(t > acts::STAR_AT + 0.4) * 2 - 1
                } else {
                    0
                })
            }
            Act::Watch => {
                let (gap, above) = self.butterfly_offset().unwrap_or((0.0, 0.0));
                let eye = if gap.abs() < self.width * 0.5 {
                    0
                } else {
                    gap.signum() as i8
                };
                let overhead = above > self.height && gap.abs() < self.width * 1.5;
                Look::of(if overhead { Pose::LookUp } else { Pose::Stand }).eye(eye)
            }
            Act::Plant => {
                if t < acts::PLANT_AT {
                    Look::of(if step(0.15) % 2 == 0 {
                        Pose::Crouch
                    } else {
                        Pose::Bow
                    })
                    .eye(dir)
                } else {
                    Look::of(Pose::Happy).eye(dir)
                }
            }
            Act::Shiver => Look::front(Pose::Hug).shift((step(0.06) % 2 * 2 - 1) as i8, 0),
            Act::Catch => {
                if t < 0.4 {
                    Look::front(Pose::LookUp)
                } else if t < 0.8 {
                    let rise = (2.0 * (std::f32::consts::PI * (t - 0.4) / 0.4).sin()).round();
                    Look::front(Pose::Reach).shift(0, -(rise as i8))
                } else {
                    Look::front(Pose::Happy)
                }
            }
            Act::Laptop => {
                let pose = if !self.senses.typing && !self.senses.dsh_working {
                    Pose::Sit
                } else if step(0.1) % 2 == 0 {
                    Pose::SitTypeA
                } else {
                    Pose::SitTypeB
                };
                Look::front(pose).item(Item::Laptop, 0)
            }
            Act::Sweat => {
                let pant = if step(0.25) % 2 == 0 {
                    Mouth::Small
                } else {
                    Mouth::None
                };
                Look::front(self.flick(0.12, Pose::FanA, Pose::FanB)).mouth(pant)
            }
            Act::Tired => Look::front(Pose::SadSit),
            Act::Duck => {
                if t < 0.7 {
                    Look::front(Pose::Duck)
                } else {
                    Look::of(Pose::Sit)
                }
            }
            Act::Sulk => {
                let turned_away = Look::of(Pose::SitBack);
                if t > 2.0 {
                    turned_away.item(Item::Cloud, step(0.4) as u8 % 2)
                } else {
                    turned_away
                }
            }
            Act::Sigh => {
                if t < 0.6 {
                    Look::of(Pose::LookDown).eye(dir)
                } else if t < 1.3 {
                    Look::of(Pose::Sad).eye(dir).shift(0, 1).mouth(Mouth::Small)
                } else {
                    Look::of(Pose::Sad).eye(dir)
                }
            }
            Act::Skip => {
                let rise = (2.0 * (std::f32::consts::PI * t / 0.45).sin().abs()).round();
                Look::front(Pose::Happy).shift(0, -(rise as i8))
            }
            Act::Jacks => {
                if step(0.2) % 2 == 0 {
                    Look::front(Pose::JackOpen).shift(0, -1)
                } else {
                    Look::front(Pose::JackClosed)
                }
            }
            Act::Eat => {
                if t < acts::EAT_TIME {
                    let bite = if step(0.14) % 2 == 0 {
                        Mouth::Open
                    } else {
                        Mouth::Small
                    };
                    let lean = if step(0.28) % 2 == 0 { 1 } else { 0 };
                    Look::of(Pose::Bow).eye(dir).mouth(bite).shift(0, lean)
                } else {
                    Look::front(Pose::Happy)
                }
            }
            Act::Open => {
                if t < acts::OPEN_AT {
                    Look::of(self.flick(0.14, Pose::Tap, Pose::Crouch)).eye(dir)
                } else if t < acts::OPEN_AT + 0.5 {
                    Look::of(Pose::Surprised).eye(dir).shift(0, -1)
                } else {
                    Look::front(Pose::Cheer).shift(0, -(step(0.12) % 2) as i8)
                }
            }
            Act::Christmas(id) => {
                let action = self
                    .christmas_action
                    .or_else(|| self.christmas_target_action(id));
                match action {
                    Some(ChristmasAction::Greet) | None => {
                        Look::of(self.flick(0.14, Pose::WaveA, Pose::WaveB))
                    }
                    Some(ChristmasAction::OpenPresent) => {
                        if t < acts::OPEN_AT {
                            Look::of(Pose::Crouch).eye(dir)
                        } else {
                            Look::front(Pose::Cheer)
                        }
                    }
                    Some(ChristmasAction::Move) => {
                        let reaching = step(0.28) % 2 == 0;
                        Look::of(if reaching { Pose::Reach } else { Pose::Crouch })
                            .eye(dir)
                            .item(Item::Wand, u8::from(reaching))
                    }
                    Some(ChristmasAction::Decorate(task)) => match task {
                        TreeTask::Ornaments => {
                            let reaching = step(0.28) % 2 == 0;
                            Look::of(if reaching { Pose::Reach } else { Pose::Crouch })
                                .eye(dir)
                                .item(Item::Wand, u8::from(reaching))
                        }
                        TreeTask::Garland => {
                            let side = if step(0.3) % 2 == 0 {
                                Pose::DanceL
                            } else {
                                Pose::DanceR
                            };
                            Look::of(side).eye(dir)
                        }
                        TreeTask::Topper => Look::of(if step(0.35) % 2 == 0 {
                            Pose::Reach
                        } else {
                            Pose::LookUp
                        })
                        .eye(dir),
                        TreeTask::Lights => {
                            let reaching = step(0.24) % 2 == 0;
                            Look::of(if reaching { Pose::Reach } else { Pose::DanceR }).eye(dir)
                        }
                        TreeTask::Palette => {
                            Look::front(Pose::Cheer).shift(0, -(step(0.12) % 2) as i8)
                        }
                    },
                }
            }
            Act::Seasonal(action) => {
                use crate::seasonal::PetAction;
                match action {
                    PetAction::Gather | PetAction::Build => {
                        Look::of(self.flick(0.22, Pose::Crouch, Pose::Reach)).eye(dir)
                    }
                    PetAction::Roll => Look::of(self.flick(0.18, Pose::Bow, Pose::WalkA)).eye(dir),
                    PetAction::Throw => {
                        Look::of(if t < 0.45 { Pose::Crouch } else { Pose::Reach }).eye(dir)
                    }
                    PetAction::Swing => Look::front(self.flick(0.5, Pose::SitHappy, Pose::DangleA)),
                    PetAction::Slide => Look::front(Pose::SitHappy).mouth(Mouth::Open),
                    PetAction::Splash | PetAction::Jump | PetAction::Cheer => {
                        Look::front(self.flick(0.18, Pose::Cheer, Pose::Happy))
                    }
                    PetAction::Relax => Look::front(Pose::SitHappy),
                    PetAction::Bubbles => {
                        Look::of(Pose::Happy).item(Item::Wand, (step(0.25) % 2) as u8)
                    }
                    PetAction::Sad => Look::front(Pose::Sad).mouth(Mouth::Small),
                    PetAction::SnowRide => rolled(Pose::Surprised, step(0.12), 1, 0, 0),
                    PetAction::SnowEscape => Look::front(if t < 0.9 {
                        self.flick(0.13, Pose::DizzyA, Pose::DizzyB)
                    } else {
                        Pose::Happy
                    }),
                    PetAction::Tribute => Look::front(if (1.0..2.1).contains(&t) {
                        Pose::Bow
                    } else if (3.0..5.5).contains(&t) {
                        self.flick(0.18, Pose::WaveA, Pose::WaveB)
                    } else {
                        Pose::Wink
                    }),
                    PetAction::SkyWatch => Look::front(Pose::LookUp).mouth(Mouth::Small),
                    PetAction::Royal => Look::front(if t < 1.2 {
                        Pose::Surprised
                    } else if t < 2.5 {
                        Pose::Bow
                    } else {
                        Pose::Happy
                    }),
                }
            }
            Act::Kick => Look::of(if dir > 0 { Pose::KickR } else { Pose::KickL }).eye(dir),
            Act::Dangle => Look::of(self.flick(0.5, Pose::DangleA, Pose::DangleB)),
            Act::Climb => self.clinging(self.flick(0.14, Pose::WalkA, Pose::WalkB), self.wall),
            Act::Hang => {
                let pose = if self.blink_left > 0.0 {
                    Pose::Blink
                } else if t > 0.8 && t < 1.7 {
                    self.flick(0.14, Pose::WaveA, Pose::WaveB)
                } else {
                    Pose::Stand
                };
                self.clinging(pose, if step(0.9) % 2 == 0 { -self.wall } else { 0 })
            }
            Act::Slide => self.clinging(Pose::Surprised, -self.wall),

            Act::Coffee => {
                if t % acts::SIP_EVERY >= acts::SIP_EVERY - acts::SIP_TIME {
                    Look::front(Pose::SitHappy).item(Item::Mug, 1)
                } else {
                    let pose = if self.blink_left > 0.0 {
                        Pose::Sleep
                    } else {
                        Pose::Sit
                    };
                    Look::of(pose).item(Item::Mug, 0)
                }
            }
            Act::Balloon => {
                let left = self.state_left;
                if left > acts::BALLOON_LEFT {
                    let sway = step(0.6) % 2;
                    Look::of(Pose::DanceR)
                        .shift(0, -sway as i8)
                        .item(Item::Balloon, sway as u8)
                } else if self.act_n == 1 {
                    Look::front(Pose::Surprised)
                } else {
                    let frame = if left > acts::BALLOON_LEFT / 2.0 {
                        2
                    } else {
                        3
                    };
                    Look::front(Pose::LookUp).item(Item::Balloon, frame)
                }
            }
            Act::Yoyo => {
                // Down the string and back up, eight steps a throw.
                let part = step(0.075) % 8;
                let out = if part <= 4 { part } else { 8 - part };
                Look::of(Pose::DanceR).eye(1).item(Item::Yoyo, out as u8)
            }
            Act::Rope => {
                if t % 0.4 < 0.2 {
                    Look::front(Pose::Happy).shift(0, -2).item(Item::Rope, 1)
                } else {
                    Look::front(Pose::Happy).item(Item::Rope, 0)
                }
            }
            Act::Weights => {
                let part = t % acts::LIFT_TIME;
                if t >= acts::LIFTS_END + 0.6 {
                    Look::front(Pose::Cheer)
                } else if t >= acts::LIFTS_END {
                    Look::front(Pose::Squash).item(Item::Barbell, 0)
                } else if part < 0.4 {
                    Look::front(Pose::Crouch).item(Item::Barbell, 0)
                } else if part < 0.6 || part >= 1.0 {
                    Look::front(Pose::Held)
                        .item(Item::Barbell, 1)
                        .mouth(Mouth::Small)
                } else {
                    Look::front(Pose::Stretch).item(Item::Barbell, 2)
                }
            }
            Act::Hoop => {
                let odd = step(0.25) % 2 == 1;
                Look::front(if odd { Pose::DanceL } else { Pose::DanceR })
                    .shift(if odd { 1 } else { -1 }, 0)
                    .item(Item::Hoop, u8::from(odd))
            }
            Act::Umbrella => {
                if t < 0.5 {
                    Look::front(Pose::LookUp)
                } else if t < acts::UMBRELLA_AT {
                    Look::front(Pose::Hug).shift((step(0.06) % 2 * 2 - 1) as i8, 0)
                } else if self.state_left > 0.6 {
                    Look::of(Pose::DanceR).item(Item::Umbrella, 0)
                } else {
                    Look::front(Pose::LookUp).item(Item::Umbrella, 0)
                }
            }
            Act::Bubbles => {
                if self.state_left < 0.8 {
                    Look::front(Pose::Cheer)
                } else {
                    let blow = if t % 0.45 < 0.2 {
                        Mouth::Small
                    } else {
                        Mouth::None
                    };
                    Look::of(Pose::DanceR)
                        .eye(1)
                        .item(Item::Wand, 0)
                        .mouth(blow)
                }
            }
            Act::Meditate => {
                // He rises off the floor, hangs there, and comes down at the end.
                let risen = (t / 1.5).min(1.0).min(self.state_left / 0.4);
                let bob = (t * 1.6).sin();
                Look::front(Pose::Sleep).shift(0, -(risen * (3.0 + bob)).round().max(0.0) as i8)
            }
            Act::Photo => {
                if t < 0.5 {
                    Look::front(Pose::Stand)
                } else if t < acts::SHUTTER_AT + 0.4 {
                    Look::front(Pose::Held).item(Item::Camera, 0)
                } else {
                    Look::front(Pose::Happy).item(Item::Camera, 1)
                }
            }
            Act::Fish => {
                let left = self.state_left;
                if self.act_n == 1 {
                    let pose = if left < 1.0 {
                        Pose::SadSit
                    } else if self.blink_left > 0.0 {
                        Pose::Sleep
                    } else {
                        Pose::Sit
                    };
                    Look::of(pose).eye(1).item(Item::Rod, 0)
                } else if left < acts::CATCH_LEFT {
                    Look::front(Pose::SitHappy).item(Item::Rod, 2)
                } else if left < acts::BITE_LEFT {
                    Look::of(Pose::SitUp)
                        .eye(1)
                        .item(Item::Rod, step(0.15) as u8 % 2)
                } else {
                    let pose = if self.blink_left > 0.0 {
                        Pose::Sleep
                    } else {
                        Pose::Sit
                    };
                    Look::of(pose).eye(1).item(Item::Rod, 0)
                }
            }
            Act::Perch => {
                if self.pecked() {
                    Look::front(Pose::Blink).shift(0, 1)
                } else if t % 4.0 < 3.0 {
                    Look::front(Pose::LookUp)
                } else {
                    Look::front(Pose::Happy)
                }
            }
            Act::Stroke => {
                if t < 1.8 {
                    Look::of(if step(0.3) % 2 == 0 {
                        Pose::Bow
                    } else {
                        Pose::Crouch
                    })
                    .eye(dir)
                } else {
                    Look::of(Pose::Happy).eye(dir)
                }
            }
            Act::Hide => {
                // How many columns of him are past the edge of the screen.
                const GONE: f32 = sprites::WIDTH as f32;
                const PEEKING: f32 = 9.0;
                let back = acts::HIDE_BACK;
                let past = if t < 0.5 {
                    t / 0.5 * GONE
                } else if t < 2.0 || (3.2..3.9).contains(&t) {
                    GONE
                } else if t < back - 0.4 {
                    PEEKING
                } else if t < back {
                    (back - t) / 0.4 * PEEKING
                } else {
                    0.0
                };
                if t < back {
                    Look::of(Pose::Stand)
                        .eye(-dir)
                        .shift(dir * past.round() as i8, 0)
                } else {
                    Look::front(Pose::Cheer).shift(0, -(step(0.12) % 2) as i8)
                }
            }
            Act::Wiggle => Look::of(Pose::Crouch)
                .eye(dir)
                .shift((step(0.08) % 2 * 2 - 1) as i8, 0),
            Act::Skate => {
                let ollie = (t - acts::OLLIE_AT) / acts::OLLIE_TIME;
                let hop = if ollie > 0.0 && ollie < 1.0 {
                    (3.0 * (std::f32::consts::PI * ollie).sin()).round() as i8
                } else {
                    0
                };
                Look::of(Pose::Held)
                    .eye(dir)
                    .shift(0, -2 - hop)
                    .item(Item::Board, 0)
            }
        }
    }

    /// On a side of the screen, feet to the wall. With the head sideways the
    /// eyes look up the wall when turned to it.
    fn clinging(&self, pose: Pose, eye: i8) -> Look {
        Look::of(pose)
            .tilt(-self.wall)
            .shift(self.wall * 3, 0)
            .eye(eye)
    }

    fn dance_look(&self) -> Look {
        let beat = self.beat_i as i32;
        let phase = (self.beat_age / self.beat_period).min(1.0);
        let odd = beat % 2 == 1;
        let hop = if self.accent && phase < 0.3 { -1 } else { 0 };
        let sing = if phase < 0.5 {
            Mouth::Open
        } else {
            Mouth::None
        };
        let side = if odd { 1 } else { -1 };
        match self.dance_move {
            Move::Bounce => {
                if phase < 0.3 {
                    Look::front(Pose::DanceLow)
                } else {
                    Look::front(if odd { Pose::DanceL } else { Pose::DanceR }).shift(0, hop)
                }
            }
            Move::Sway => {
                let lean = if phase < 0.6 { side } else { 0 };
                Look::of(if odd { Pose::DanceR } else { Pose::DanceL })
                    .shift(lean, hop)
                    .eye(lean)
                    .mouth(sing)
            }
            Move::Hands => Look::front(if odd { Pose::Happy } else { Pose::Cheer })
                .shift(0, if phase < 0.35 { -1 } else { 0 }),
            Move::Hop => {
                let height = (3.0 * (std::f32::consts::PI * phase).sin()).round() as i8;
                Look::front(if height > 0 { Pose::Held } else { Pose::Squash }).shift(0, -height)
            }
            Move::Step => Look::of(if odd { Pose::WalkA } else { Pose::WalkB })
                .shift(0, hop)
                .eye(self.dance_dir),
            Move::Spin => turned(beat * 2 + i32::from(phase >= 0.5), hop),
            Move::Wave => Look::of(if phase < 0.5 {
                Pose::WaveA
            } else {
                Pose::WaveB
            })
            .shift(0, hop)
            .eye(side),
            Move::Bang => Look::front(if phase < 0.25 {
                Pose::Crouch
            } else {
                Pose::LookUp
            })
            .shift(0, hop),
            Move::Headbang => {
                if phase < 0.3 {
                    Look::front(Pose::Nod)
                } else {
                    Look::front(Pose::Held).shift(0, hop)
                }
            }
            Move::Conga => {
                if beat % 4 == 3 {
                    let kick = if self.dance_dir > 0 {
                        Pose::KickR
                    } else {
                        Pose::KickL
                    };
                    Look::of(kick)
                        .shift(0, if phase < 0.4 { -1 } else { 0 })
                        .eye(self.dance_dir)
                } else {
                    Look::of(if odd { Pose::DanceL } else { Pose::DanceR })
                        .shift(0, hop)
                        .eye(self.dance_dir)
                }
            }
            Move::ArmWave => {
                let quarter = ((phase * 4.0) as usize).min(3);
                let pose = [Pose::DanceL, Pose::Cheer, Pose::DanceR, Pose::Happy][quarter];
                let mouth = if quarter == 1 {
                    Mouth::Open
                } else {
                    Mouth::None
                };
                Look::front(pose)
                    .shift([-1, 0, 1, 0][quarter] * side, hop)
                    .mouth(mouth)
            }
            Move::Twirl => {
                let rise = if odd {
                    (2.0 * (std::f32::consts::PI * phase).sin()).round() as i8
                } else {
                    0
                };
                turned(beat * 4 + (phase * 4.0) as i32, -rise)
            }
            Move::Strum => {
                let pose = if phase < 0.5 {
                    Pose::DanceR
                } else {
                    Pose::WaveA
                };
                let mouth = if odd { Mouth::None } else { sing };
                Look::front(pose)
                    .item(Item::Guitar, u8::from(phase < 0.5))
                    .shift(0, hop)
                    .mouth(mouth)
            }
            Move::Sing => Look::front(if odd { Pose::DanceL } else { Pose::DanceR })
                .shift(0, hop)
                .mouth(sing),
        }
    }

    /// Where the eyes look when the pose leaves it open.
    pub(super) fn eye_dir(&self) -> i8 {
        if self.state == State::Walk {
            return if self.gait == Gait::Moonwalk {
                -self.facing
            } else {
                self.facing
            };
        }
        if let Some((cursor_x, cursor_y)) = self.cursor {
            let (centre_x, centre_y) = self.centre();
            let (dx, dy) = (cursor_x - centre_x, cursor_y - centre_y);
            if dx.hypot(dy) < self.width * 8.0 {
                return if dx.abs() < self.width * 0.6 {
                    0
                } else {
                    dx.signum() as i8
                };
            }
        }
        self.facing
    }

    fn cursor_is_overhead(&self) -> bool {
        let Some((cursor_x, cursor_y)) = self.cursor else {
            return false;
        };
        let (centre_x, centre_y) = self.centre();
        let (dx, dy) = (cursor_x - centre_x, cursor_y - centre_y);
        dx.abs() < self.width * 1.5 && dy > -self.width * 8.0 && dy < -self.height * 1.5
    }

    /// How far the butterfly is to his right and above his head.
    pub(super) fn butterfly_offset(&self) -> Option<(f32, f32)> {
        let index = self.find(PropKind::Butterfly)?;
        let half = self.prop_size() / 2.0;
        let prop = self.props[index];
        Some((
            prop.x + half - (self.x + self.width / 2.0),
            self.y - (prop.y + half),
        ))
    }

    /// The stars in the air while he juggles, drawn but never simulated.
    pub(super) fn juggled(&self) -> [Speck; 3] {
        let mut stars = [Speck::default(); 3];
        if self.state != State::Act || self.act != Some(Act::Juggle) || self.state_left < 0.4 {
            return stars;
        }
        let lift = if self.wears_hat() {
            sprites::HAT_ROWS as f32 - 1.0
        } else {
            0.0
        };
        for (index, star) in stars.iter_mut().enumerate() {
            // Each star goes over in an arc from one hand to the other and back.
            let turn = (self.act_t * 1.4 + index as f32 / 3.0) % 2.0;
            let across = if turn < 1.0 { turn } else { 2.0 - turn };
            let x = PAD_X as f32 + 0.5 + 12.0 * across;
            let y = PAD_TOP as f32 - 2.0 - lift - 8.0 * (std::f32::consts::PI * (turn % 1.0)).sin();
            *star = Speck {
                glyph: Glyph::Star,
                x: x.round() as i8,
                y: y.round() as i8,
            };
        }
        stars
    }
}

/// One quarter of a turn on the spot: front, right, back, left.
fn turned(step: i32, dy: i8) -> Look {
    let (pose, eye) = [
        (Pose::Stand, 0),
        (Pose::Stand, 1),
        (Pose::Back, 0),
        (Pose::Stand, -1),
    ][step.rem_euclid(4) as usize];
    Look::of(pose).shift(0, dy).eye(eye)
}

/// One quarter of a roll head over heels towards `dir`. On his side he is
/// `lift` rows off the floor; upside down the empty rows that were above his
/// head are below him, so he is drawn `drop` rows lower.
fn rolled(pose: Pose, step: i32, dir: i8, lift: i8, drop: i8) -> Look {
    let look = Look::front(pose);
    match step.rem_euclid(4) {
        0 => look,
        1 => look.tilt(dir).shift(0, lift),
        2 => look.flip().shift(0, drop),
        _ => look.tilt(-dir).shift(0, lift),
    }
}

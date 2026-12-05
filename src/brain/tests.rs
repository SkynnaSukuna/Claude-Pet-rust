use super::acts::{Act, COMMANDS, HIGH_MOOD, LOW_MOOD};
use super::dance::{Move, CALM_MOVES, DANCE_MOVES, WILD_MOVES};
use super::notice::AWAY_AFTER;
use super::*;
use crate::sprites::{compose, compose_prop, Canvas, Item, Mouth, Pose, PropCanvas, PROP_SIZE};
use std::collections::HashSet;

const BOUNDS: Bounds = Bounds {
    left: 0.0,
    right: 800.0,
    top: 0.0,
    floor: 600.0,
};
const FRAME: f32 = 1.0 / 60.0;
const SLOW: f32 = 0.1;

/// An ordinary afternoon with nobody at the mouse.
fn day() -> Senses {
    Senses {
        hour: 12,
        minute: 30,
        month: 6,
        day: 15,
        ..Senses::default()
    }
}

fn mouse_at(x: f32, y: f32) -> Senses {
    Senses {
        cursor: Some((x, y)),
        ..day()
    }
}

fn make_brain(seed: u64) -> Brain {
    Brain::new(BOUNDS, 6.0, seed)
}

fn ticks(seconds: f32, dt: f32) -> usize {
    (seconds / dt).round() as usize
}

fn run_with(brain: &mut Brain, seconds: f32, senses: &Senses) {
    for _ in 0..ticks(seconds, FRAME) {
        brain.tick(FRAME, senses);
    }
}

fn run(brain: &mut Brain, seconds: f32) {
    run_with(brain, seconds, &day());
}

/// Tick for a while, calling `see` after every tick.
fn watch(brain: &mut Brain, seconds: f32, senses: &Senses, mut see: impl FnMut(&Brain)) {
    for _ in 0..ticks(seconds, FRAME) {
        brain.tick(FRAME, senses);
        see(brain);
    }
}

/// Tick until `done` says so; false if it never did.
fn run_until(
    brain: &mut Brain,
    limit: f32,
    senses: &Senses,
    done: impl Fn(&Brain) -> bool,
) -> bool {
    for _ in 0..ticks(limit, FRAME) {
        if done(brain) {
            return true;
        }
        brain.tick(FRAME, senses);
    }
    done(brain)
}

/// What he is up to: the action, or else the state.
fn doing(brain: &Brain) -> (State, Option<Act>) {
    (
        brain.state,
        if brain.state == State::Act {
            brain.act
        } else {
            None
        },
    )
}

fn acting(brain: &Brain, act: Act) -> bool {
    doing(brain) == (State::Act, Some(act))
}

fn count(brain: &Brain, glyph: Glyph) -> usize {
    brain
        .view()
        .particles
        .iter()
        .filter(|speck| speck.glyph == glyph)
        .count()
}

fn notes(brain: &Brain) -> usize {
    count(brain, Glyph::NoteB) + count(brain, Glyph::NoteP) + count(brain, Glyph::NoteY)
}

fn has_prop(brain: &Brain, kind: PropKind) -> bool {
    brain.props().iter().any(|prop| prop.kind == kind)
}

fn draw(brain: &Brain) -> Canvas {
    let mut canvas = Canvas::new();
    compose(brain.view(), &mut canvas);
    canvas
}

/// Put him on the floor, standing idle for a long time.
fn stand_at(brain: &mut Brain, x: f32) {
    brain.x = x;
    brain.y = brain.floor_y();
    brain.state = State::Idle;
    brain.act = None;
    brain.state_left = 1000.0;
    brain.refresh();
}

fn assert_inside(brain: &Brain) {
    let (x, y) = brain.position();
    assert!(x.is_finite() && y.is_finite());
    assert!(x >= brain.bounds.left && x <= brain.right_edge(), "x {x}");
    let (y, floor) = (brain.y, brain.floor_y());
    assert!(
        y >= brain.bounds.top && y <= floor,
        "y {y}, floor {floor}, {:?}",
        doing(brain)
    );
    assert!(brain.props().len() <= MAX_PROPS);
    let size = PROP_SIZE as f32 * brain.unit;
    for prop in brain.props() {
        assert!(
            prop.x >= brain.bounds.left && prop.x <= brain.bounds.right - size,
            "{prop:?}"
        );
        assert!(
            prop.y >= brain.bounds.top && prop.y <= brain.bounds.floor - size,
            "{prop:?}"
        );
    }
}

// ---- the behaviour the Python version had ----

#[test]
fn pet_stays_inside_the_screen_and_does_many_different_things() {
    let mut seen = HashSet::new();
    let senses = mouse_at(400.0, 300.0);
    for seed in 0..8 {
        let mut brain = make_brain(seed);
        for _ in 0..60 * 240 {
            brain.tick(FRAME, &senses);
            seen.insert(doing(&brain));
            assert_inside(&brain);
            draw(&brain);
        }
        assert!(run_until(&mut brain, 20.0, &senses, |brain| {
            brain.state != State::Fall && brain.wall == 0
        }));
        assert_eq!(brain.y, brain.ground_y());
    }
    for state in [State::Idle, State::Walk, State::Fall] {
        assert!(seen.contains(&(state, None)), "{state:?}");
    }
    for act in [
        Act::Wave,
        Act::Sit,
        Act::Sleep,
        Act::Spin,
        Act::Peek,
        Act::Hum,
        Act::Cheer,
    ] {
        assert!(seen.contains(&(State::Act, Some(act))), "{act:?}");
    }
    assert!(seen.len() > 30, "only {} different things", seen.len());
}

#[test]
fn every_action_can_be_started_and_ends() {
    let senses = mouse_at(700.0, 580.0);
    for &(name, _) in COMMANDS {
        let mut brain = make_brain(1);
        brain.tick(FRAME, &senses);
        if matches!(name, "dangle" | "hopdown") {
            let ledge = Ledge {
                left: 100.0,
                right: 500.0,
                y: 400.0,
            };
            brain.set_ledges(&[ledge]);
            brain.x = 300.0;
            brain.y = ledge.y - brain.height;
            brain.support = Some(ledge);
        } else if name == "ledge" {
            brain.set_ledges(&[Ledge {
                left: 0.0,
                right: 800.0,
                y: 500.0,
            }]);
        }
        assert!(brain.do_action(name), "{name}");
        let props = brain.props().len();
        let started = doing(&brain);
        if matches!(name, "butterfly" | "bird" | "cat") {
            assert_eq!(props, 1);
            assert!(
                run_until(&mut brain, 150.0, &senses, |brain| brain.props().is_empty()),
                "{name}"
            );
            continue;
        }
        assert_ne!(started, (State::Idle, None), "{name}");
        let ended = run_until(&mut brain, 60.0, &senses, |brain| {
            draw(brain);
            doing(brain) != started
        });
        assert!(ended, "{name}");
    }
    assert!(!make_brain(1).do_action("no such action"));
    for &(label, name) in Brain::menu_actions() {
        assert!(!label.is_empty());
        assert!(COMMANDS.iter().any(|&(known, _)| known == name), "{name}");
    }
    let grouped: usize = Brain::menu_groups().iter().map(|&(_, count)| count).sum();
    assert_eq!(grouped, Brain::menu_actions().len());
}

#[test]
fn walking_moves_in_the_facing_direction() {
    let mut brain = make_brain(1);
    brain.state = State::Walk;
    brain.facing = 1;
    brain.state_left = 10.0;
    brain.x = 100.0;
    run(&mut brain, 0.5);
    assert!(brain.x > 100.0);
    assert!(matches!(brain.view().pose, Pose::WalkA | Pose::WalkB));
}

#[test]
fn chasing_runs_to_the_mouse_and_cheers() {
    let mut brain = make_brain(1);
    let senses = mouse_at(600.0, 580.0);
    brain.tick(FRAME, &senses);
    stand_at(&mut brain, 50.0);
    assert!(brain.do_action("chase"));
    assert!(run_until(&mut brain, 4.0, &senses, |brain| acting(
        brain,
        Act::Cheer
    )));
    assert!((brain.x + brain.width / 2.0 - 600.0).abs() < 30.0);
}

#[test]
fn eyes_follow_a_nearby_mouse() {
    let mut brain = make_brain(1);
    stand_at(&mut brain, 300.0);
    brain.tick(FRAME, &mouse_at(700.0, 570.0));
    assert_eq!(brain.view().facing, 1);
    brain.tick(FRAME, &mouse_at(100.0, 570.0));
    assert_eq!(brain.view().facing, -1);
    brain.tick(FRAME, &mouse_at(348.0, 300.0));
    assert_eq!(brain.view().pose, Pose::LookUp);
}

#[test]
fn jump_leaves_the_floor_and_comes_back() {
    let mut brain = make_brain(1);
    assert!(brain.do_action("flip"));
    let mut highest = brain.ground_y();
    let mut flipped = false;
    for _ in 0..120 {
        brain.tick(FRAME, &day());
        highest = highest.min(brain.y);
        flipped |= brain.view().flip;
    }
    assert!(highest < brain.ground_y() - 60.0);
    assert!(flipped);
    assert!(brain.y == brain.ground_y() && brain.state != State::Fall);
}

#[test]
fn dragged_pet_follows_the_mouse_then_falls_back_to_the_floor() {
    let mut brain = make_brain(1);
    brain.grab();
    brain.drag_to(300.0, 100.0);
    run(&mut brain, 1.0);
    assert_eq!(brain.position(), (300.0, 100.0));
    assert_eq!(brain.view().pose, Pose::Held);

    brain.release();
    brain.tick(FRAME, &day());
    assert!(brain.state == State::Fall && brain.y > 100.0 && brain.x == 300.0);
    run(&mut brain, 0.8);
    assert_eq!(brain.y, brain.ground_y());
    assert_eq!(brain.state, State::Idle);
}

#[test]
fn thrown_pet_flies_sideways_and_bounces() {
    let mut brain = make_brain(1);
    brain.grab();
    let mut x = 100.0;
    brain.drag_to(x, 300.0);
    for _ in 0..10 {
        x += 20.0;
        brain.drag_to(x, 300.0);
        brain.tick(FRAME, &day());
    }
    brain.release();
    assert!(brain.air == Air::Throw && brain.vx > 300.0);
    let mut rose_again = false;
    for _ in 0..300 {
        let was_on_floor = brain.y == brain.ground_y();
        brain.tick(FRAME, &day());
        rose_again |= was_on_floor && brain.state == State::Fall && brain.vy < 0.0;
    }
    assert!(rose_again);
    assert!(brain.x > x);
    assert!(brain.y == brain.ground_y() && brain.state != State::Fall);
}

#[test]
fn shaking_makes_the_pet_dizzy() {
    let mut brain = make_brain(1);
    brain.grab();
    let floor = brain.ground_y();
    brain.drag_to(400.0, floor);
    for i in 0..40 {
        brain.drag_to(if (i / 3) % 2 == 1 { 460.0 } else { 340.0 }, floor);
        brain.tick(FRAME, &day());
    }
    assert!(matches!(brain.view().pose, Pose::DizzyA | Pose::DizzyB));
    run(&mut brain, 0.5);
    brain.release();
    run(&mut brain, 0.5);
    assert!(acting(&brain, Act::Dizzy));
    assert!(matches!(
        brain.view().pose,
        Pose::DizzyA | Pose::DizzyB | Pose::Squash
    ));
}

#[test]
fn drag_is_clamped_to_the_screen() {
    let mut brain = make_brain(1);
    brain.grab();
    brain.drag_to(-500.0, 5000.0);
    assert_eq!(brain.position(), (BOUNDS.left, brain.ground_y()));
    brain.drag_to(5000.0, -500.0);
    assert_eq!(brain.position(), (BOUNDS.right - brain.width, BOUNDS.top));
}

#[test]
fn click_pets_or_startles_and_wakes_a_sleeping_pet() {
    let mut outcomes = HashSet::new();
    for seed in 0..20 {
        let mut brain = make_brain(seed);
        brain.grab();
        brain.poke();
        outcomes.insert(brain.act);
    }
    assert_eq!(
        outcomes,
        HashSet::from([Some(Act::Love), Some(Act::Crouch)])
    );

    let mut brain = make_brain(1);
    assert!(brain.do_action("sleep"));
    run(&mut brain, 3.0);
    assert!(count(&brain, Glyph::Zzz) > 0);
    brain.grab();
    brain.poke();
    assert!(acting(&brain, Act::Wake));
}

#[test]
fn ctrl_pat_stays_on_its_ledge_and_restores_normal_size_after_release() {
    let mut brain = make_brain(1);
    let ledge = Ledge {
        left: 100.0,
        right: 600.0,
        y: 350.0,
    };
    brain.set_ledges(&[ledge]);
    brain.x = 300.0;
    brain.y = ledge.y - brain.height;
    brain.support = Some(ledge);
    let position = brain.position();
    brain.start_pat();
    let mut compressed = false;
    for _ in 0..180 {
        brain.tick(FRAME, &day());
        assert_eq!(brain.position(), position);
        assert_eq!(brain.support, Some(ledge));
        assert_ne!(brain.state, State::Held);
        compressed |= brain.view().pat.is_some_and(|frame| frame.squash > 0);
    }
    assert!(compressed);
    brain.end_pat();
    run(&mut brain, 0.7);
    assert_eq!(brain.view().pat, None);
    brain.start_pat();
    brain.grab();
    assert_eq!(brain.view().pat, None);
    assert_eq!(brain.state, State::Held);
}

#[test]
fn ctrl_pat_keeps_dsh_typing_at_the_laptop() {
    let mut brain = make_brain(1);
    let senses = Senses {
        dsh_working: true,
        ..day()
    };
    brain.tick(FRAME, &senses);
    brain.start_pat();
    let position = brain.position();
    let mut poses = HashSet::new();
    for _ in 0..120 {
        brain.tick(FRAME, &senses);
        assert!(acting(&brain, Act::Laptop));
        assert_eq!(brain.view().item, Item::Laptop);
        assert!(brain.view().pat.is_some());
        assert_eq!(brain.position(), position);
        poses.insert(brain.view().pose);
    }
    assert!(poses.contains(&Pose::SitTypeA) && poses.contains(&Pose::SitTypeB));
    brain.cancel_pat();
    assert_eq!(brain.view().pat, None);
    brain.tick(FRAME, &senses);
    assert!(acting(&brain, Act::Laptop));
}

#[test]
fn rubbing_the_mouse_over_the_pet_makes_hearts() {
    let mut brain = make_brain(1);
    for _ in 0..30 {
        brain.stroke(12.0);
    }
    assert!(acting(&brain, Act::Love));
    run(&mut brain, 1.0);
    assert!(count(&brain, Glyph::Heart) > 0);
}

#[test]
fn music_starts_a_dance_that_changes_on_the_reported_beats() {
    let mut brain = make_brain(1);
    assert!(brain.do_action("sleep"));
    brain.set_music(true);
    assert!(acting(&brain, Act::Wake));
    run(&mut brain, 0.9);
    assert!(acting(&brain, Act::Dance));

    let mut moves = HashSet::new();
    let mut views: Vec<View> = Vec::new();
    for beat in 0..64 {
        brain.beat(if beat % 8 == 0 { 2.0 } else { 1.0 });
        assert_eq!(brain.beat_age, 0.0);
        for _ in 0..24 {
            brain.tick(FRAME, &day());
            let bare = View {
                particles: Default::default(),
                ..brain.view().clone()
            };
            if !views.contains(&bare) {
                views.push(bare);
            }
        }
        moves.insert(brain.dance_move);
        assert_inside(&brain);
    }
    assert_eq!(brain.beat_i, 64);
    assert!((brain.beat_period - 0.4).abs() < 0.02);
    assert!(moves.len() >= 4 && moves.iter().all(|step| DANCE_MOVES.contains(step)));
    assert!(
        views.len() > 15,
        "{} different pictures of him",
        views.len()
    );

    brain.grab();
    brain.drag_to(200.0, 200.0);
    brain.release();
    run(&mut brain, 2.0);
    assert!(acting(&brain, Act::Dance));

    brain.set_music(false);
    assert!(acting(&brain, Act::Cheer));
    run(&mut brain, 3.0);
    assert!(!acting(&brain, Act::Dance));
}

#[test]
fn dance_keeps_its_own_time_when_no_beats_are_reported() {
    let mut brain = make_brain(1);
    brain.set_music(true);
    run(&mut brain, 10.0);
    assert!((17..=21).contains(&brain.beat_i), "{}", brain.beat_i);
    assert!(notes(&brain) > 0);
}

fn dance_moves_at(period: f32, energy: f32, beats: usize) -> HashSet<Move> {
    let mut brain = make_brain(1);
    brain.set_music(true);
    brain.set_energy(energy);
    let mut moves = HashSet::new();
    for _ in 0..beats {
        brain.beat(1.0);
        run(&mut brain, period);
        if brain.beat_i > 12 {
            moves.insert(brain.dance_move);
        }
    }
    moves
}

#[test]
fn dance_style_follows_the_tempo_and_loudness_of_the_music() {
    let within = |moves: &HashSet<Move>, set: &[Move]| moves.iter().all(|step| set.contains(step));
    assert!(within(&dance_moves_at(0.75, 0.5, 80), CALM_MOVES));
    assert!(within(&dance_moves_at(0.35, 0.5, 80), WILD_MOVES));
    assert!(within(&dance_moves_at(0.5, 0.1, 80), CALM_MOVES));
    assert!(within(&dance_moves_at(0.5, 0.9, 80), WILD_MOVES));
    let usual = dance_moves_at(0.5, 0.5, 200);
    assert!(!within(&usual, CALM_MOVES) && !within(&usual, WILD_MOVES));
}

#[test]
fn a_hard_beat_after_a_break_makes_the_pet_jump() {
    let mut brain = make_brain(1);
    brain.set_music(true);
    for _ in 0..12 {
        brain.beat(1.0);
        run(&mut brain, 0.5);
    }
    brain.beat(2.5);
    assert!(acting(&brain, Act::Dance)); // no break before it, so just an accent

    run(&mut brain, 2.0);
    brain.beat(2.5);
    assert!(acting(&brain, Act::Crouch));
    run(&mut brain, 0.3);
    assert!(brain.state == State::Fall && brain.air == Air::Flip);
    run(&mut brain, 2.0);
    assert!(acting(&brain, Act::Dance) && brain.y == brain.ground_y());
}

#[test]
fn a_new_song_gets_a_fresh_move_and_a_burst_of_notes() {
    let mut brain = make_brain(1);
    brain.new_song();
    assert_eq!(brain.particle_count, 0);
    brain.set_music(true);
    run(&mut brain, 0.1);
    let before = brain.dance_move;
    brain.new_song();
    assert_ne!(brain.dance_move, before);
    assert_eq!(notes(&brain), 3);
}

#[test]
fn held_pet_kicks_on_the_beat() {
    let mut brain = make_brain(1);
    brain.set_music(true);
    brain.grab();
    run(&mut brain, 1.0);
    assert_eq!(brain.view().pose, Pose::Held);
    brain.beat(1.0);
    assert!(matches!(brain.view().pose, Pose::HeldA | Pose::HeldB));
}

#[test]
fn snow_falls_only_with_the_hat_on() {
    let mut brain = make_brain(1);
    run(&mut brain, 5.0);
    assert_eq!(count(&brain, Glyph::Snow), 0);
    brain.set_hat(true);
    assert!(brain.hat() && brain.view().hat);
    let mut most = 0;
    for _ in 0..600 {
        brain.tick(FRAME, &day());
        most = most.max(count(&brain, Glyph::Snow));
        draw(&brain);
    }
    assert!((2..=5).contains(&most), "{most}");
}

// ---- what the shell relies on ----

#[test]
fn a_slow_tick_is_enough_when_he_rests_and_everything_slow_still_works() {
    let mut brain = make_brain(3);
    stand_at(&mut brain, 300.0);
    brain.tick(SLOW, &day());
    assert!(!brain.lively());
    brain.set_hat(true);
    let mut blinked = false;
    let mut most_snow = 0;
    let mut same = 0;
    for _ in 0..ticks(30.0, SLOW) {
        let before = brain.view().clone();
        brain.tick(SLOW, &day());
        blinked |= brain.view().pose == Pose::Blink;
        most_snow = most_snow.max(count(&brain, Glyph::Snow));
        same += usize::from(*brain.view() == before);
        assert!(!brain.lively());
    }
    assert!(blinked);
    assert!((2..=5).contains(&most_snow));
    brain.set_hat(false);
    run(&mut brain, 5.0);
    let before = brain.view().clone();
    brain.next_blink = 100.0;
    brain.tick(SLOW, &day());
    assert!(
        *brain.view() == before,
        "nothing to redraw while he just stands"
    );
    assert!(same > 0);

    assert!(brain.do_action("sleep"));
    let mut most_zs = 0;
    for _ in 0..ticks(10.0, SLOW) {
        brain.tick(SLOW, &day());
        most_zs = most_zs.max(count(&brain, Glyph::Zzz));
        assert!(!brain.lively());
    }
    assert!(most_zs >= 1);

    assert!(brain.do_action("walk"));
    assert!(brain.lively());
    assert!(brain.do_action("jump"));
    assert!(brain.lively());
    stand_at(&mut brain, 300.0);
    assert!(brain.do_action("ball"));
    brain.grab();
    assert!(brain.lively());
}

#[test]
fn he_can_be_grabbed_out_of_anything() {
    for &(name, _) in COMMANDS {
        for delay in [0.0, 0.3, 1.5] {
            let mut brain = make_brain(5);
            brain.set_ledges(&[Ledge {
                left: 0.0,
                right: 800.0,
                y: 500.0,
            }]);
            brain.do_action(name);
            run(&mut brain, delay);
            brain.grab();
            assert_eq!(brain.state, State::Held, "{name}");
            brain.drag_to(400.0, 200.0);
            brain.tick(FRAME, &day());
            assert_eq!(brain.position(), (400.0, 200.0), "{name}");
            assert!(
                matches!(brain.view().pose, Pose::Held | Pose::HeldA | Pose::HeldB),
                "{name}"
            );
            assert_eq!(brain.view().tilt, 0);
            brain.release();
            assert!(run_until(&mut brain, 5.0, &day(), |brain| brain.state != State::Fall));
        }
    }
}

#[test]
fn a_changed_screen_keeps_him_and_his_things_inside() {
    let mut brain = make_brain(2);
    stand_at(&mut brain, 700.0);
    assert!(brain.do_action("ball"));
    brain.set_bounds(Bounds {
        left: 0.0,
        right: 500.0,
        top: 0.0,
        floor: 400.0,
    });
    assert_inside(&brain);
    assert_eq!(brain.y, 400.0 - brain.height);
    for _ in 0..600 {
        brain.tick(FRAME, &day());
        assert_inside(&brain);
    }
    // A screen smaller than the pet must not break anything either.
    brain.set_bounds(Bounds {
        left: 0.0,
        right: 50.0,
        top: 0.0,
        floor: 30.0,
    });
    for _ in 0..600 {
        brain.tick(FRAME, &day());
        assert!(brain.position().0.is_finite() && brain.position().1.is_finite());
    }
}

#[test]
fn resting_toys_fall_when_the_floor_moves_down() {
    let mut brain = fresh();
    for kind in [PropKind::Ball, PropKind::Cookie, PropKind::Gift] {
        assert!(brain
            .add_prop(
                kind,
                100.0,
                BOUNDS.floor - brain.prop_size(),
                PropSim {
                    rest: true,
                    life: 60.0,
                    ..PropSim::default()
                },
            )
            .is_some());
    }
    brain.grab();
    let old_floor = BOUNDS.floor - brain.prop_size();
    brain.set_bounds(Bounds {
        floor: BOUNDS.floor + 100.0,
        ..BOUNDS
    });
    assert!(brain.sims[..brain.prop_count].iter().all(|sim| !sim.rest));
    brain.tick(FRAME, &day());
    assert!(brain.props().iter().all(|prop| prop.y > old_floor));
    run(&mut brain, 3.0);
    let new_floor = brain.bounds.floor - brain.prop_size();
    for prop in brain.props() {
        assert!((prop.y - new_floor).abs() < 0.01, "{prop:?}");
    }
    assert_eq!(brain.props().len(), 3);
}

#[test]
fn the_size_of_the_pet_follows_the_scale() {
    for scale in [1.0, 3.0, 6.0, 9.0] {
        let mut brain = Brain::new(BOUNDS, scale, 4);
        assert_eq!(brain.position().1, BOUNDS.floor - 10.0 * scale);
        assert!(brain.do_action("jump"));
        let mut highest = brain.y;
        for _ in 0..180 {
            brain.tick(FRAME, &day());
            highest = highest.min(brain.y);
            assert_inside(&brain);
        }
        // A jump is as high next to the pet at any size.
        let rise = (brain.floor_y() - highest) / brain.height;
        assert!((0.7..1.6).contains(&rise), "{rise}");
    }
}

// ---- new small actions ----

/// Start an action and collect what shows until it is over.
struct Seen {
    poses: HashSet<Pose>,
    glyphs: HashSet<Glyph>,
    items: HashSet<(Item, u8)>,
    bubbles: HashSet<Bubble>,
    mouths: HashSet<Mouth>,
    tilts: HashSet<i8>,
    props: HashSet<(PropKind, u8)>,
    flipped: bool,
    moved: f32,
    lasted: f32,
    then: (State, Option<Act>),
}

fn perform(brain: &mut Brain, name: &str, senses: &Senses) -> Seen {
    assert!(brain.do_action(name), "{name}");
    let started = doing(brain);
    let from = brain.x;
    let mut seen = Seen {
        poses: HashSet::new(),
        glyphs: HashSet::new(),
        items: HashSet::new(),
        bubbles: HashSet::new(),
        mouths: HashSet::new(),
        tilts: HashSet::new(),
        props: HashSet::new(),
        flipped: false,
        moved: 0.0,
        lasted: 0.0,
        then: started,
    };
    while doing(brain) == started {
        assert!(seen.lasted < 30.0, "{name} never ends");
        brain.tick(FRAME, senses);
        seen.lasted += FRAME;
        let view = brain.view();
        seen.poses.insert(view.pose);
        seen.glyphs
            .extend(view.particles.iter().map(|speck| speck.glyph));
        seen.items.insert((view.item, view.item_frame));
        seen.bubbles.insert(view.bubble);
        seen.mouths.insert(view.mouth);
        seen.tilts.insert(view.tilt);
        seen.props
            .extend(brain.props().iter().map(|prop| (prop.kind, prop.frame)));
        seen.flipped |= view.flip;
        seen.moved = seen.moved.max((brain.x - from).abs());
        assert_inside(brain);
        draw(brain);
    }
    seen.then = doing(brain);
    seen
}

fn fresh() -> Brain {
    let mut brain = make_brain(11);
    stand_at(&mut brain, 400.0);
    brain
}

#[test]
fn sneeze_recoils_with_a_puff() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "sneeze", &day());
    assert!(seen.glyphs.contains(&Glyph::Puff));
    assert!(seen.poses.contains(&Pose::Nod) && seen.mouths.contains(&Mouth::Open));
    assert!(seen.moved > 0.0 && seen.lasted < 2.0);
}

#[test]
fn yawn_opens_the_mouth_and_comes_before_sleep() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "yawn", &day());
    assert!(seen.mouths.contains(&Mouth::Open) && seen.poses.contains(&Pose::Stretch));

    // Left to himself at night he yawns before every sleep he chooses.
    let night = Senses { hour: 2, ..day() };
    let mut brain = make_brain(4);
    let mut before = doing(&brain);
    let mut sleeps = 0;
    for _ in 0..ticks(600.0, SLOW) {
        brain.tick(SLOW, &night);
        let now = doing(&brain);
        if now != before && now == (State::Act, Some(Act::Sleep)) {
            assert_eq!(before, (State::Act, Some(Act::Yawn)));
            sleeps += 1;
        }
        before = now;
    }
    assert!(sleeps >= 2);
}

#[test]
fn hiccups_jolt_him_a_few_times() {
    let mut brain = fresh();
    let mut jolts = 0;
    let mut up = false;
    assert!(brain.do_action("hiccup"));
    let mut said = false;
    while acting(&brain, Act::Hiccup) {
        brain.tick(FRAME, &day());
        let now = brain.view().dy < 0;
        jolts += usize::from(now && !up);
        up = now;
        said |= brain.view().bubble == Bubble::Hic;
    }
    assert!((2..=5).contains(&jolts), "{jolts}");
    assert!(said);
}

#[test]
fn tripping_lands_him_flat_and_he_gets_up_dizzy() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "trip", &day());
    assert!(seen.poses.contains(&Pose::Lie) && seen.tilts.len() > 1);
    assert!(seen.glyphs.contains(&Glyph::Dust) && seen.moved > 5.0);
    assert_eq!(seen.then, (State::Act, Some(Act::Dizzy)));

    // It happens by itself on some aimless runs.
    let mut tripped = false;
    for seed in 0..40 {
        let mut brain = make_brain(seed);
        assert!(brain.do_action("run"));
        tripped |= run_until(&mut brain, 3.0, &day(), |brain| acting(brain, Act::Trip));
    }
    assert!(tripped);
}

#[test]
fn a_run_ends_in_a_skid_with_dust() {
    let mut brain = fresh();
    assert!(brain.do_action("run"));
    brain.facing = 1;
    brain.state_left = 0.5;
    let ended = run_until(&mut brain, 4.0, &day(), |brain| brain.state != State::Walk);
    assert!(ended);
    if acting(&brain, Act::Skid) {
        let from = brain.x;
        let mut dust = false;
        while acting(&brain, Act::Skid) {
            brain.tick(FRAME, &day());
            dust |= count(&brain, Glyph::Dust) > 0;
        }
        assert!(dust && brain.x - from > 10.0);
    } else {
        assert!(acting(&brain, Act::Trip));
    }
    let mut brain = fresh();
    let seen = perform(&mut brain, "skid", &day());
    assert!(seen.glyphs.contains(&Glyph::Dust) && seen.moved > 10.0 && seen.lasted < 1.0);
}

#[test]
fn double_take_looks_twice() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "doubletake", &day());
    assert!(seen.poses.contains(&Pose::Stand) && seen.poses.contains(&Pose::Surprised));
    assert!(seen.glyphs.contains(&Glyph::Bang));
}

#[test]
fn sneaking_is_slow_and_on_tiptoe() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "sneak", &day());
    assert!(seen.poses.contains(&Pose::TiptoeA) && seen.poses.contains(&Pose::TiptoeB));
    assert!(seen.moved > 20.0 && seen.moved / seen.lasted < WALK_SPEED);
}

#[test]
fn roll_and_cartwheel_go_head_over_heels_along_the_floor() {
    for name in ["roll", "cartwheel"] {
        let mut brain = fresh();
        let seen = perform(&mut brain, name, &day());
        assert!(
            seen.tilts.contains(&1) && seen.tilts.contains(&-1) && seen.flipped,
            "{name}"
        );
        assert!(seen.moved > 60.0, "{name}");
        assert_eq!(brain.y, brain.ground_y());
        // Against the edge of the screen he turns round instead of leaving.
        let mut brain = fresh();
        brain.x = brain.right_edge() - 10.0;
        brain.facing = 1;
        perform(&mut brain, name, &day());
    }
}

#[test]
fn pushups_go_down_and_up_and_make_him_sweat() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "pushups", &day());
    assert!(seen.poses.contains(&Pose::PlankUp) && seen.poses.contains(&Pose::PlankDown));
    assert!(seen.glyphs.contains(&Glyph::Drop));
}

#[test]
fn bow_bends_down_and_smiles() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "bow", &day());
    assert!(seen.poses.contains(&Pose::Bow) && seen.poses.contains(&Pose::Happy));
}

#[test]
fn juggling_keeps_three_stars_in_the_air() {
    let mut brain = fresh();
    assert!(brain.do_action("juggle"));
    let mut heights = HashSet::new();
    let mut most = 0;
    while acting(&brain, Act::Juggle) {
        brain.tick(FRAME, &day());
        most = most.max(count(&brain, Glyph::Star));
        heights.extend(
            brain
                .view()
                .particles
                .iter()
                .filter(|s| s.glyph == Glyph::Star)
                .map(|s| s.y),
        );
        draw(&brain);
    }
    assert_eq!(most, 3);
    assert!(heights.len() >= 5);
    assert!(heights.iter().all(|&y| (y as usize) < PAD_TOP));
    // Now and then a star lands on his head.
    let mut ends = HashSet::new();
    for seed in 0..30 {
        let mut brain = make_brain(seed);
        ends.insert(perform(&mut brain, "juggle", &day()).then);
    }
    assert!(ends.contains(&(State::Act, Some(Act::Dizzy))) && ends.len() > 1);
}

#[test]
fn gum_bubble_grows_and_pops() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "gum", &day());
    for size in 0..4 {
        assert!(seen.items.contains(&(Item::Gum, size)), "{size}");
    }
    assert!(seen.glyphs.contains(&Glyph::Pop) && seen.poses.contains(&Pose::Surprised));
    assert_eq!(brain.view().item, Item::None);
}

#[test]
fn reading_and_the_phone_show_what_he_holds() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "read", &day());
    assert!(seen.items.contains(&(Item::Book, 0)) && seen.poses.contains(&Pose::SitDown));
    assert!(
        seen.items
            .iter()
            .filter(|(item, _)| *item == Item::Book)
            .count()
            > 1,
        "pages turn"
    );
    let mut brain = fresh();
    let seen = perform(&mut brain, "phone", &day());
    assert!(seen.items.contains(&(Item::Phone, 0)) && seen.poses.contains(&Pose::LookDown));
    assert!(seen.poses.contains(&Pose::Happy));
}

#[test]
fn pastimes_show_what_he_holds() {
    for (name, item, frames) in [
        ("coffee", Item::Mug, 2),
        ("yoyo", Item::Yoyo, 5),
        ("rope", Item::Rope, 2),
        ("weights", Item::Barbell, 3),
        ("hoop", Item::Hoop, 2),
        ("umbrella", Item::Umbrella, 1),
        ("bubbles", Item::Wand, 1),
        ("photo", Item::Camera, 2),
        ("skate", Item::Board, 1),
    ] {
        let mut brain = fresh();
        let seen = perform(&mut brain, name, &day());
        for frame in 0..frames {
            assert!(seen.items.contains(&(item, frame)), "{name} {frame}");
        }
        assert_eq!(brain.view().item, Item::None, "{name}");
    }
}

#[test]
fn pastimes_leave_their_marks() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "umbrella", &day());
    assert!(seen.glyphs.contains(&Glyph::Drop) && seen.poses.contains(&Pose::Hug));
    let mut brain = fresh();
    assert!(perform(&mut brain, "bubbles", &day())
        .glyphs
        .contains(&Glyph::Soap));
    let mut brain = fresh();
    assert!(perform(&mut brain, "photo", &day())
        .glyphs
        .contains(&Glyph::Flash));
    let mut brain = fresh();
    let seen = perform(&mut brain, "skate", &day());
    assert!(seen.moved > 100.0 && seen.then == (State::Act, Some(Act::Skid)));
    // Meditating he hangs in the air with his eyes shut, and lands after.
    let mut brain = fresh();
    assert!(brain.do_action("meditate"));
    let mut highest = 0;
    watch(&mut brain, 5.0, &day(), |brain| {
        assert_eq!(brain.view().pose, Pose::Sleep);
        highest = highest.min(brain.view().dy);
    });
    assert!(highest <= -3 && brain.view().dy < 0);
    assert!(run_until(&mut brain, 10.0, &day(), |brain| !acting(
        brain,
        Act::Meditate
    )));
    assert_eq!((brain.view().pose, brain.view().dy), (Pose::Squash, 0));
}

#[test]
fn balloons_fly_off_or_burst_and_fish_bite_or_not() {
    let (mut flown, mut burst, mut caught, mut skunked) = (false, false, false, false);
    for seed in 0..30 {
        let mut brain = make_brain(seed);
        stand_at(&mut brain, 400.0);
        let seen = perform(&mut brain, "balloon", &day());
        assert!(
            seen.items.contains(&(Item::Balloon, 0)) && seen.items.contains(&(Item::Balloon, 1))
        );
        if seen.glyphs.contains(&Glyph::Pop) {
            burst = true;
            assert!(
                seen.poses.contains(&Pose::Surprised) && !seen.items.contains(&(Item::Balloon, 2))
            );
        } else {
            flown = true;
            assert!(
                seen.items.contains(&(Item::Balloon, 2))
                    && seen.items.contains(&(Item::Balloon, 3))
            );
        }

        let mut brain = make_brain(seed);
        stand_at(&mut brain, 400.0);
        let seen = perform(&mut brain, "fish", &day());
        assert!(seen.items.contains(&(Item::Rod, 0)));
        if seen.then == (State::Act, Some(Act::Sigh)) {
            skunked = true;
            assert!(!seen.items.contains(&(Item::Rod, 2)) && seen.poses.contains(&Pose::SadSit));
        } else {
            caught = true;
            assert!(seen.items.contains(&(Item::Rod, 2)) && seen.bubbles.contains(&Bubble::Yay));
            assert!(seen.glyphs.contains(&Glyph::Bang));
        }
    }
    assert!(flown && burst && caught && skunked);
}

#[test]
fn dozing_off_on_his_feet_ends_with_a_jolt() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "doze", &day());
    assert!(seen.poses.contains(&Pose::Nod) && seen.poses.contains(&Pose::Surprised));
    assert!(seen.glyphs.contains(&Glyph::Bang));
    // It is a thing of the night.
    let night = Senses { hour: 1, ..day() };
    let mut dozed = false;
    let mut gazed = false;
    for seed in 0..6 {
        let mut brain = make_brain(seed);
        for _ in 0..ticks(300.0, SLOW) {
            brain.tick(SLOW, &night);
            dozed |= acting(&brain, Act::Doze);
            gazed |= acting(&brain, Act::Stargaze);
        }
        let mut brain = make_brain(seed);
        for _ in 0..ticks(300.0, SLOW) {
            brain.tick(SLOW, &day());
            assert!(!acting(&brain, Act::Doze) && !acting(&brain, Act::Stargaze));
        }
    }
    assert!(dozed && gazed);
}

#[test]
fn stargazing_sees_a_shooting_star() {
    let mut brain = fresh();
    let mut places = HashSet::new();
    assert!(brain.do_action("stargaze"));
    let mut poses = HashSet::new();
    while acting(&brain, Act::Stargaze) {
        brain.tick(FRAME, &day());
        poses.insert(brain.view().pose);
        for prop in brain
            .props()
            .iter()
            .filter(|prop| prop.kind == PropKind::Star)
        {
            assert!(prop.y < brain.y - brain.height);
            places.insert((prop.x as i32, prop.y as i32));
        }
        assert_inside(&brain);
    }
    assert!(places.len() > 10, "the star flies");
    assert!(!has_prop(&brain, PropKind::Star));
    assert!(poses.contains(&Pose::SitUp) && poses.contains(&Pose::SitHappy));
}

#[test]
fn a_butterfly_wanders_by_and_he_watches_and_jumps_at_it() {
    let mut watched = false;
    let mut jumped = false;
    let mut looked = HashSet::new();
    for seed in 0..6 {
        let mut brain = make_brain(seed);
        stand_at(&mut brain, 400.0);
        assert!(brain.do_action("butterfly"));
        let mut frames = HashSet::new();
        let gone = (0..ticks(40.0, FRAME)).any(|_| {
            brain.tick(FRAME, &day());
            assert_inside(&brain);
            if acting(&brain, Act::Watch) {
                watched = true;
                looked.insert(brain.view().facing);
            }
            jumped |= brain.state == State::Fall && brain.air == Air::Reach;
            frames.extend(brain.props().iter().map(|prop| prop.frame));
            !has_prop(&brain, PropKind::Butterfly)
        });
        assert!(gone, "it flies away in the end");
        assert!(frames.len() >= 2, "its wings beat");
    }
    assert!(watched && jumped);
    assert!(looked.len() >= 2, "his eyes follow it");
}

#[test]
fn a_bird_visits_lands_on_him_or_by_him_and_leaves() {
    let (mut perched, mut greeted, mut waved_off) = (false, false, false);
    for seed in 0..12 {
        let mut brain = make_brain(seed);
        stand_at(&mut brain, 400.0);
        assert!(brain.do_action("bird"));
        let mut frames = HashSet::new();
        let mut was_perched = false;
        let gone = (0..ticks(60.0, FRAME)).any(|_| {
            brain.tick(FRAME, &day());
            assert_inside(&brain);
            frames.extend(
                brain
                    .props()
                    .iter()
                    .map(|prop| prop.frame % sprites::BIRD_POSES),
            );
            greeted |= acting(&brain, Act::Greet);
            if acting(&brain, Act::Perch) {
                // It sits right on top of his head, in the middle.
                let bird = brain
                    .props()
                    .iter()
                    .find(|prop| prop.kind == PropKind::Bird)
                    .unwrap();
                let size = PROP_SIZE as f32 * brain.unit;
                let head = brain.y
                    + (sprites::head_top(brain.view().pose) as f32 + f32::from(brain.view().dy))
                        * brain.unit;
                // (He ducks a row under a peck a tick before it follows.)
                assert!(
                    (bird.y + size - head).abs() < brain.unit + 0.01,
                    "{} {head}",
                    bird.y + size
                );
                assert!((bird.x + size / 2.0 - brain.centre().0).abs() < 0.01);
                was_perched = true;
            } else if was_perched && acting(&brain, Act::Wave) {
                waved_off = true;
            }
            !has_prop(&brain, PropKind::Bird)
        });
        assert!(gone, "it flies away in the end");
        assert!(frames.len() >= 3, "it flaps and stands");
        perched |= was_perched;
    }
    assert!(perched && greeted && waved_off);
}

#[test]
fn a_bird_rides_along_but_not_through_the_air() {
    let mut brain = make_brain(3);
    stand_at(&mut brain, 400.0);
    assert!(brain.do_action("bird"));
    let index = brain.find(PropKind::Bird).unwrap();
    brain.sims[index].rest = true;
    brain.sims[index].life = 24.0;
    assert!(run_until(&mut brain, 10.0, &day(), |brain| brain.bird_on_head()));
    // Walking, it stays on.
    assert!(brain.do_action("walk"));
    let from = brain.x;
    run(&mut brain, 1.5);
    assert!(brain.bird_on_head() && (brain.x - from).abs() > 50.0);
    let bird = brain.props()[brain.find(PropKind::Bird).unwrap()];
    assert!((bird.x + PROP_SIZE as f32 * brain.unit / 2.0 - brain.centre().0).abs() < 0.01);
    // Picked up, it is off.
    brain.grab();
    brain.tick(FRAME, &day());
    assert!(!brain.bird_on_head());
    brain.release();
    assert!(run_until(&mut brain, 12.0, &day(), |brain| !has_prop(
        brain,
        PropKind::Bird
    )));
}

#[test]
fn a_still_mouse_nearby_gets_stalked_and_pounced_on() {
    let mouse = mouse_at(700.0, 580.0);
    let mut brain = fresh();
    run_with(&mut brain, 2.0, &mouse);
    assert_eq!(brain.state, State::Idle);
    assert!(run_until(&mut brain, 2.0, &mouse, |brain| brain.goal == Goal::Pounce));
    assert_eq!((brain.gait, brain.facing), (Gait::Sneak, 1));
    assert!(run_until(&mut brain, 12.0, &mouse, |brain| acting(
        brain,
        Act::Wiggle
    )));
    assert!(brain.centre().0 < 700.0 - brain.width);
    assert!(run_until(&mut brain, 2.0, &mouse, |brain| brain.state == State::Fall));
    assert_eq!(brain.air, Air::Pounce);
    assert!(run_until(&mut brain, 2.0, &mouse, |brain| acting(
        brain,
        Act::Cheer
    )));
    assert!(
        (brain.centre().0 - 700.0).abs() < 0.3 * brain.width,
        "lands on it"
    );
    assert_eq!(brain.view().bubble, Bubble::Yay);
    // Not again for a good while.
    stand_at(&mut brain, 400.0);
    run_with(&mut brain, 6.0, &mouse);
    assert_ne!(brain.goal, Goal::Pounce);

    // A mouse that stirs on the way spoils it.
    let mut brain = fresh();
    assert!(run_until(&mut brain, 4.0, &mouse, |brain| brain.goal == Goal::Pounce));
    run_with(&mut brain, 0.5, &mouse);
    brain.tick(FRAME, &mouse_at(705.0, 580.0));
    assert!(acting(&brain, Act::Look));
    assert_eq!(brain.view().bubble, Bubble::Ask);
}

#[test]
fn a_cat_comes_to_be_stroked_and_slips_out_past_the_edge() {
    for seed in 0..6 {
        let mut brain = make_brain(seed);
        stand_at(&mut brain, 400.0);
        assert!(brain.do_action("cat"));
        let (mut poses, mut hearts, mut stroked) = (HashSet::new(), false, false);
        let gone = (0..ticks(150.0, FRAME)).any(|_| {
            brain.tick(FRAME, &day());
            assert_inside(&brain);
            let cat = brain.props().iter().find(|prop| prop.kind == PropKind::Cat);
            poses.extend(cat.map(|cat| cat.frame % sprites::CAT_POSES));
            if acting(&brain, Act::Stroke) {
                stroked = true;
                hearts |= count(&brain, Glyph::SmallHeart) > 0;
                // It sits right against him, on the side he leans to.
                let cat = cat.unwrap();
                let size = PROP_SIZE as f32 * brain.unit;
                let spot = if brain.facing > 0 {
                    brain.x + brain.width
                } else {
                    brain.x - size
                };
                assert_eq!((cat.x, cat.frame % sprites::CAT_POSES), (spot, 2));
            }
            cat.is_none()
        });
        assert!(gone, "it leaves in the end");
        assert!(stroked && hearts, "seed {seed}");
        for pose in [0, 1, 2, 4, 5] {
            assert!(poses.contains(&pose), "pose {pose}");
        }
    }
}

#[test]
fn the_cat_curls_up_beside_him_while_he_sleeps() {
    let away = Senses {
        idle_seconds: 1000.0,
        ..day()
    };
    let mut brain = fresh();
    assert!(brain.do_action("nap"));
    assert!(brain.do_action("cat"));
    let curled = |brain: &Brain| {
        brain
            .props()
            .iter()
            .any(|prop| prop.kind == PropKind::Cat && prop.frame % sprites::CAT_POSES == 3)
    };
    assert!(run_until(&mut brain, 40.0, &away, curled));
    assert!(acting(&brain, Act::Nap) && !brain.lively());
    // However long he sleeps, it stays.
    run_with(&mut brain, 120.0, &away);
    assert!(curled(&brain) && acting(&brain, Act::Nap));
}

#[test]
fn hide_and_seek_takes_him_behind_the_edge_of_the_screen() {
    let mut brain = fresh();
    stand_at(&mut brain, 150.0);
    assert!(brain.do_action("hide"));
    assert_eq!(brain.goal, Goal::Hide(-1));
    assert!(run_until(&mut brain, 10.0, &day(), |brain| acting(
        brain,
        Act::Hide
    )));
    assert_eq!(brain.x, 0.0);
    let mut shifts = HashSet::new();
    let mut eyes = HashSet::new();
    let mut greeted = false;
    watch(&mut brain, 6.0, &day(), |brain| {
        let view = brain.view();
        shifts.insert(view.dx);
        if view.dx == -9 {
            eyes.insert(view.facing);
        }
        greeted |= view.bubble == Bubble::Hi && view.dx == 0;
        assert_eq!(brain.x, 0.0);
    });
    assert!(shifts.contains(&-16) && shifts.contains(&-9) && shifts.contains(&0));
    assert_eq!(eyes, HashSet::from([1]), "he peeks back in");
    assert!(greeted);
    assert!(run_until(&mut brain, 2.0, &day(), |brain| !acting(
        brain,
        Act::Hide
    )));

    // From the right half he goes right, and never from a window top.
    let mut brain = fresh();
    stand_at(&mut brain, 600.0);
    assert!(brain.do_action("hide"));
    assert_eq!(brain.goal, Goal::Hide(1));
    assert!(run_until(&mut brain, 10.0, &day(), |brain| acting(
        brain,
        Act::Hide
    )));
    run(&mut brain, 1.0);
    assert_eq!((brain.view().dx, brain.x), (16, brain.right_edge()));
    let mut brain = fresh();
    let ledge = Ledge {
        left: 100.0,
        right: 500.0,
        y: 400.0,
    };
    brain.set_ledges(&[ledge]);
    brain.x = 300.0;
    brain.y = ledge.y - brain.height;
    brain.support = Some(ledge);
    assert!(!brain.do_action("hide"));
}

#[test]
fn planting_grows_a_flower_that_stays_a_while() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "plant", &day());
    assert!(seen.glyphs.contains(&Glyph::Dust) && seen.poses.contains(&Pose::Happy));
    assert!(
        seen.props.contains(&(PropKind::Flower, 0)),
        "it starts as a sprout"
    );
    assert!(!brain.do_action("plant"), "one flower at a time");
    let size = PROP_SIZE as f32 * brain.unit;
    let mut frames = Vec::new();
    let mut lasted = 0.0;
    while let Some(flower) = brain
        .props()
        .iter()
        .find(|prop| prop.kind == PropKind::Flower)
    {
        assert_eq!(flower.y, BOUNDS.floor - size);
        if frames.last() != Some(&flower.frame) {
            frames.push(flower.frame);
        }
        brain.tick(SLOW, &day());
        lasted += SLOW;
        assert!(lasted < 200.0);
    }
    assert_eq!(frames, [1, 2, 3, 4]);
    assert!(lasted > 40.0);
}

#[test]
fn snow_makes_him_shiver_and_catch_flakes() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "shiver", &day());
    assert!(seen.bubbles.contains(&Bubble::Brr) && seen.poses.contains(&Pose::Hug));
    let mut brain = fresh();
    let seen = perform(&mut brain, "catch", &day());
    assert!(seen.poses.contains(&Pose::Reach) && seen.poses.contains(&Pose::Happy));
    assert!(seen.glyphs.contains(&Glyph::Snow));

    // He does these by himself only when it snows.
    let mut chosen = HashSet::new();
    for hat in [false, true] {
        for seed in 0..6 {
            let mut brain = make_brain(seed);
            brain.set_hat(hat);
            for _ in 0..ticks(300.0, SLOW) {
                brain.tick(SLOW, &day());
                if acting(&brain, Act::Shiver) || acting(&brain, Act::Catch) {
                    chosen.insert((hat, brain.act));
                }
            }
        }
    }
    assert!(
        chosen.contains(&(true, Some(Act::Shiver))) && chosen.contains(&(true, Some(Act::Catch)))
    );
    assert!(chosen.iter().all(|(hat, _)| *hat));
}

#[test]
fn more_little_things_start_show_and_end() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "jacks", &day());
    assert!(seen.poses.contains(&Pose::JackOpen) && seen.poses.contains(&Pose::JackClosed));
    let mut brain = fresh();
    let seen = perform(&mut brain, "skip", &day());
    assert!(seen.glyphs.contains(&Glyph::SmallHeart) && seen.poses.contains(&Pose::Happy));
    let mut brain = fresh();
    let seen = perform(&mut brain, "sigh", &day());
    assert!(seen.glyphs.contains(&Glyph::Puff) && seen.poses.contains(&Pose::Sad));
    let mut brain = fresh();
    let seen = perform(&mut brain, "duck", &day());
    assert!(seen.poses.contains(&Pose::Duck));
    let mut brain = fresh();
    let seen = perform(&mut brain, "drag", &day());
    assert!(seen.poses.contains(&Pose::DragA) && seen.moved / seen.lasted < WALK_SPEED);
}

// ---- speech bubbles ----

#[test]
fn bubbles_are_short_lived_and_rare() {
    let mut brain = fresh();
    let seen = perform(&mut brain, "greet", &day());
    assert!(seen.bubbles.contains(&Bubble::Hi) && seen.poses.contains(&Pose::Wink));
    run(&mut brain, 2.0);
    assert_eq!(brain.view().bubble, Bubble::None);

    // Left alone for ten minutes of an ordinary day he mostly keeps quiet.
    let mut shown = 0;
    let mut total = 0;
    for seed in 0..6 {
        let mut brain = make_brain(seed);
        for _ in 0..ticks(600.0, SLOW) {
            brain.tick(SLOW, &day());
            shown += usize::from(brain.view().bubble != Bubble::None);
            total += 1;
        }
    }
    assert!(shown * 20 < total, "{shown} of {total}");
}

#[test]
fn the_hour_is_told_on_the_hour() {
    let mut brain = fresh();
    let mut senses = Senses {
        hour: 14,
        minute: 59,
        ..day()
    };
    run_with(&mut brain, 2.0, &senses);
    assert_eq!(brain.view().bubble, Bubble::None);
    senses.hour = 15;
    senses.minute = 0;
    brain.tick(FRAME, &senses);
    assert_eq!(brain.view().bubble, Bubble::Hour(15));
    assert!(acting(&brain, Act::Chime) && brain.view().pose == Pose::LookUp);
    run_with(&mut brain, 5.0, &senses);
    assert_eq!(brain.view().bubble, Bubble::None);
    stand_at(&mut brain, 400.0);
    run_with(&mut brain, 50.0, &senses);
    assert!(!acting(&brain, Act::Chime), "once an hour");
    senses.minute = 1;
    run_with(&mut brain, 1.0, &senses);
    // An hour that strikes while he dances is not told late.
    senses.minute = 0;
    brain.set_music(true);
    run_with(&mut brain, 1.0, &senses);
    senses.minute = 20;
    run_with(&mut brain, 1.0, &senses);
    brain.set_music(false);
    stand_at(&mut brain, 400.0);
    run_with(&mut brain, 3.0, &senses);
    assert_eq!(brain.view().bubble, Bubble::None);
    senses.minute = 59;
    run_with(&mut brain, 1.0, &senses);
    senses.hour = 16;
    senses.minute = 0;
    stand_at(&mut brain, 400.0);
    brain.tick(FRAME, &senses);
    assert_eq!(brain.view().bubble, Bubble::Hour(16));

    // Started exactly on the hour he says nothing: no change was seen.
    let mut brain = fresh();
    brain.tick(FRAME, &Senses { minute: 0, ..day() });
    assert_eq!(brain.view().bubble, Bubble::None);
}

// ---- noticing the user ----

#[test]
fn he_sleeps_deeply_while_the_user_is_away_and_greets_them_back() {
    let mut brain = fresh();
    let mut senses = day();
    senses.idle_seconds = AWAY_AFTER - 10.0;
    run_with(&mut brain, 3.0, &senses);
    assert!(!acting(&brain, Act::Nap) && !acting(&brain, Act::Yawn));

    senses.idle_seconds = AWAY_AFTER + 1.0;
    stand_at(&mut brain, 400.0);
    brain.tick(FRAME, &senses);
    assert!(acting(&brain, Act::Yawn));
    run_with(&mut brain, 2.0, &senses);
    assert!(acting(&brain, Act::Nap));
    assert_eq!(brain.view().pose, Pose::Lie);
    assert_eq!(brain.view().bubble, Bubble::Zzz);
    let mut zs = 0;
    for _ in 0..ticks(600.0, SLOW) {
        senses.idle_seconds += SLOW;
        brain.tick(SLOW, &senses);
        assert!(acting(&brain, Act::Nap) && !brain.lively());
        zs = zs.max(count(&brain, Glyph::Zzz));
    }
    assert!(zs >= 1);

    senses.idle_seconds = 0.0;
    let mut order = Vec::new();
    let mut hi = false;
    watch(&mut brain, 6.0, &senses, |brain| {
        if order.last() != Some(&brain.act) {
            order.push(brain.act);
        }
        hi |= brain.view().bubble == Bubble::Hi;
        assert_ne!(
            brain.view().bubble,
            Bubble::Zzz,
            "awake, he stops saying zzz"
        );
    });
    assert_eq!(
        order[..3],
        [Some(Act::Wake), Some(Act::Stretch), Some(Act::Greet)]
    );
    assert!(hi);

    // Music keeps him up however long the user is gone.
    let mut brain = fresh();
    brain.set_music(true);
    senses.idle_seconds = 1000.0;
    run_with(&mut brain, 20.0, &senses);
    assert!(acting(&brain, Act::Dance));
}

#[test]
fn he_types_along_while_the_user_types() {
    let typing = Senses {
        typing: true,
        ..day()
    };
    let mut laptop = false;
    let mut fast_taps = false;
    for seed in 0..6 {
        let mut brain = make_brain(seed);
        for _ in 0..ticks(240.0, FRAME) {
            brain.tick(FRAME, &typing);
            if acting(&brain, Act::Laptop) {
                laptop = true;
                assert_eq!(brain.view().item, Item::Laptop);
                assert!(matches!(brain.view().pose, Pose::SitTypeA | Pose::SitTypeB));
            }
            fast_taps |= acting(&brain, Act::Tap);
        }
    }
    assert!(laptop && fast_taps);

    // When the typing stops he soon puts the laptop away.
    let mut brain = fresh();
    assert!(brain.do_action("laptop"));
    run_with(&mut brain, 5.0, &typing);
    assert!(acting(&brain, Act::Laptop));
    run_with(&mut brain, 2.0, &day());
    assert!(!acting(&brain, Act::Laptop));
    for seed in 0..4 {
        let mut brain = make_brain(seed);
        for _ in 0..ticks(240.0, SLOW) {
            brain.tick(SLOW, &day());
            assert!(!acting(&brain, Act::Laptop));
        }
    }
}

#[test]
fn a_busy_processor_makes_him_sweat() {
    let mut brain = fresh();
    let hot = Senses {
        cpu_load: 0.95,
        ..day()
    };
    run_with(&mut brain, 3.0, &hot);
    assert!(!acting(&brain, Act::Sweat), "a short spike is nothing");
    assert!(run_until(&mut brain, 6.0, &hot, |brain| acting(
        brain,
        Act::Sweat
    )));
    let mut drops = false;
    let mut fans = HashSet::new();
    while acting(&brain, Act::Sweat) {
        brain.tick(FRAME, &hot);
        drops |= count(&brain, Glyph::Drop) > 0;
        fans.insert(brain.view().pose);
    }
    assert!(drops && fans.contains(&Pose::FanA) && fans.contains(&Pose::FanB));
    let mut again = 0;
    let mut was = false;
    for _ in 0..ticks(120.0, SLOW) {
        brain.tick(SLOW, &hot);
        let now = acting(&brain, Act::Sweat);
        again += usize::from(now && !was);
        was = now;
    }
    assert!((1..=5).contains(&again), "{again}");

    let mut brain = fresh();
    run_with(
        &mut brain,
        60.0,
        &Senses {
            cpu_load: 0.5,
            ..day()
        },
    );
    assert!(!acting(&brain, Act::Sweat));
}

#[test]
fn low_battery_wears_him_out() {
    let mut brain = fresh();
    let low = Senses {
        on_battery: true,
        battery_low: true,
        ..day()
    };
    brain.tick(FRAME, &low);
    assert!(acting(&brain, Act::Tired));
    assert_eq!(brain.view().bubble, Bubble::Battery);
    assert_eq!(brain.view().pose, Pose::SadSit);
    let mut gaits = HashSet::new();
    let mut told = 0;
    let mut was = false;
    for _ in 0..ticks(300.0, SLOW) {
        brain.tick(SLOW, &low);
        if brain.state == State::Walk && brain.goal == Goal::None {
            gaits.insert(brain.gait);
        }
        let now = brain.view().bubble == Bubble::Battery;
        told += usize::from(now && !was);
        was = now;
    }
    assert!(gaits.contains(&Gait::Drag) && !gaits.contains(&Gait::Walk));
    assert!(told < 12, "{told}");
}

#[test]
fn the_first_morning_hour_gets_a_stretch() {
    let mut brain = fresh();
    let morning = Senses { hour: 7, ..day() };
    brain.tick(FRAME, &morning);
    assert!(acting(&brain, Act::Yawn));
    let mut order = Vec::new();
    watch(&mut brain, 6.0, &morning, |brain| {
        if order.last() != Some(&brain.act) {
            order.push(brain.act);
        }
    });
    assert_eq!(
        order[..3],
        [Some(Act::Yawn), Some(Act::Stretch), Some(Act::Greet)]
    );
    for _ in 0..ticks(120.0, SLOW) {
        brain.tick(SLOW, &morning);
        assert!(!acting(&brain, Act::Greet), "only once a morning");
    }
    stand_at(&mut brain, 400.0);
    brain.tick(
        FRAME,
        &Senses {
            hour: 7,
            day: 16,
            ..day()
        },
    );
    assert!(acting(&brain, Act::Yawn), "and again the next day");
}

/// Move the mouse along a path, one point a tick.
fn sweep(brain: &mut Brain, path: impl Iterator<Item = (f32, f32)>, mut see: impl FnMut(&Brain)) {
    for (x, y) in path {
        brain.tick(FRAME, &mouse_at(x, y));
        see(brain);
    }
}

#[test]
fn a_mouse_rushing_at_him_makes_him_duck_or_run() {
    let mut reactions = HashSet::new();
    for seed in 0..30 {
        let mut brain = make_brain(seed);
        stand_at(&mut brain, 400.0);
        let (centre_x, centre_y) = brain.centre();
        // From the far left straight at him, 50 pixels a tick.
        let path = (0..8).map(|step| (centre_x - 500.0 + 50.0 * step as f32, centre_y));
        let mut bang = false;
        sweep(&mut brain, path, |brain| {
            bang |= brain.view().bubble == Bubble::Bang
        });
        assert!(bang, "seed {seed}");
        if acting(&brain, Act::Duck) {
            assert_eq!(brain.view().pose, Pose::Duck);
            reactions.insert("duck");
        } else {
            assert!(brain.state == State::Walk && brain.gait == Gait::Run && brain.facing == 1);
            reactions.insert("run");
        }
    }
    assert_eq!(reactions.len(), 2);

    // A mouse passing by fast, or coming slowly, does not scare him.
    let mut brain = fresh();
    let (centre_x, centre_y) = brain.centre();
    let past = (0..8).map(|step| (centre_x - 200.0, centre_y - 400.0 + 50.0 * step as f32));
    sweep(&mut brain, past, |brain| {
        assert!(!acting(brain, Act::Duck) && brain.state == State::Idle)
    });
    let slow = (0..60).map(|step| (centre_x - 400.0 + 5.0 * step as f32, centre_y - 150.0));
    sweep(&mut brain, slow, |brain| assert!(!acting(brain, Act::Duck)));
}

#[test]
fn a_mouse_held_still_above_him_makes_him_jump_for_it() {
    let mut brain = fresh();
    let above = mouse_at(brain.x + brain.width / 2.0, brain.y - 90.0);
    run_with(&mut brain, 1.0, &above);
    assert_eq!(brain.state, State::Idle);
    assert_eq!(brain.view().pose, Pose::LookUp);
    assert!(run_until(&mut brain, 1.0, &above, |brain| acting(
        brain,
        Act::Crouch
    )));
    let mut highest = brain.y;
    let mut reached = false;
    let floor = brain.floor_y();
    watch(&mut brain, 1.0, &above, |brain| {
        highest = highest.min(brain.y);
        reached |= brain.state == State::Fall && brain.view().pose == Pose::Reach;
    });
    assert!(reached);
    assert!(
        highest < floor - 80.0 && highest > floor - 150.0,
        "{}",
        floor - highest
    );

    // Too high to reach: a few tries, then he gives up with a "?".
    let mut brain = fresh();
    let high = mouse_at(brain.x + brain.width / 2.0, brain.y - 250.0);
    let mut jumps = 0;
    let mut was = false;
    let mut asked = false;
    for _ in 0..ticks(40.0, FRAME) {
        stand_still_if_wandering(&mut brain);
        brain.tick(FRAME, &high);
        let now = brain.state == State::Fall;
        jumps += usize::from(now && !was);
        was = now;
        asked |= brain.view().bubble == Bubble::Ask;
        assert!(brain.y > brain.floor_y() - 2.2 * brain.height - 1.0);
    }
    assert!(asked && (3..=5).contains(&jumps), "{jumps}");
}

/// Keep him where he is when he would start walking off (for tests about
/// one spot).
fn stand_still_if_wandering(brain: &mut Brain) {
    if brain.state == State::Idle && brain.state_left < 0.1 {
        brain.state_left = 5.0;
    }
}

#[test]
fn a_mouse_circling_him_makes_him_dizzy() {
    let mut brain = fresh();
    let (centre_x, centre_y) = brain.centre();
    let mut dizzy_after = None;
    // One turn a second at 150 pixels from him.
    for step in 0..ticks(6.0, FRAME) {
        let angle = step as f32 * FRAME * 2.0 * std::f32::consts::PI;
        stand_still_if_wandering(&mut brain);
        brain.tick(
            FRAME,
            &mouse_at(
                centre_x + 150.0 * angle.cos(),
                centre_y + 150.0 * angle.sin(),
            ),
        );
        if acting(&brain, Act::Dizzy) {
            dizzy_after = Some(step as f32 * FRAME);
            break;
        }
    }
    let after = dizzy_after.expect("he gets dizzy");
    assert!((1.5..4.0).contains(&after), "{after}");

    // Waving the mouse back and forth beside him is not circling.
    let mut brain = fresh();
    for step in 0..ticks(10.0, FRAME) {
        let swing = (step as f32 * FRAME * 6.0).sin();
        stand_still_if_wandering(&mut brain);
        brain.tick(FRAME, &mouse_at(centre_x + 200.0, centre_y + 100.0 * swing));
        assert!(!acting(&brain, Act::Dizzy));
    }
}

#[test]
fn he_walks_beside_a_mouse_strolling_along_the_bottom() {
    let mut brain = fresh();
    let level = BOUNDS.floor - 20.0;
    let mut followed = 0.0;
    let mut x = 300.0;
    // The mouse strolls right at 90 pixels a second, past him and on.
    for _ in 0..ticks(5.0, FRAME) {
        x += 90.0 * FRAME;
        stand_still_if_wandering(&mut brain);
        brain.tick(FRAME, &mouse_at(x, level));
        if brain.state == State::Walk && brain.gait == Gait::Follow {
            followed += FRAME;
            assert!(matches!(
                brain.view().pose,
                Pose::WalkA | Pose::WalkB | Pose::Stand
            ));
        }
    }
    assert!(followed > 2.5, "{followed}");
    assert!(
        (brain.x + brain.width / 2.0 - x).abs() < 80.0,
        "he keeps up"
    );
    assert!(brain.x > 500.0);
    // The mouse stops: so does he.
    run_with(&mut brain, 2.0, &mouse_at(x, level));
    assert!(brain.gait != Gait::Follow || brain.state != State::Walk);

    // A mouse strolling high above the floor is not followed.
    let mut brain = fresh();
    let mut x = 300.0;
    for _ in 0..ticks(5.0, FRAME) {
        x += 90.0 * FRAME;
        stand_still_if_wandering(&mut brain);
        brain.tick(FRAME, &mouse_at(x, 200.0));
        assert!(brain.gait != Gait::Follow);
    }
}

#[test]
fn following_uses_screen_cursor_speed_at_every_pet_scale() {
    for (scale, speed) in [(3.0, 75.0), (6.0, 99.0), (12.0, 99.0)] {
        let mut brain = Brain::new(BOUNDS, scale, 1);
        stand_at(&mut brain, 100.0);
        brain.state = State::Walk;
        brain.gait = Gait::Follow;
        brain.state_left = 10.0;
        brain.cursor_vx = 90.0;
        brain.cursor = Some((brain.centre().0 + brain.width, BOUNDS.floor - 10.0));
        brain.walk(0.1);
        let expected = 100.0 + speed * 0.1;
        assert!(
            (brain.x - expected).abs() < 0.01,
            "scale {scale}: {}",
            brain.x
        );
    }
}

#[test]
fn new_year_brings_fireworks_and_cheering() {
    let mut brain = fresh();
    let mut senses = Senses {
        month: 12,
        day: 31,
        hour: 23,
        minute: 58,
        ..day()
    };
    let mut cheered = false;
    let mut stages = HashSet::new();
    let mut heights = HashSet::new();
    watch(&mut brain, 40.0, &senses, |brain| {
        cheered |= acting(brain, Act::Fireworks) && brain.view().pose == Pose::Cheer;
        for prop in brain
            .props()
            .iter()
            .filter(|prop| prop.kind == PropKind::Firework)
        {
            stages.insert(prop.frame % sprites::FIREWORK_STAGES);
            heights.insert(prop.y as i32 / 50);
        }
        assert_inside(brain);
    });
    assert!(cheered);
    assert_eq!(stages.len(), sprites::FIREWORK_STAGES as usize);
    assert!(heights.len() > 3, "rockets climb");

    senses = Senses {
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        ..day()
    };
    brain.tick(FRAME, &senses);
    assert_eq!(brain.view().bubble, Bubble::Yay);

    // Any other night is quiet.
    let mut brain = fresh();
    run_with(
        &mut brain,
        60.0,
        &Senses {
            month: 12,
            day: 30,
            hour: 23,
            minute: 58,
            ..day()
        },
    );
    assert!(!has_prop(&brain, PropKind::Firework));
}

// ---- mood ----

#[test]
fn being_ignored_for_long_makes_him_sulk_until_petted() {
    let mut brain = make_brain(2);
    let before = brain.mood;
    let mut lowest = before;
    for _ in 0..ticks(3600.0, SLOW) {
        brain.tick(SLOW, &day());
        lowest = lowest.min(brain.mood);
    }
    assert!(lowest < LOW_MOOD, "an hour alone: {lowest}");
    assert!(before > 0.5);
    brain.mood = 0.1;

    let mut sulked = false;
    let mut cloud = false;
    let mut dots = false;
    let mut sad_face = false;
    for _ in 0..ticks(120.0, FRAME) {
        brain.tick(FRAME, &day());
        if acting(&brain, Act::Sulk) {
            sulked = true;
            assert_eq!(brain.view().pose, Pose::SitBack);
            cloud |= brain.view().item == Item::Cloud;
            dots |= brain.view().bubble == Bubble::Dots;
        }
        sad_face |= matches!(brain.view().pose, Pose::Sad | Pose::DragA | Pose::DragB);
    }
    assert!(sulked && cloud && dots && sad_face);

    assert!(brain.do_action("sulk"));
    let low = brain.mood;
    for _ in 0..30 {
        brain.stroke(12.0);
    }
    assert!(acting(&brain, Act::Love));
    assert!(brain.mood > low + 0.1);
    // A click cheers him up too, every time.
    for seed in 0..10 {
        let mut brain = make_brain(seed);
        brain.mood = 0.1;
        brain.grab();
        brain.poke();
        assert!(acting(&brain, Act::Love));
    }

    // While the user is away he sleeps and does not mind.
    let mut brain = make_brain(2);
    let away = Senses {
        idle_seconds: 4000.0,
        ..day()
    };
    for _ in 0..ticks(3600.0, SLOW) {
        brain.tick(SLOW, &away);
    }
    assert!(brain.mood > 0.5);
}

#[test]
fn care_food_play_and_music_lift_his_mood_and_joy_shows() {
    let mut brain = fresh();
    brain.mood = 0.3;
    assert!(brain.do_action("cookie"));
    run(&mut brain, 12.0);
    let after_food = brain.mood;
    assert!(after_food > 0.45);
    assert!(brain.do_action("gift"));
    run(&mut brain, 12.0);
    let after_gift = brain.mood;
    assert!(after_gift > after_food + 0.1);
    assert!(brain.do_action("ball"));
    assert!(brain.mood > after_gift);

    let mut brain = fresh();
    brain.mood = 0.3;
    brain.set_music(true);
    run(&mut brain, 120.0);
    assert!(brain.mood > 0.5);

    // In high spirits he hops about with hearts, which he never does otherwise.
    let mut skips = [0, 0];
    let mut jumps = [0, 0];
    for (index, mood) in [0.5, 0.95].into_iter().enumerate() {
        for seed in 0..6 {
            let mut brain = make_brain(seed);
            let mut before = doing(&brain);
            for _ in 0..ticks(300.0, SLOW) {
                brain.mood = mood;
                brain.tick(SLOW, &day());
                let now = doing(&brain);
                if now != before {
                    skips[index] += usize::from(now == (State::Act, Some(Act::Skip)));
                    jumps[index] += usize::from(brain.state == State::Fall);
                }
                before = now;
            }
        }
    }
    assert!(skips[0] == 0 && skips[1] > 3, "{skips:?}");
    assert!(jumps[1] > jumps[0], "{jumps:?}");
    const { assert!(HIGH_MOOD < 0.95) };
}

// ---- toys and food ----

#[test]
fn the_ball_bounces_and_he_plays_with_it_until_he_tires_of_it() {
    let mut brain = fresh();
    brain.tick(FRAME, &mouse_at(200.0, 200.0));
    assert!(brain.do_action("ball"));
    let ball = brain.props()[0];
    assert_eq!(ball.kind, PropKind::Ball);
    assert!(
        (ball.x - 200.0).abs() < 30.0 && (ball.y - 200.0).abs() < 30.0,
        "thrown from the mouse"
    );

    let size = PROP_SIZE as f32 * brain.unit;
    let floor = BOUNDS.floor - size;
    let (mut kicks, mut headers, mut bounces, mut chased) = (0, 0, 0, 0.0);
    let mut frames = HashSet::new();
    let mut was_kicking = false;
    let mut last_vy = 0.0;
    let mut lasted = 0.0;
    while has_prop(&brain, PropKind::Ball) {
        brain.tick(FRAME, &day());
        lasted += FRAME;
        assert!(lasted < 60.0);
        assert_inside(&brain);
        let Some(index) = brain.find(PropKind::Ball) else {
            break;
        };
        let (ball, sim) = (brain.props[index], brain.sims[index]);
        frames.insert(ball.frame);
        let kicking = acting(&brain, Act::Kick);
        kicks += usize::from(kicking && !was_kicking);
        was_kicking = kicking;
        if last_vy > 0.0 && sim.vy < 0.0 {
            if ball.y > floor - 2.0 * brain.unit {
                bounces += 1;
            } else if !kicking {
                headers += 1;
            }
        }
        last_vy = sim.vy;
        if brain.state == State::Walk && brain.goal == Goal::Ball {
            chased += FRAME;
            assert_eq!(brain.gait, Gait::Run);
        }
    }
    assert!(bounces >= 3, "{bounces} bounces");
    assert!(kicks >= 3, "{kicks} kicks");
    assert!(chased > 3.0);
    assert!(frames.len() == 4, "it rolls");
    assert!((20.0..45.0).contains(&lasted), "{lasted}");
    assert!(brain.ball_interest <= 0.0);

    // Over a few games he heads it too.
    for seed in 0..8 {
        let mut brain = make_brain(seed);
        assert!(brain.do_action("ball"));
        let mut last_vy = 0.0;
        while let Some(index) = brain.find(PropKind::Ball) {
            brain.tick(FRAME, &day());
            let (ball, sim) = (brain.props[index], brain.sims[index]);
            let near_head = (ball.y + size - brain.y).abs() < 2.0 * brain.unit;
            headers += usize::from(last_vy > 0.0 && sim.vy < 0.0 && near_head);
            last_vy = sim.vy;
        }
    }
    assert!(headers >= 2, "{headers} headers");
}

#[test]
fn he_runs_to_a_cookie_and_eats_it() {
    let mut brain = fresh();
    brain.tick(FRAME, &mouse_at(650.0, 300.0));
    let mood = brain.mood;
    assert!(brain.do_action("cookie"));
    assert!(brain.state == State::Walk && brain.gait == Gait::Run && brain.facing == 1);
    let cookie_x = brain.props()[0].x;
    assert!(run_until(&mut brain, 6.0, &day(), |brain| acting(
        brain,
        Act::Eat
    )));
    let size = PROP_SIZE as f32 * brain.unit;
    assert_eq!(
        brain.props()[0].y,
        BOUNDS.floor - size,
        "it lies on the floor"
    );
    assert!(
        (brain.x + brain.width - cookie_x).abs() < 3.0 * brain.unit,
        "he stands beside it"
    );

    let mut frames = Vec::new();
    let mut crumbs = false;
    let mut chewing = HashSet::new();
    let mut yum = false;
    while acting(&brain, Act::Eat) {
        brain.tick(FRAME, &day());
        if let Some(cookie) = brain.props().first() {
            if frames.last() != Some(&cookie.frame) {
                frames.push(cookie.frame);
            }
        }
        crumbs |= count(&brain, Glyph::Bit(sprites::TAN)) > 0;
        chewing.insert(brain.view().mouth);
        yum |= brain.view().bubble == Bubble::Yum;
        draw(&brain);
    }
    assert_eq!(frames, [0, 1, 2, 3]);
    assert!(crumbs && yum && chewing.len() >= 2);
    assert!(brain.props().is_empty());
    assert!(brain.mood > mood + 0.15);

    // From up on a ledge he hops down for it.
    let mut brain = fresh();
    let ledge = Ledge {
        left: 100.0,
        right: 700.0,
        y: 420.0,
    };
    brain.set_ledges(&[ledge]);
    brain.support = Some(ledge);
    brain.y = ledge.y - brain.height;
    assert!(brain.do_action("cookie"));
    assert!(run_until(&mut brain, 10.0, &day(), |brain| acting(
        brain,
        Act::Eat
    )));
    assert_eq!(brain.y, brain.floor_y());

    // A cookie nobody eats goes away in the end.
    let mut brain = fresh();
    assert!(brain.do_action("cookie"));
    brain.grab();
    for _ in 0..ticks(70.0, SLOW) {
        brain.tick(SLOW, &day());
    }
    assert!(brain.props().is_empty());
}

#[test]
fn he_opens_a_gift_with_confetti_and_a_happy_dance() {
    let mut reactions = HashSet::new();
    for seed in 0..24 {
        let mut brain = make_brain(seed);
        stand_at(&mut brain, 400.0);
        let mood = brain.mood;
        assert!(brain.do_action("gift"));
        assert!(has_prop(&brain, PropKind::Gift));
        let mut waited = false;
        let opening = (0..ticks(10.0, FRAME)).any(|_| {
            brain.tick(FRAME, &day());
            waited |= acting(&brain, Act::Await);
            acting(&brain, Act::Open)
        });
        assert!(opening);
        let mut frames = HashSet::new();
        let mut confetti = 0;
        while acting(&brain, Act::Open) {
            brain.tick(FRAME, &day());
            frames.extend(brain.props().iter().map(|prop| prop.frame));
            let specks = brain.view().particles.iter();
            confetti = confetti.max(specks.filter(|s| matches!(s.glyph, Glyph::Bit(_))).count());
            draw(&brain);
        }
        assert_eq!(frames.len(), 3);
        assert!(confetti >= 5, "{confetti}");
        assert!(!has_prop(&brain, PropKind::Gift));
        assert!(brain.mood > mood + 0.15);
        assert_eq!(brain.view().bubble, Bubble::Heart);
        reactions.insert(doing(&brain));
        if seed == 0 {
            assert!(waited || brain.clock > 1.0);
        }
    }
    assert!(reactions.len() >= 5, "{reactions:?}");
    assert!(!reactions.contains(&(State::Idle, None)));
}

#[test]
fn gifts_turn_up_by_themselves_only_under_the_hat() {
    let mut found = [false, false];
    for (index, hat) in [false, true].into_iter().enumerate() {
        for seed in 0..4 {
            let mut brain = make_brain(seed);
            brain.set_hat(hat);
            for _ in 0..ticks(1800.0, SLOW) {
                brain.tick(SLOW, &day());
                found[index] |= has_prop(&brain, PropKind::Gift);
            }
        }
    }
    assert_eq!(found, [false, true]);
}

#[test]
fn there_is_always_room_for_a_toy() {
    let mut brain = fresh();
    let party = Senses {
        month: 1,
        day: 1,
        hour: 0,
        minute: 5,
        ..day()
    };
    assert!(brain.do_action("butterfly"));
    assert!(brain.do_action("plant"));
    run_with(&mut brain, 20.0, &party);
    for name in ["ball", "cookie", "gift", "ball", "cookie", "gift"] {
        assert!(brain.do_action(name), "{name}");
        assert!(brain.props().len() <= MAX_PROPS);
        run_with(&mut brain, 0.5, &party);
    }
    for kind in [PropKind::Ball, PropKind::Cookie, PropKind::Gift] {
        assert_eq!(
            brain
                .props()
                .iter()
                .filter(|prop| prop.kind == kind)
                .count(),
            1,
            "{kind:?}"
        );
    }
    let mut canvas = PropCanvas::new();
    for prop in brain.props() {
        compose_prop(prop, &mut canvas);
        assert!(canvas.cells.iter().flatten().any(|&cell| cell != 0));
    }
}

#[test]
fn christmas_hat_is_overlayed_without_changing_saved_hat() {
    let mut brain = make_brain(11);
    brain.set_hat(false);
    brain.set_christmas(true);
    assert!(brain.view().hat);
    assert!(!brain.hat());
    brain.set_christmas(false);
    assert!(!brain.view().hat);
    brain.set_hat(true);
    brain.set_christmas(true);
    brain.set_christmas(false);
    assert!(brain.hat());
    assert!(brain.view().hat);
}

#[test]
fn christmas_targets_are_external_and_empty_scene_stays_empty() {
    let mut brain = make_brain(12);
    brain.set_christmas(true);
    brain.christmas_wait = 0.0;
    brain.set_christmas_targets(&[]);
    assert!(brain.props().iter().all(|prop| !prop.kind.is_christmas()));
    assert!(!brain.seek_christmas());
}

fn christmas_target(
    id: crate::christmas::DecorationId,
    kind: PropKind,
    x: f32,
    y: f32,
) -> crate::christmas::ChristmasTarget {
    let (width, height) = crate::sprites::christmas_prop_size(kind).unwrap();
    crate::christmas::ChristmasTarget {
        id,
        kind,
        x,
        y,
        width: width as f32 * 6.0,
        height: height as f32 * 6.0,
        tree: crate::sprites::TreeDecor::default(),
        present_open: false,
        santa_gift: false,
    }
}

#[test]
fn christmas_visits_use_stable_ids_for_duplicate_present_targets() {
    let mut brain = make_brain(14);
    brain.set_christmas(true);
    let gift = christmas_target(9, PropKind::ChristmasPresents, 260.0, 480.0);
    brain.set_christmas_targets(&[
        christmas_target(3, PropKind::ChristmasPresents, 80.0, 480.0),
        gift,
    ]);
    let target_x = gift.x - brain.width + 2.0 * brain.unit;
    stand_at(&mut brain, target_x);
    brain.christmas_wait = 0.0;
    brain.christmas_next = 9;
    assert!(brain.seek_christmas());
    assert_eq!(brain.act, Some(Act::Christmas(9)));
    run_with(&mut brain, 3.0, &day());
    let event = brain
        .take_christmas_event()
        .expect("gift interaction event");
    assert_eq!(event.id, 9);
    assert_eq!(event.action, crate::christmas::ChristmasAction::OpenPresent);
}

#[test]
fn christmas_tree_has_short_start_and_repeat_pauses() {
    let mut brain = make_brain(151);
    brain.set_christmas(true);
    assert_eq!(brain.christmas_wait, 0.8);
    let tree = christmas_target(4, PropKind::ChristmasTree, 250.0, 408.0);
    brain.set_christmas_targets(&[tree]);
    let stand_x = tree.x - brain.width + 2.0 * brain.unit;
    stand_at(&mut brain, stand_x);
    brain.christmas_wait = 0.0;

    assert!(brain.seek_christmas());
    assert!((0.8..1.5).contains(&brain.christmas_wait));
    brain.finish_christmas(tree.id);
    assert!((0.5..1.2).contains(&brain.christmas_wait));
}

#[test]
fn opening_a_present_keeps_it_in_place_until_a_later_visit() {
    use crate::christmas::ChristmasAction;

    let mut brain = make_brain(152);
    brain.set_christmas(true);
    let mut gift = christmas_target(9, PropKind::ChristmasPresents, 260.0, 540.0);
    brain.set_christmas_targets(&[gift]);
    let stand_x = gift.x - brain.width + 2.0 * brain.unit;
    stand_at(&mut brain, stand_x);
    brain.christmas_wait = 0.0;
    assert!(brain.seek_christmas());

    run_with(&mut brain, 3.0, &day());
    let opened = brain.take_christmas_event().expect("present opened");
    assert_eq!(opened.id, gift.id);
    assert_eq!(opened.action, ChristmasAction::OpenPresent);
    gift.present_open = true;
    brain.set_christmas_targets(&[gift]);
    assert_eq!(brain.act, Some(Act::Christmas(gift.id)));
    run_with(&mut brain, 2.0, &day());
    assert!(brain.take_christmas_event().is_none(), "no immediate move");
    assert!((4.0..10.0).contains(&brain.christmas_wait));

    stand_at(&mut brain, stand_x);
    brain.christmas_wait = 0.0;
    assert!(brain.seek_christmas());
    assert_eq!(brain.christmas_action, Some(ChristmasAction::Move));
    run_with(&mut brain, 2.0, &day());
    let moved = brain
        .take_christmas_event()
        .expect("open present moved later");
    assert_eq!(moved.id, gift.id);
    assert_eq!(moved.action, ChristmasAction::Move);
    assert!(brain.take_christmas_event().is_none());
}

#[test]
fn present_state_is_checked_again_after_walking_over() {
    use crate::christmas::ChristmasAction;

    let mut brain = make_brain(156);
    brain.set_christmas(true);
    let mut gift = christmas_target(9, PropKind::ChristmasPresents, 500.0, 540.0);
    brain.set_christmas_targets(&[gift]);
    stand_at(&mut brain, 40.0);
    brain.christmas_wait = 0.0;
    assert!(brain.seek_christmas());
    assert_eq!(brain.goal, Goal::Christmas(gift.id));
    assert_eq!(brain.christmas_action, Some(ChristmasAction::OpenPresent));

    gift.present_open = true;
    brain.set_christmas_targets(&[gift]);
    assert!(run_until(&mut brain, 10.0, &day(), |brain| {
        acting(brain, Act::Christmas(gift.id))
    }));
    assert_eq!(brain.christmas_action, Some(ChristmasAction::Move));
    run_with(&mut brain, 2.0, &day());
    assert_eq!(
        brain.take_christmas_event().unwrap().action,
        ChristmasAction::Move
    );
    assert!(brain.take_christmas_event().is_none());
}

#[test]
fn finished_tree_does_not_need_a_palette_change_before_other_visits() {
    use crate::christmas::ChristmasAction;

    let mut brain = make_brain(153);
    brain.set_christmas(true);
    let mut tree = christmas_target(4, PropKind::ChristmasTree, 250.0, 408.0);
    tree.tree = crate::sprites::TreeDecor {
        ornaments: 6,
        garland: true,
        topper: true,
        lights: 3,
        palette: 0,
    };
    let gift = christmas_target(9, PropKind::ChristmasPresents, 500.0, 540.0);
    brain.set_christmas_targets(&[tree, gift]);
    assert!(!brain.has_incomplete_tree_target());
    assert_eq!(
        brain.christmas_target_action(tree.id),
        Some(ChristmasAction::Move)
    );
    stand_at(&mut brain, 300.0);
    brain.christmas_next = gift.id;
    brain.christmas_wait = 0.0;
    assert!(brain.seek_christmas());
    assert_eq!(brain.christmas_action, Some(ChristmasAction::OpenPresent));
}

#[test]
fn newly_delivered_santa_gift_preempts_other_idle_christmas_targets() {
    let mut brain = make_brain(159);
    brain.set_christmas(true);
    let tree = christmas_target(4, PropKind::ChristmasTree, 250.0, 408.0);
    let mut gift = christmas_target(9, PropKind::ChristmasPresents, 500.0, 540.0);
    gift.santa_gift = true;
    brain.set_christmas_targets(&[tree, gift]);
    stand_at(&mut brain, 100.0);
    brain.christmas_wait = 0.0;

    assert!(brain.seek_christmas_priority());
    assert_eq!(brain.goal, Goal::Christmas(gift.id));
    assert_eq!(
        brain.christmas_action,
        Some(crate::christmas::ChristmasAction::OpenPresent)
    );
}

#[test]
fn christmas_visits_require_the_targets_actual_vertical_level() {
    let mut brain = make_brain(154);
    brain.set_christmas(true);
    stand_at(&mut brain, 200.0);
    let overhead_tree = christmas_target(0, PropKind::ChristmasTree, 250.0, 40.0);
    let overhead_gift = christmas_target(1, PropKind::ChristmasPresents, 250.0, 100.0);
    brain.set_christmas_targets(&[overhead_tree, overhead_gift]);
    brain.christmas_wait = 0.0;
    assert!(!brain.has_incomplete_tree_target());
    assert!(!brain.seek_christmas());

    // A low window's top is in reach from the desktop floor.
    let mut low_gift = overhead_gift;
    low_gift.y = brain.floor_y() - low_gift.height + brain.unit;
    brain.set_christmas_targets(&[overhead_tree, low_gift]);
    assert!(brain.seek_christmas());
    assert!(
        matches!(brain.goal, Goal::Christmas(1)) || matches!(brain.act, Some(Act::Christmas(1)))
    );

    // Raising a host beyond reach cancels an in-progress visit and its events.
    brain.set_christmas_targets(&[overhead_tree, overhead_gift]);
    assert!(!matches!(brain.goal, Goal::Christmas(_)));
    assert!(!matches!(brain.act, Some(Act::Christmas(_))));
    assert!(brain.take_christmas_event().is_none());

    // Once on a window ledge, the pet can reach its decorations, but cannot
    // interact with an item below its feet on the desktop floor.
    put_on_shelf(&mut brain);
    let ledge_gift = christmas_target(2, PropKind::ChristmasPresents, 520.0, 420.0);
    let floor_gift = christmas_target(3, PropKind::ChristmasPresents, 520.0, 540.0);
    brain.set_christmas_targets(&[floor_gift]);
    brain.christmas_wait = 0.0;
    assert!(!brain.seek_christmas());
    brain.set_christmas_targets(&[ledge_gift]);
    assert!(brain.seek_christmas());
    assert!(
        matches!(brain.goal, Goal::Christmas(2)) || matches!(brain.act, Some(Act::Christmas(2)))
    );
}

#[test]
fn incomplete_tree_priority_respects_busy_and_user_controlled_states() {
    let mut brain = make_brain(155);
    brain.set_christmas(true);
    let tree = christmas_target(4, PropKind::ChristmasTree, 250.0, 408.0);
    brain.set_christmas_targets(&[tree]);
    stand_at(&mut brain, 100.0);
    brain.christmas_wait = 0.0;
    for blocked in [
        Senses {
            typing: true,
            ..day()
        },
        Senses {
            dsh_working: true,
            ..day()
        },
        Senses {
            battery_low: true,
            ..day()
        },
        Senses {
            idle_seconds: AWAY_AFTER + 1.0,
            ..day()
        },
    ] {
        brain.senses = blocked;
        assert!(!brain.seek_christmas_priority());
    }
    brain.senses = day();
    brain.set_music(true);
    assert!(!brain.seek_christmas_priority());
    brain.set_music(false);
    stand_at(&mut brain, 100.0);
    brain.start_pat();
    assert!(!brain.seek_christmas_priority());
    brain.cancel_pat();
    brain.grab();
    assert!(!brain.seek_christmas_priority());
    brain.release();
    stand_at(&mut brain, 100.0);
    assert!(brain.seek_christmas_priority());
}

#[test]
fn pet_emits_three_ordered_ornament_events_without_aborting_on_tree_updates() {
    let mut brain = make_brain(15);
    brain.set_christmas(true);
    let tree = christmas_target(4, PropKind::ChristmasTree, 250.0, 408.0);
    brain.set_christmas_targets(&[tree]);
    let target_x = tree.x - brain.width + 2.0 * brain.unit;
    stand_at(&mut brain, target_x);
    brain.christmas_wait = 0.0;
    assert!(brain.seek_christmas());
    assert_eq!(
        brain.christmas_action,
        Some(crate::christmas::ChristmasAction::Decorate(
            crate::christmas::TreeTask::Ornaments
        ))
    );
    run_with(&mut brain, 4.0, &day());
    for expected in 1..=3 {
        let event = brain.take_christmas_event().expect("ornament event");
        assert_eq!(event.id, 4);
        assert_eq!(
            event.action,
            crate::christmas::ChristmasAction::Decorate(crate::christmas::TreeTask::Ornaments)
        );
        let mut decorated = tree;
        decorated.tree.ornaments = expected;
        brain.set_christmas_targets(&[decorated]);
        assert!(matches!(brain.act, Some(Act::Christmas(4))));
    }
    assert!(brain.take_christmas_event().is_none());
}

#[test]
fn moving_or_removing_a_christmas_target_cancels_its_visit_and_queue() {
    let mut brain = make_brain(16);
    brain.set_christmas(true);
    let gift = christmas_target(2, PropKind::ChristmasPresents, 240.0, 480.0);
    brain.set_christmas_targets(&[gift]);
    let stand_x = gift.x - brain.width + 2.0 * brain.unit;
    stand_at(&mut brain, stand_x);
    brain.christmas_wait = 0.0;
    assert!(brain.seek_christmas());
    let mut moved = gift;
    moved.x += 100.0;
    brain.set_christmas_targets(&[moved]);
    assert!(!matches!(brain.goal, Goal::Christmas(_)));
    assert!(!matches!(brain.act, Some(Act::Christmas(_))));
    assert!(brain.take_christmas_event().is_none());
    brain.set_christmas_targets(&[]);
    assert!(!brain.seek_christmas());
}

#[test]
fn christmas_off_removes_only_its_own_props() {
    let mut brain = make_brain(13);
    assert!(brain.do_action("ball"));
    assert!(has_prop(&brain, PropKind::Ball));
    brain.set_christmas(true);
    brain.set_christmas(false);
    assert!(has_prop(&brain, PropKind::Ball));
    assert!(brain.props().iter().all(|prop| !prop.kind.is_christmas()));
}

#[test]
fn calm_christmas_scene_does_not_force_fast_ticks_or_create_brain_props() {
    let mut brain = make_brain(15);
    brain.set_christmas(true);
    brain.christmas_wait = 100.0;
    stand_at(&mut brain, 400.0);
    assert!(!brain.lively());
    brain.tick(0.09, &day());
    assert!(!brain.props().iter().any(|prop| prop.kind.is_christmas()));
}

const SHELF: Ledge = Ledge {
    left: 300.0,
    right: 620.0,
    y: 480.0,
};

fn on_shelf(brain: &Brain) -> bool {
    brain.support == Some(SHELF) && brain.y == SHELF.y - brain.height
}

#[test]
fn he_jumps_up_onto_a_ledge_he_can_reach() {
    let mut brain = fresh();
    stand_at(&mut brain, 100.0);
    brain.set_ledges(&[SHELF]);
    assert!(brain.do_action("ledge"));
    assert!(brain.state == State::Walk && brain.facing == 1);
    assert!(
        run_until(&mut brain, 8.0, &day(), on_shelf),
        "walks under it and jumps up"
    );
    assert!(brain.state != State::Fall);
    let (low, high) = brain.lane_of(&SHELF);
    assert!(brain.x >= low && brain.x <= high);

    // He walks along it and turns at its ends.
    let mut turned = HashSet::new();
    for _ in 0..40 {
        assert!(brain.do_action("walk"));
        while brain.state == State::Walk {
            brain.tick(FRAME, &day());
            assert!(on_shelf(&brain));
            assert!(brain.x >= low && brain.x <= high);
            if brain.x == low || brain.x == high {
                turned.insert(brain.facing);
            }
        }
        stand_at_here(&mut brain);
    }
    assert_eq!(turned, HashSet::from([-1, 1]));

    // A ledge too high for a jump is left alone, and so is none at all.
    let mut brain = fresh();
    brain.set_ledges(&[Ledge {
        left: 0.0,
        right: 800.0,
        y: 200.0,
    }]);
    assert!(!brain.do_action("ledge"));
    brain.set_ledges(&[]);
    assert!(!brain.do_action("ledge"));

    // He finds his way up by himself too.
    let mut up = false;
    for seed in 0..6 {
        let mut brain = make_brain(seed);
        brain.set_ledges(&[SHELF]);
        for _ in 0..ticks(240.0, FRAME) {
            brain.tick(FRAME, &day());
            up |= on_shelf(&brain);
            assert_inside(&brain);
        }
    }
    assert!(up);
}

/// Stand idle where he is now.
fn stand_at_here(brain: &mut Brain) {
    brain.state = State::Idle;
    brain.act = None;
    brain.state_left = 1000.0;
}

fn put_on_shelf(brain: &mut Brain) {
    brain.set_ledges(&[SHELF]);
    brain.x = 400.0;
    brain.y = SHELF.y - brain.height;
    brain.support = Some(SHELF);
    stand_at_here(brain);
    brain.refresh();
}

#[test]
fn on_a_ledge_he_sits_with_his_legs_dangling_and_hops_down() {
    let mut brain = fresh();
    assert!(!brain.do_action("dangle"), "only on a ledge");
    put_on_shelf(&mut brain);
    let standing = brain.position();
    assert!(brain.do_action("dangle"));
    assert_eq!(
        brain.position(),
        (standing.0, standing.1 + 2.0 * brain.unit)
    );
    let mut poses = HashSet::new();
    while acting(&brain, Act::Dangle) {
        brain.tick(SLOW, &day());
        poses.insert(brain.view().pose);
        assert!(!brain.lively() || !acting(&brain, Act::Dangle));
    }
    assert!(poses.contains(&Pose::DangleA) && poses.contains(&Pose::DangleB));
    assert_eq!(brain.position().1, standing.1);

    put_on_shelf(&mut brain);
    assert!(brain.do_action("hopdown"));
    assert!(run_until(&mut brain, 3.0, &day(), |brain| brain.state == State::Fall));
    assert!(run_until(&mut brain, 3.0, &day(), |brain| brain.state != State::Fall));
    assert!(brain.support.is_none() && brain.y == brain.floor_y());

    // Left up there he comes down by himself sooner or later.
    let mut brain = make_brain(7);
    put_on_shelf(&mut brain);
    brain.state_left = 0.5;
    let mut dangled = false;
    let down = (0..ticks(300.0, FRAME)).any(|_| {
        brain.tick(FRAME, &day());
        dangled |= acting(&brain, Act::Dangle);
        brain.state != State::Fall && brain.support.is_none()
    });
    assert!(down);
    let _ = dangled;
}

#[test]
fn a_ledge_that_moves_away_drops_him_with_a_surprised_face() {
    for moved in [
        vec![],
        vec![Ledge {
            y: SHELF.y + 40.0,
            ..SHELF
        }],
        vec![Ledge {
            left: 500.0,
            ..SHELF
        }],
    ] {
        let mut brain = fresh();
        put_on_shelf(&mut brain);
        assert!(brain.do_action("sit"));
        brain.set_ledges(&moved);
        assert_eq!(brain.state, State::Fall);
        assert_eq!(brain.view().pose, Pose::Surprised);
        assert_eq!(brain.view().bubble, Bubble::Bang);
        assert!(run_until(&mut brain, 3.0, &day(), |brain| brain.state != State::Fall));
        assert_eq!(brain.y, brain.ground_y());
        assert!(brain.y > SHELF.y - brain.height);
    }
    // A ledge that only grows under him is still his ledge.
    let mut brain = fresh();
    put_on_shelf(&mut brain);
    let wider = Ledge {
        left: 200.0,
        right: 700.0,
        y: SHELF.y,
    };
    brain.set_ledges(&[
        wider,
        Ledge {
            left: 0.0,
            right: 100.0,
            y: 300.0,
        },
    ]);
    assert_eq!(brain.state, State::Idle);
    assert_eq!(brain.support, Some(wider));
}

#[test]
fn dropped_over_a_ledge_he_lands_on_it() {
    let mut brain = fresh();
    brain.set_ledges(&[SHELF]);
    brain.grab();
    brain.drag_to(450.0, 200.0);
    brain.release();
    assert!(run_until(&mut brain, 3.0, &day(), |brain| brain.state != State::Fall));
    assert!(on_shelf(&brain));
    // A click there pets him where he sits; he does not fall off.
    brain.grab();
    brain.poke();
    assert!(brain.state == State::Act && on_shelf(&brain));

    // Dropped beside it he goes on down to the floor, even at a slow tick.
    for dt in [FRAME, SLOW] {
        let mut brain = fresh();
        brain.set_ledges(&[SHELF]);
        brain.grab();
        brain.drag_to(100.0, 200.0);
        brain.release();
        for _ in 0..ticks(3.0, dt) {
            brain.tick(dt, &day());
        }
        assert!(brain.support.is_none() && brain.y == brain.floor_y());
        brain.grab();
        brain.drag_to(450.0, 100.0);
        brain.release();
        for _ in 0..ticks(1.0, dt) {
            brain.tick(dt, &day());
        }
        assert!(on_shelf(&brain), "dt {dt}");
    }
}

#[test]
fn he_climbs_a_side_of_the_screen_hangs_there_and_comes_down() {
    let mut ways_down = HashSet::new();
    for seed in 0..12 {
        let mut brain = make_brain(seed);
        stand_at(&mut brain, 150.0);
        assert!(brain.do_action("climb"));
        assert!(
            brain.state == State::Walk && brain.facing == -1,
            "to the nearer side"
        );
        assert!(run_until(&mut brain, 5.0, &day(), |brain| acting(
            brain,
            Act::Climb
        )));
        assert_eq!(brain.x, BOUNDS.left);
        assert!(brain.climbing_wall());
        assert_eq!(brain.view().tilt, 1);
        assert_eq!(brain.view().dx, -3);
        let text = sprites::view_text(brain.view());
        assert!(
            text.lines().any(|row| row.as_bytes()[PAD_X] == b'O'),
            "feet on the wall\n{text}"
        );

        let floor = brain.floor_y();
        assert!(run_until(&mut brain, 12.0, &day(), |brain| acting(
            brain,
            Act::Hang
        )));
        assert!(brain.y < floor - 2.0 * brain.height && brain.y >= BOUNDS.top);
        assert!(brain.climbing_wall());
        let height = brain.y;
        let mut poses = HashSet::new();
        while acting(&brain, Act::Hang) {
            brain.tick(FRAME, &day());
            poses.insert(brain.view().pose);
            if acting(&brain, Act::Hang) {
                assert_eq!((brain.x, brain.y), (BOUNDS.left, height));
            }
        }
        assert!(poses.contains(&Pose::WaveA), "a wave from up there");
        ways_down.insert(doing(&brain));
        assert!(run_until(&mut brain, 5.0, &day(), |brain| {
            assert_inside(brain);
            brain.wall == 0 && brain.state != State::Fall
        }));
        assert_eq!(brain.y, floor);
        assert!(!brain.climbing_wall());
        assert_eq!(brain.view().tilt, 0);
    }
    assert_eq!(
        ways_down,
        HashSet::from([(State::Act, Some(Act::Slide)), (State::Fall, None)])
    );

    // A ledge that reaches the wall is somewhere to climb to.
    let by_the_wall = Ledge {
        left: 0.0,
        right: 300.0,
        y: 250.0,
    };
    let mut stepped_on = 0;
    for seed in 0..10 {
        let mut brain = make_brain(seed);
        stand_at(&mut brain, 150.0);
        brain.set_ledges(&[by_the_wall, SHELF]);
        assert!(brain.do_action("climb"));
        let done =
            |brain: &Brain| brain.wall == 0 && !matches!(brain.state, State::Walk | State::Fall);
        assert!(run_until(&mut brain, 30.0, &day(), done));
        if brain.support == Some(by_the_wall) {
            stepped_on += 1;
            assert_eq!(brain.y, by_the_wall.y - brain.height);
            assert_eq!(brain.view().tilt, 0);
        }
    }
    assert!((3..10).contains(&stepped_on), "{stepped_on}");

    // The right side works the same; a click knocks him off; with no room he stays down.
    let mut brain = fresh();
    stand_at(&mut brain, 650.0);
    assert!(brain.do_action("climb"));
    assert!(run_until(&mut brain, 5.0, &day(), |brain| acting(
        brain,
        Act::Climb
    )));
    assert_eq!(
        (brain.x, brain.view().tilt, brain.view().dx),
        (brain.right_edge(), -1, 3)
    );
    run(&mut brain, 1.0);
    assert!(!brain.do_action("jump"), "busy climbing");
    brain.grab();
    brain.poke();
    assert_eq!(brain.state, State::Fall);
    assert!(run_until(&mut brain, 3.0, &day(), |brain| brain.state != State::Fall));
    assert_eq!(brain.y, brain.floor_y());

    let mut brain = Brain::new(
        Bounds {
            left: 0.0,
            right: 800.0,
            top: 450.0,
            floor: 600.0,
        },
        6.0,
        1,
    );
    assert!(!brain.do_action("climb"));
}

// ---- music extras ----

#[test]
fn headphones_go_on_with_the_music_and_fit_under_the_hat() {
    let mut brain = fresh();
    assert!(!brain.view().headphones);
    let bare = draw(&brain);
    brain.set_music(true);
    assert!(brain.view().headphones);
    brain.set_hat(true);
    assert!(brain.view().headphones && brain.view().hat);
    let both = draw(&brain);
    let band = |canvas: &Canvas| {
        canvas
            .cells
            .iter()
            .flatten()
            .filter(|&&c| c == sprites::INDIGO)
            .count()
    };
    let red = |canvas: &Canvas| {
        canvas
            .cells
            .iter()
            .flatten()
            .filter(|&&c| c == sprites::HAT_RED)
            .count()
    };
    assert!(band(&both) >= 6 && red(&both) > 10 && band(&bare) == 0);
    brain.grab();
    assert!(brain.view().headphones, "they stay on in the hand");
    brain.set_music(false);
    assert!(!brain.view().headphones);
}

/// Dance to beats `period` apart and collect what shows.
fn dance(
    period: f32,
    energy: f32,
    beats: usize,
) -> (HashSet<Move>, HashSet<Item>, HashSet<Mouth>, usize) {
    let mut brain = make_brain(6);
    brain.set_music(true);
    brain.set_energy(energy);
    let (mut moves, mut items, mut mouths) = (HashSet::new(), HashSet::new(), HashSet::new());
    let mut stars = 0;
    for beat in 0..beats {
        brain.beat(if beat % 8 == 0 { 1.6 } else { 1.0 });
        for _ in 0..ticks(period, FRAME) {
            brain.tick(FRAME, &day());
            let view = brain.view();
            moves.insert(brain.dance_move);
            items.insert(view.item);
            mouths.insert(view.mouth);
            if view.mouth == Mouth::Open {
                assert!(
                    brain.beat_age < 0.5 * brain.beat_period + FRAME,
                    "he sings on the beat"
                );
            }
            if brain.dance_move == Move::Headbang {
                stars = stars.max(count(&brain, Glyph::Star));
            }
            assert_inside(&brain);
            draw(&brain);
        }
    }
    (moves, items, mouths, stars)
}

#[test]
fn calm_music_brings_out_the_guitar_and_singing_and_wild_music_the_new_moves() {
    let (moves, items, mouths, _) = dance(0.75, 0.5, 200);
    for step in [Move::Strum, Move::Sing, Move::ArmWave] {
        assert!(moves.contains(&step), "{step:?}");
    }
    assert!(items.contains(&Item::Guitar));
    assert!(mouths.contains(&Mouth::Open) && mouths.contains(&Mouth::None));

    let (moves, items, _, stars) = dance(0.35, 0.5, 300);
    for step in [Move::Headbang, Move::Conga, Move::Twirl] {
        assert!(moves.contains(&step), "{step:?}");
    }
    assert!(!items.contains(&Item::Guitar), "no guitar in wild music");
    assert!(stars >= 1, "stars fly when he bangs his head");
}

#[test]
fn the_conga_line_moves_along_and_turns_at_the_edge() {
    let mut brain = make_brain(6);
    brain.set_music(true);
    let near_edge = BOUNDS.right - brain.width - 5.0;
    stand_at(&mut brain, near_edge);
    brain.begin(Act::Dance);
    brain.dance_move = Move::Conga;
    brain.dance_dir = 1;
    let mut places = HashSet::new();
    let mut kicked = false;
    for beat in 1..40 {
        brain.beat_i = beat * 4 - 4 + beat % 3;
        brain.dance_move = Move::Conga;
        brain.beat(1.0);
        brain.dance_move = Move::Conga;
        brain.tick(FRAME, &day());
        places.insert(brain.x as i32);
        kicked |= matches!(brain.view().pose, Pose::KickL | Pose::KickR);
        assert_inside(&brain);
    }
    assert!(places.len() > 5 && kicked);
    assert!(
        places.iter().any(|&x| x < 600),
        "he turned back from the edge"
    );
}

// ---- the long random walk ----

fn random_ledges(rng: &mut Rng, ledges: &mut [Ledge; 3]) -> usize {
    let count = rng.below(4);
    for ledge in ledges.iter_mut().take(count) {
        let left = rng.range(-100.0, 700.0);
        *ledge = Ledge {
            left,
            right: left + rng.range(20.0, 500.0),
            y: rng.range(-50.0, 650.0),
        };
    }
    count
}

#[test]
fn random_walk_stays_on_screen_never_sticks_and_never_panics() {
    let names: Vec<&str> = COMMANDS.iter().map(|&(name, _)| name).collect();
    let mut seen = HashSet::new();
    // `WALK_SEEDS=500 cargo test random_walk` goes looking for rare trouble.
    let seeds = std::env::var("WALK_SEEDS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(10u64);
    for seed in 0..seeds {
        for dt in [FRAME, SLOW] {
            let mut rng = Rng::new(1000 + seed);
            let mut brain = Brain::new(BOUNDS, if seed % 3 == 2 { 4.0 } else { 6.0 }, seed);
            let mut senses = day();
            let mut mouse = (400.0f32, 300.0f32);
            let mut mouse_to = mouse;
            let mut mouse_speed = 0.0;
            let mut held = 0.0f32;
            let mut next_beat = 0.0f32;
            let mut music = false;
            let mut same_for = 0.0;
            let mut before = doing(&brain);
            let mut canvas = Canvas::new();
            let mut prop_canvas = PropCanvas::new();
            let mut ledges = [SHELF; 3];

            for _ in 0..ticks(420.0, dt) {
                // The mouse wanders, rests, darts, or goes away.
                if rng.chance(dt * 0.3) {
                    mouse_to = (rng.range(-50.0, 850.0), rng.range(-50.0, 650.0));
                    mouse_speed = rng.pick(&[0.0, 60.0, 150.0, 600.0, 4000.0]);
                    senses.cursor = if rng.chance(0.15) { None } else { Some(mouse) };
                }
                let (dx, dy) = (mouse_to.0 - mouse.0, mouse_to.1 - mouse.1);
                let far = dx.hypot(dy);
                if far > 1.0 {
                    let step = (mouse_speed * dt).min(far);
                    mouse = (mouse.0 + dx / far * step, mouse.1 + dy / far * step);
                }
                if senses.cursor.is_some() {
                    senses.cursor = Some(mouse);
                }
                // The world changes now and then.
                if rng.chance(dt * 0.05) {
                    senses.typing = rng.chance(0.4);
                    senses.cpu_load = rng.unit();
                    senses.battery_low = rng.chance(0.2);
                    senses.hour = rng.below(24) as u8;
                    senses.minute = rng.pick(&[0, 0, 30, 59]);
                    (senses.month, senses.day) = rng.pick(&[(6, 15), (12, 31), (1, 1), (3, 3)]);
                    senses.idle_seconds = rng.pick(&[0.0, 0.0, 30.0, 200.0, 1000.0]);
                }
                if rng.chance(dt * 0.04) {
                    let count = random_ledges(&mut rng, &mut ledges);
                    brain.set_ledges(&ledges[..count]);
                }
                if rng.chance(dt * 0.004) {
                    let floor = rng.range(450.0, 600.0);
                    brain.set_bounds(Bounds {
                        right: rng.range(500.0, 800.0),
                        floor,
                        ..BOUNDS
                    });
                }
                if rng.chance(dt * 0.02) {
                    brain.set_hat(rng.chance(0.5));
                }
                if rng.chance(dt * 0.02) {
                    music = !music;
                    brain.set_music(music);
                }
                if music {
                    next_beat -= dt;
                    if next_beat <= 0.0 {
                        next_beat = rng.pick(&[0.3, 0.5, 0.5, 0.8, 4.0]);
                        brain.beat(rng.pick(&[1.0, 1.0, 1.6, 2.5]));
                        brain.set_energy(rng.unit());
                    }
                    if rng.chance(dt * 0.05) {
                        brain.new_song();
                    }
                }
                // The user plays with him.
                if rng.chance(dt * 0.08) {
                    brain.do_action(rng.pick(&names));
                }
                if rng.chance(dt * 0.1) {
                    brain.stroke(rng.range(0.0, 200.0));
                }
                if held > 0.0 {
                    held -= dt;
                    brain.drag_to(mouse.0, mouse.1);
                    if held <= 0.0 {
                        if rng.chance(0.3) {
                            brain.poke();
                        }
                        brain.release();
                    }
                } else if rng.chance(dt * 0.04) {
                    brain.grab();
                    assert_eq!(brain.state, State::Held);
                    held = rng.range(0.0, 3.0);
                    if rng.chance(0.3) {
                        brain.poke();
                        held = 0.0;
                    }
                }

                brain.tick(dt, &senses);

                assert_inside(&brain);
                compose(brain.view(), &mut canvas);
                assert!(canvas
                    .cells
                    .iter()
                    .flatten()
                    .any(|&cell| cell == sprites::BODY));
                for prop in brain.props() {
                    compose_prop(prop, &mut prop_canvas);
                }
                let now = doing(&brain);
                seen.insert(now);
                let excused = match now {
                    (State::Held, _) => true,
                    (State::Act, Some(Act::Dance)) => music,
                    (State::Act, Some(Act::Nap)) => senses.idle_seconds > 5.0,
                    _ => false,
                };
                same_for = if now == before && !excused {
                    same_for + dt
                } else {
                    0.0
                };
                before = now;
                assert!(same_for < 60.0, "stuck in {now:?} (seed {seed}, dt {dt})");
                if brain.state != State::Held && brain.state != State::Fall && brain.wall == 0 {
                    assert!(
                        (brain.y - brain.ground_y()).abs() < 0.6,
                        "{now:?} off the ground"
                    );
                }
            }
        }
    }
    assert!(seen.len() > 55, "only {} different things", seen.len());
}

/// Not a check: `cargo test tally -- --ignored --nocapture` prints how often
/// he starts each thing in an hour left to himself.
#[test]
#[ignore]
fn tally() {
    use std::collections::BTreeMap;
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut time: BTreeMap<String, f32> = BTreeMap::new();
    let mode = std::env::var("MODE").unwrap_or_default();
    let seeds = 10;
    for seed in 0..seeds {
        let mut brain = make_brain(seed);
        brain.set_ledges(&[SHELF]);
        brain.set_hat(mode == "hat");
        let mut before = doing(&brain);
        let mut senses = day();
        senses.typing = mode == "typing";
        if mode == "night" {
            senses.hour = 1;
        }
        let mut rng = Rng::new(seed);
        let (mut mouse, mut to, mut speed) = ((400.0f32, 300.0f32), (400.0f32, 300.0f32), 0.0f32);
        for _ in 0..ticks(3600.0, FRAME) {
            if mode == "mouse" {
                // A mouse at work: mostly still, with moves at every pace.
                if rng.chance(FRAME * 0.5) {
                    to = (rng.range(0.0, 800.0), rng.range(0.0, 600.0));
                    speed = rng.pick(&[0.0, 0.0, 200.0, 600.0, 1500.0, 3000.0]);
                }
                let (dx, dy) = (to.0 - mouse.0, to.1 - mouse.1);
                let far = dx.hypot(dy);
                if far > 1.0 {
                    let step = (speed * FRAME).min(far);
                    mouse = (mouse.0 + dx / far * step, mouse.1 + dy / far * step);
                }
                senses.cursor = Some(mouse);
            }
            brain.tick(FRAME, &senses);
            let now = doing(&brain);
            let name = format!(
                "{:?}",
                now.1
                    .map_or(format!("{:?}", now.0), |act| format!("{act:?}"))
            );
            *time.entry(name.clone()).or_default() += FRAME;
            if now != before {
                *counts.entry(name).or_default() += 1;
            }
            before = now;
        }
    }
    for (name, count) in &counts {
        println!(
            "{name:14} {:6.1} an hour, {:5.1}% of the time",
            *count as f32 / seeds as f32,
            time[name] / (36.0 * seeds as f32)
        );
    }
}

/// Not a check: `ACT=sneeze cargo test film -- --ignored --nocapture` prints
/// every different picture of an action, to look at while drawing.
#[test]
#[ignore]
fn film() {
    let name = std::env::var("ACT").unwrap_or_else(|_| "sneeze".to_string());
    let seconds: f32 = std::env::var("SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(4.0);
    let mut brain = fresh();
    brain.set_hat(std::env::var("HAT").is_ok());
    brain.do_action(&name);
    let mut last = String::new();
    for step in 0..ticks(seconds, FRAME) {
        brain.tick(FRAME, &day());
        let text = sprites::view_text(brain.view());
        if text != last {
            println!("{:.2} {:?}\n{text}", step as f32 * FRAME, doing(&brain).1);
            last = text;
        }
    }
}

fn snow_test_field() -> crate::seasonal::Field {
    let mut field = crate::seasonal::Field::default();
    field.resize(800.0, 600.0);
    for x in (0..800).step_by(6) {
        field.deposit(x as f32, 30.0 + x as f32 * 0.035);
    }
    field
}

#[test]
fn snow_profile_carries_the_pet_over_slopes_and_small_settling() {
    let mut brain = make_brain(91);
    stand_at(&mut brain, 220.0);
    let mut field = snow_test_field();
    brain.set_snow_profile(field.profile(0.0, 600.0));
    assert_eq!(brain.y, brain.floor_y());
    assert!(brain.y < BOUNDS.floor - brain.height - 25.0);
    brain.state = State::Walk;
    brain.state_left = 10.0;
    brain.facing = 1;
    brain.target_x = None;
    brain.gait = Gait::Walk;
    for _ in 0..90 {
        brain.tick(FRAME, &day());
        assert_ne!(brain.state, State::Fall);
        assert!((brain.y - brain.floor_y()).abs() < 0.001);
    }
    let before = brain.y;
    let center = brain.x + brain.width * 0.5;
    field.press(center, brain.width * 0.34, 0.08);
    brain.set_snow_profile(field.profile(0.0, 600.0));
    assert_ne!(brain.state, State::Fall);
    assert!(brain.y >= before && brain.y - before <= 3.01);
    assert_eq!(brain.y, brain.floor_y());
    brain.set_snow_profile(None);
    assert_eq!(brain.state, State::Fall);
    assert!(run_until(&mut brain, 3.0, &day(), |brain| brain.state != State::Fall));
    assert_eq!(brain.y, BOUNDS.floor - brain.height);
}

#[test]
fn falling_pet_lands_on_snow_and_held_or_window_pet_is_not_teleported() {
    let mut brain = make_brain(92);
    stand_at(&mut brain, 300.0);
    let field = snow_test_field();
    brain.set_snow_profile(field.profile(0.0, 600.0));
    brain.state = State::Fall;
    brain.air = Air::Drop;
    brain.y -= 100.0;
    brain.vy = 120.0;
    assert!(run_until(&mut brain, 3.0, &day(), |brain| brain.state != State::Fall));
    assert_eq!(brain.y, brain.floor_y());
    assert!(brain.y + brain.height < 580.0);
    brain.grab();
    let held_y = brain.y;
    brain.set_snow_profile(None);
    assert_eq!(brain.y, held_y);
    assert_eq!(brain.state, State::Held);
    brain.state = State::Idle;
    brain.support = Some(SHELF);
    brain.y = SHELF.y - brain.height;
    let shelf_y = brain.y;
    brain.set_snow_profile(field.profile(0.0, 600.0));
    assert_eq!(brain.y, shelf_y);
    assert_eq!(brain.support, Some(SHELF));
}

#[test]
fn snow_profile_offsets_and_top_of_viewport_do_not_limit_stored_snow() {
    let mut brain = Brain::new(
        Bounds {
            left: -900.0,
            right: -100.0,
            top: -200.0,
            floor: 600.0,
        },
        3.0,
        93,
    );
    let mut field = snow_test_field();
    brain.set_snow_profile(field.profile(-900.0, 600.0));
    assert!(brain.y < 600.0 - brain.height);
    field.deposit(400.0, 10_000_000.0);
    let total = field.total();
    brain.set_snow_profile(field.profile(-900.0, 600.0));
    assert_eq!(brain.y, -200.0);
    assert_eq!(field.total(), total);
}

#[test]
fn slow_snow_settling_does_not_cancel_an_active_christmas_visit() {
    let mut brain = make_brain(94);
    brain.set_christmas(true);
    let mut gift = christmas_target(2, PropKind::ChristmasPresents, 240.0, 480.0);
    brain.set_christmas_targets(&[gift]);
    let stand_x = gift.x - brain.width + 2.0 * brain.unit;
    stand_at(&mut brain, stand_x);
    brain.christmas_wait = 0.0;
    assert!(brain.seek_christmas());
    for _ in 0..30 {
        gift.y -= 0.25;
        brain.set_christmas_targets(&[gift]);
        assert!(
            matches!(brain.goal, Goal::Christmas(2))
                || matches!(brain.act, Some(Act::Christmas(2)))
        );
    }
    gift.y -= 100.0;
    brain.set_christmas_targets(&[gift]);
    assert!(!matches!(brain.goal, Goal::Christmas(_)));
    assert!(!matches!(brain.act, Some(Act::Christmas(_))));
}

#[test]
fn update_notice_waits_for_existing_speech_and_does_not_replace_the_pets_activity() {
    let mut brain = make_brain(77);
    brain.say(Bubble::Hi, 0.1);
    brain.refresh();
    assert!(!brain.notify_update());
    run(&mut brain, 0.3);
    brain.do_action("read");
    brain.bubble_left = 0.0;
    let before = doing(&brain);
    assert!(brain.notify_update());
    assert_eq!(doing(&brain), before);
    assert_eq!(brain.view().bubble, Bubble::Update);
    brain.say(Bubble::Hi, 1.0);
    brain.refresh();
    assert_eq!(brain.view().bubble, Bubble::Update);
    brain.do_action("wave");
    assert!(acting(&brain, Act::Wave));
    assert_eq!(brain.view().bubble, Bubble::Update);
    run(&mut brain, 8.2);
    assert_ne!(brain.view().bubble, Bubble::Update);
}

#[test]
fn update_notice_waits_while_held_petted_or_asleep() {
    let mut brain = make_brain(78);
    brain.grab();
    assert!(!brain.notify_update());
    brain.release();
    assert!(!brain.notify_update());
    run(&mut brain, 3.0);
    brain.start_pat();
    assert!(!brain.notify_update());
    brain.cancel_pat();
    brain.begin(Act::Nap);
    brain.bubble_left = 0.0;
    assert!(!brain.notify_update());
}

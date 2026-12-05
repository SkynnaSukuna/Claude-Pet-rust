use clawdpet::brain::{Bounds, Brain, Senses};
use clawdpet::christmas::{
    ChristmasAction, DecorationId, Scene, Screen, TreeTask, SNOWMAN_MELT_DELAY,
    SNOWMAN_MELT_DURATION,
};
use clawdpet::shell::Rect;
use clawdpet::sprites::{PropKind, TreeDecor, MAX_PROPS};

const AREA: Rect = Rect {
    left: 0,
    top: 0,
    right: 1920,
    bottom: 1040,
};

fn afternoon() -> Senses {
    Senses {
        hour: 14,
        minute: 30,
        month: 7,
        day: 9,
        ..Senses::default()
    }
}

fn tree_complete(tree: TreeDecor) -> bool {
    tree.ornaments == 6 && tree.garland && tree.topper && tree.lights == 3
}

fn make_scene(seed: u64) -> Scene {
    Scene::new(
        vec![Screen {
            bounds: AREA,
            work_area: AREA,
            busy: false,
        }],
        6,
        seed,
    )
}

#[derive(Clone, Copy)]
struct OpenedPresent {
    id: DecorationId,
    at: f32,
    x: f32,
    y: f32,
    screen: usize,
}

#[test]
fn snowmen_melt_with_wall_time_and_expire_while_the_scene_is_busy() {
    let mut scene = Scene::new_with_kinds(
        vec![Screen {
            bounds: AREA,
            work_area: AREA,
            busy: true,
        }],
        6,
        17,
        &[PropKind::Snowman, PropKind::ChristmasPresents],
    );
    let snowman = scene.objects()[0].id;
    assert!(!scene.advance_lifetimes(SNOWMAN_MELT_DELAY as f32));
    assert_eq!(scene.objects()[0].snowman_melt_stage(), 0);
    assert!(!scene.advance_lifetimes((SNOWMAN_MELT_DURATION * 0.5) as f32));
    assert_eq!(
        scene.objects()[0].snowman_melt_stage(),
        clawdpet::sprites::SNOWMAN_MELT_STAGES / 2
    );
    scene.randomize(18);
    scene.refresh_screens(
        vec![Screen {
            bounds: AREA,
            work_area: AREA,
            busy: false,
        }],
        4,
    );
    let object = scene.objects()[0];
    assert!(scene.begin_drag(snowman, (object.x, object.y)));
    for dt in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(!scene.advance_lifetimes(dt));
    }
    assert_eq!(
        scene.objects()[0].snowman_melt_stage(),
        clawdpet::sprites::SNOWMAN_MELT_STAGES / 2
    );
    assert!(scene.advance_lifetimes((SNOWMAN_MELT_DURATION * 0.5) as f32));
    assert_eq!(scene.dragging(), None);
    assert_eq!(
        scene.saved_decoration_counts([PropKind::Snowman, PropKind::ChristmasPresents]),
        [0, 1]
    );
    scene.apply_event(clawdpet::christmas::ChristmasEvent {
        id: snowman,
        action: ChristmasAction::Greet,
    });
    assert_eq!(scene.objects().len(), 1);
}

#[test]
fn snowman_lifetimes_are_separate_from_bounded_physics() {
    let mut scene = Scene::new_with_kinds(
        vec![Screen {
            bounds: AREA,
            work_area: AREA,
            busy: false,
        }],
        6,
        19,
        &[PropKind::Snowman],
    );
    scene.advance_lifetimes((SNOWMAN_MELT_DELAY + SNOWMAN_MELT_DURATION * 0.5) as f32);
    let stage = scene.objects()[0].snowman_melt_stage();
    for _ in 0..20 {
        scene.tick_physics(0.5, &[]);
    }
    assert_eq!(scene.objects()[0].snowman_melt_stage(), stage);
    scene.tick((SNOWMAN_MELT_DURATION * 0.5) as f32);
    assert!(scene.objects().is_empty());
}

#[test]
fn christmas_autopilot_finishes_the_shared_tree_and_opens_visible_presents() {
    // Use the same feedback loop as the shell: settled scene targets go into
    // Brain, every semantic event goes back into Scene, then physics advances.
    // No test-side implementation of ornament counts or present timers.
    for seed in [1, 23, 42] {
        for dt in [1.0 / 60.0, 0.09, 0.1] {
            let mut scene = make_scene(seed);
            let mut pet = Brain::new(
                Bounds {
                    left: AREA.left as f32,
                    right: AREA.right as f32,
                    top: AREA.top as f32,
                    floor: AREA.bottom as f32,
                },
                6.0,
                seed,
            );
            pet.set_christmas(true);
            let mut first_decoration_at = None;
            let mut completed_at = None;
            let mut opened: Option<OpenedPresent> = None;
            let mut content_stayed_visible = false;
            let mut relocated = false;
            let mut elapsed = 0.0;
            while elapsed < 240.0 {
                pet.set_christmas_targets(&scene.targets(AREA));
                pet.tick(dt, &afternoon());
                assert!(pet.view().hat);
                assert!(pet.props().len() <= MAX_PROPS);
                assert!(pet.props().iter().all(|prop| !prop.kind.is_christmas()));
                while let Some(event) = pet.take_christmas_event() {
                    let before = *scene
                        .objects()
                        .iter()
                        .find(|object| object.id == event.id)
                        .expect("event must address a real scene object");
                    match event.action {
                        ChristmasAction::Decorate(task) => {
                            assert_ne!(task, TreeTask::Palette, "colour is cosmetic");
                            first_decoration_at.get_or_insert(elapsed);
                        }
                        ChristmasAction::OpenPresent => {
                            assert_eq!(before.kind, PropKind::ChristmasPresents);
                            let snapshot = scene
                                .targets(AREA)
                                .into_iter()
                                .find(|target| target.id == event.id)
                                .expect("opened present must be a settled local target");
                            assert!(!snapshot.present_open, "an open box is not reopened");
                            opened.get_or_insert(OpenedPresent {
                                id: event.id,
                                at: elapsed,
                                x: before.x,
                                y: before.y,
                                screen: before.screen,
                            });
                        }
                        ChristmasAction::Move => {
                            if let Some(present) = opened.filter(|present| present.id == event.id) {
                                assert!(
                                    elapsed - present.at >= 5.0,
                                    "a just-opened present must remain visible, seed {seed}, dt {dt}"
                                );
                            }
                            relocated = true;
                        }
                        ChristmasAction::Greet => {}
                    }
                    scene.apply_event(event);
                }
                scene.tick(dt);
                elapsed += dt;

                let tree = scene
                    .objects()
                    .iter()
                    .find(|object| object.kind == PropKind::ChristmasTree)
                    .expect("the shared scene retains its tree");
                if tree_complete(tree.tree) {
                    completed_at.get_or_insert(elapsed);
                }
                if let Some(present) = opened {
                    if elapsed - present.at <= 5.0 {
                        let object = scene
                            .objects()
                            .iter()
                            .find(|object| object.id == present.id)
                            .unwrap();
                        assert_eq!(
                            (object.x, object.y, object.screen),
                            (present.x, present.y, present.screen)
                        );
                        assert!(scene
                            .targets(AREA)
                            .iter()
                            .any(|target| target.id == present.id && target.present_open));
                        if elapsed - present.at >= 4.5 {
                            content_stayed_visible = true;
                        }
                    }
                }
                if completed_at.is_some() && content_stayed_visible && relocated {
                    break;
                }
            }
            let first = first_decoration_at.expect("pet must start decorating the tree");
            assert!(
                first < 45.0,
                "first decoration at {first}, seed {seed}, dt {dt}"
            );
            let completed = completed_at.expect("pet must complete the tree");
            assert!(
                completed < 150.0,
                "tree finished at {completed}, seed {seed}, dt {dt}"
            );
            assert!(
                opened.is_some(),
                "pet must open a present, seed {seed}, dt {dt}"
            );
            assert!(
                content_stayed_visible,
                "gift contents must remain visible, seed {seed}, dt {dt}"
            );
            assert!(
                relocated,
                "pet must rearrange a decoration, seed {seed}, dt {dt}"
            );
            assert!(
                elapsed < 240.0,
                "scene should progress within four simulated minutes"
            );

            let ordinary = pet.props().len();
            pet.set_christmas(false);
            pet.set_christmas_targets(&[]);
            assert!(!pet.view().hat);
            assert_eq!(pet.props().len(), ordinary);
            assert!(pet.props().iter().all(|prop| !prop.kind.is_christmas()));
        }
    }
}

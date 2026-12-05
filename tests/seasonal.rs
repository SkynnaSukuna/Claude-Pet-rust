//! End-to-end checks of seasonal scenes driven by the real pet, without native windows.
use clawdpet::brain::{Bounds, Brain, Senses};
use clawdpet::seasonal::summer::Summer;
use clawdpet::seasonal::winter::Winter;
use clawdpet::seasonal::{Canvas, Field, Input, Pet, PetAction, Pointer, Scene};
use clawdpet::seasons::{Season, Weather};
use std::collections::HashSet;

fn check_scene(season: Season) {
    let mut scene = Scene::new(42);
    scene.set_season(season);
    let mut weather = Weather::new(29);
    weather.set_season(season);
    let mut brain = Brain::new(
        Bounds {
            left: 0.0,
            right: 1100.0,
            top: 0.0,
            floor: 650.0,
        },
        4.0,
        133,
    );
    let senses = Senses {
        hour: 12,
        month: 6,
        day: 10,
        ..Senses::default()
    };
    let mut actions = HashSet::new();
    let mut near_gather = 0;
    let mut supported_ride = 0;
    let mut jumping = 0;
    let mut snow_supported = 0;
    scene.field.resize(1100.0, 650.0);
    // A real pre-existing ground coating, not an imaginary mode inventory.
    for x in (0..1100).step_by(24) {
        scene.field.deposit(
            x as f32,
            if season == Season::Winter {
                240.0
            } else {
                42.0
            },
        );
    }
    for _ in 0..18_000 {
        let dt = 0.02;
        if season == Season::Winter {
            brain.set_snow_profile(scene.field.profile(0.0, 650.0));
        }
        brain.tick(dt, &senses);
        weather.tick_with_field(dt, 1100, 650, &[], &scene.field);
        for landing in weather.landing_amounts() {
            scene.field.deposit(landing.x, landing.amount);
        }
        let pet = brain.seasonal_pet();
        if season == Season::Winter
            && pet.grounded
            && scene.field.height_at(pet.x) > 24.0
            && (pet.y - (650.0 - scene.field.height_at(pet.x))).abs() < 1.0
        {
            snow_supported += 1;
        }
        let request = scene.tick(
            dt,
            Input {
                width: 1100.0,
                height: 700.0,
                floor: 650.0,
                pointer: None,
                pet: Some(pet),
            },
        );
        if let Some(request) = request {
            actions.insert(request.action);
            if matches!(
                request.action,
                PetAction::Gather | PetAction::Roll | PetAction::Build
            ) && pet.available
                && pet.grounded
                && (pet.x - request.x).abs() < pet.width * 0.5 + 20.0
            {
                near_gather += 1;
            }
            if matches!(request.action, PetAction::Swing | PetAction::Slide)
                && pet.available
                && pet.grounded
                && pet.y < 640.0
            {
                supported_ride += 1;
            }
        }
        if pet.available && !pet.grounded {
            jumping += 1;
        }
        brain.request_seasonal(request);
        let (x, y) = brain.position();
        assert!(x.is_finite() && y.is_finite(), "{season:?}");
        assert!(scene.field.total().is_finite());
    }
    assert!(
        near_gather > 20,
        "{season:?}: actual pet never gathered: {actions:?}"
    );
    match season {
        Season::Spring | Season::Summer => assert!(
            supported_ride > 20,
            "{season:?}: no actual supported ride: {actions:?}"
        ),
        Season::Autumn => {
            assert!(
                actions.contains(&PetAction::Jump),
                "no autumn jump: {actions:?}"
            );
            assert!(jumping > 0);
            assert!(
                actions.contains(&PetAction::Cheer),
                "no autumn landing cheer: {actions:?}"
            );
        }
        Season::Winter => {
            assert!(snow_supported > 20, "pet did not stay on deep snow");
            assert!(
                actions.contains(&PetAction::Throw) || actions.contains(&PetAction::Build),
                "no winter crafting: {actions:?}"
            );
        }
        Season::Off => unreachable!(),
    }
    let mut pixels = vec![0; 1100 * 700];
    scene.draw(&mut pixels, 1100);
    assert!(pixels.iter().any(|&pixel| pixel != 0));
}

#[test]
fn spring_and_summer_toys_require_an_authorized_left_press() {
    for (season, swing_x, bubbles_x) in [
        (Season::Spring, 1200.0 * 0.29, 1200.0 * 0.485),
        (Season::Summer, 1200.0 * 0.285, 1200.0 * 0.735),
    ] {
        let mut scene = Scene::new(131);
        let mut control = Scene::new(131);
        for scene in [&mut scene, &mut control] {
            scene.set_season(season);
            scene.set_cleaner_managed(true);
        }
        let input = Input {
            width: 1200.0,
            height: 800.0,
            floor: 720.0,
            pointer: None,
            pet: Some(Pet {
                x: 1100.0,
                y: 720.0,
                width: 64.0,
                height: 64.0,
                facing: 1,
                available: true,
                grounded: true,
                on_ledge: false,
            }),
        };
        let held = Pointer {
            x: swing_x,
            y: 700.0,
            down: true,
            ..Pointer::default()
        };
        // A blocked physical press and entry with an already-held button carry
        // down=true but no authorized edge. Neither may select a toy.
        for pointer in [Some(held), None, Some(held)] {
            assert_eq!(
                scene.tick(0.02, Input { pointer, ..input }),
                control.tick(0.02, input),
                "{season:?}: a blocked or held press selected a toy"
            );
        }
        scene.tick(0.02, input);
        control.tick(0.02, input);
        let click = Some(Pointer {
            left_pressed: true,
            ..held
        });
        let request = scene.tick(
            0.02,
            Input {
                pointer: click,
                ..input
            },
        );
        assert_eq!(
            request,
            control.tick(
                0.02,
                Input {
                    pointer: click,
                    ..input
                }
            )
        );
        assert_eq!(request.unwrap().action, PetAction::Swing);
        let held_over_bubbles = Some(Pointer {
            x: bubbles_x,
            ..held
        });
        for pointer in [held_over_bubbles, None, held_over_bubbles] {
            assert_eq!(
                scene.tick(0.02, Input { pointer, ..input }),
                control.tick(0.02, input),
                "{season:?}: holding or re-entering changed the selected toy"
            );
        }
    }
}

#[test]
fn summer_ride_requests_fit_a_large_pet_on_a_narrow_work_area() {
    for (toy_x, action) in [
        (160.0 * 0.115, PetAction::Slide),
        (160.0 * 0.285, PetAction::Swing),
    ] {
        let mut summer = Summer::new(59);
        let mut field = Field::default();
        field.resize(160.0, 260.0);
        let mut pet = Pet {
            x: 88.0,
            y: 260.0,
            width: 144.0,
            height: 96.0,
            facing: 1,
            available: true,
            grounded: true,
            on_ledge: false,
        };
        let mut elevated = false;
        let mut exited = false;
        for tick in 0..160 {
            let request = summer
                .tick(
                    0.05,
                    &mut field,
                    Input {
                        width: 160.0,
                        height: 300.0,
                        floor: 260.0,
                        pointer: (tick == 0).then_some(Pointer {
                            x: toy_x,
                            y: 245.0,
                            down: true,
                            left_pressed: true,
                            ..Pointer::default()
                        }),
                        pet: Some(pet),
                    },
                )
                .expect("a ride keeps requesting a reachable seat until it exits");
            assert!(
                (72.0..=88.0).contains(&request.x),
                "{action:?}: {request:?}"
            );
            elevated |= request.y < 250.0;
            pet.x = request.x;
            pet.y = request.y;
            if request.action == PetAction::Cheer {
                exited = true;
                assert_eq!(request.y, 260.0);
                break;
            }
            assert_eq!(request.action, action);
        }
        assert!(elevated, "{action:?}: pet never boarded");
        assert!(exited, "{action:?}: ride never finished");
    }
}

#[test]
fn summer_airborne_pet_returns_to_the_boarding_point() {
    let mut summer = Summer::new(61);
    let mut field = Field::default();
    field.resize(1200.0, 720.0);
    let mut pet = Pet {
        x: 1200.0 * 0.285,
        y: 720.0,
        width: 64.0,
        height: 64.0,
        facing: 1,
        available: true,
        grounded: true,
        on_ledge: false,
    };
    let input = |pet, pointer| Input {
        width: 1200.0,
        height: 800.0,
        floor: 720.0,
        pointer,
        pet: Some(pet),
    };
    let seat = summer
        .tick(
            0.05,
            &mut field,
            input(
                pet,
                Some(Pointer {
                    x: pet.x,
                    y: 690.0,
                    down: true,
                    left_pressed: true,
                    ..Pointer::default()
                }),
            ),
        )
        .unwrap();
    assert_eq!(seat.action, PetAction::Swing);
    assert!(seat.y < 700.0);
    pet.x = seat.x;
    pet.y = seat.y;
    pet.grounded = false;
    let request = summer.tick(0.05, &mut field, input(pet, None)).unwrap();
    assert_eq!(request.y, 720.0);
}

#[test]
fn winter_reward_toys_follow_floor_changes_without_a_width_change() {
    let mut winter = Winter::new(71);
    let mut field = Field::default();
    let input = |floor| Input {
        width: 800.0,
        height: 500.0,
        floor,
        pointer: None,
        pet: None,
    };
    winter.tick(0.0, &mut field, input(420.0));
    winter.restore_rewards([1, 0, 0, 0]);
    let render = |winter: &Winter| {
        let mut pixels = vec![0; 800 * 500];
        winter.draw(&mut Canvas {
            pixels: &mut pixels,
            stride: 800,
        });
        pixels
    };
    let before = render(&winter);
    winter.tick(0.0, &mut field, input(320.0));
    let after = render(&winter);
    assert!(before.iter().any(|&pixel| pixel != 0));
    assert!(after.iter().any(|&pixel| pixel != 0));
    for row in 0..400 {
        assert_eq!(
            &after[row * 800..(row + 1) * 800],
            &before[(row + 100) * 800..(row + 101) * 800]
        );
    }
    assert!(after[400 * 800..].iter().all(|&pixel| pixel == 0));
    assert_eq!(winter.reward_counts(), [1, 0, 0, 0]);
}

#[test]
fn winter_real_pet_gathers_and_crafts() {
    check_scene(Season::Winter);
}
#[test]
fn spring_real_pet_gathers_and_rides() {
    check_scene(Season::Spring);
}
#[test]
fn summer_real_pet_gathers_and_rides() {
    check_scene(Season::Summer);
}
#[test]
fn autumn_real_pet_jumps_into_a_pile_and_cheers() {
    check_scene(Season::Autumn);
}

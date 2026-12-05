//! Render rare events with the production event model and the real pet.
//! `cargo run --locked --example easter_preview -- target/easter-preview`

use clawdpet::brain::{Bounds, Brain, Senses};
use clawdpet::seasonal::easter::{EasterEggs, Kind};
use clawdpet::seasonal::{Canvas, Cleaner, Field, Input, Pet};
use clawdpet::seasons::Season;
use clawdpet::sprites;
use std::io::{self, Write};

const WIDTH: usize = 960;
const HEIGHT: usize = 480;
const FLOOR: f32 = 430.0;
const SCALE: usize = 4;
const DT: f32 = 0.05;

fn main() -> io::Result<()> {
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/easter-preview".into());
    for (name, kind) in [
        ("snow-roll", Kind::SnowRoll),
        ("author", Kind::Author),
        ("ufo", Kind::Ufo),
        ("leaf-crown", Kind::LeafCrown),
    ] {
        render(&output, name, kind)?;
    }
    Ok(())
}

fn initial_input() -> Input {
    Input {
        width: WIDTH as f32,
        height: HEIGHT as f32,
        floor: FLOOR,
        pointer: None,
        pet: Some(Pet {
            x: 330.0,
            y: FLOOR,
            width: sprites::WIDTH as f32 * SCALE as f32,
            height: sprites::HEIGHT as f32 * SCALE as f32,
            facing: 1,
            available: true,
            grounded: true,
            on_ledge: false,
        }),
    }
}

fn find_event(kind: Kind, input: Input) -> (EasterEggs, Cleaner, Field) {
    // Reach genuine, normally scheduled events deterministically. There is no
    // runtime debug switch or forced-event probability in the application.
    for seed in 0..100 {
        let mut eggs = EasterEggs::new(seed);
        let mut field = Field::default();
        field.resize(input.width, input.floor);
        let mut cleaner = Cleaner::new(180.0);
        if kind == Kind::SnowRoll {
            cleaner.active = true;
            cleaner.x = input.pet.unwrap().x - 125.0;
            cleaner.material = 3200.0;
            let local_x = cleaner.x;
            if eggs
                .encounter(
                    Season::Winter,
                    input.pet,
                    input.width,
                    input.floor,
                    &mut cleaner,
                    local_x,
                )
                .is_some()
            {
                return (eggs, cleaner, field);
            }
        } else {
            for _ in 0..12_000 {
                eggs.tick(DT, Season::Autumn, input, &mut field);
                if let Some(found) = eggs.active() {
                    if found == kind {
                        return (eggs, cleaner, field);
                    }
                    break;
                }
            }
        }
    }
    panic!("no deterministic fixture for {kind:?}");
}

fn render(output: &str, name: &str, kind: Kind) -> io::Result<()> {
    let folder = format!("{output}/{name}");
    std::fs::create_dir_all(&folder)?;
    let mut brain = Brain::new(
        Bounds {
            left: 0.0,
            right: WIDTH as f32,
            top: 0.0,
            floor: FLOOR,
        },
        SCALE as f32,
        92,
    );
    let input = initial_input();
    let initial_pet = input.pet.unwrap();
    brain.grab();
    brain.drag_to(
        initial_pet.x - initial_pet.width * 0.5,
        FLOOR - initial_pet.height,
    );
    brain.release();
    let senses = Senses {
        hour: 12,
        month: 10,
        day: 12,
        ..Senses::default()
    };
    for _ in 0..40 {
        brain.tick(DT, &senses);
        if brain.seasonal_pet().grounded {
            break;
        }
    }
    // Use the actual settled position when waiting for the rare event.
    assert!(brain.do_action("sit"));
    let input = Input {
        pet: Some(brain.seasonal_pet()),
        ..input
    };
    assert!(input.pet.unwrap().available && input.pet.unwrap().grounded);
    let (mut eggs, mut cleaner, mut field) = find_event(kind, input);
    let mut frames = 0;
    let mut moved = 0.0_f32;
    let start_x = brain.position().0;
    let duration = match kind {
        Kind::SnowRoll => 5.5,
        Kind::Author => 8.5,
        Kind::Ufo => 7.5,
        Kind::LeafCrown => 6.5,
    };
    for frame in 0..(duration / DT) as usize {
        if kind == Kind::SnowRoll {
            brain.set_snow_profile(field.profile(0.0, FLOOR));
        }
        brain.tick(DT, &senses);
        let pet = brain.seasonal_pet();
        let request = eggs.tick(
            DT,
            if kind == Kind::SnowRoll {
                Season::Winter
            } else {
                Season::Autumn
            },
            Input {
                pet: Some(pet),
                ..input
            },
            &mut field,
        );
        if kind == Kind::SnowRoll {
            brain.set_snow_profile(field.profile(0.0, FLOOR));
        }
        brain.request_seasonal(request);
        moved = moved.max((brain.position().0 - start_x).abs());
        if kind == Kind::SnowRoll {
            cleaner.advance(DT, 0.0, WIDTH as f32, 180.0);
        }
        let mut pixels = vec![0xff142230; WIDTH * HEIGHT];
        let mut canvas = Canvas {
            pixels: &mut pixels,
            stride: WIDTH,
        };
        canvas.rect(0.0, FLOOR, WIDTH as f32, HEIGHT as f32 - FLOOR, 0xff233a48);
        if kind == Kind::SnowRoll {
            for x in 0..WIDTH {
                let depth = field.height_at(x as f32);
                canvas.detail_rect(x as f32, FLOOR - depth, 1.0, depth, 0xfffaffff);
            }
            cleaner.draw_at(&mut canvas, cleaner.x, FLOOR, Season::Winter);
        }
        eggs.draw(&mut canvas);
        draw_pet(&mut pixels, &brain);
        write_ppm(&format!("{folder}/{frame:03}.ppm"), &pixels)?;
        frames += 1;
    }
    if kind == Kind::SnowRoll {
        assert!(
            moved > 300.0,
            "the real pet should travel inside the ball, moved {moved}"
        );
        assert_eq!(
            brain.view().snowball,
            0,
            "snow coat must clear after escape"
        );
        assert!((cleaner.material + field.total() - 3200.0).abs() < 0.02);
    }
    println!("{name}: {frames} production-rendered frames, real pet moved {moved:.1}px");
    Ok(())
}

fn draw_pet(pixels: &mut [u32], brain: &Brain) {
    let mut canvas = sprites::Canvas::new();
    sprites::compose(brain.view(), &mut canvas);
    let (x, y) = brain.position();
    let left = x.round() as i32 - (sprites::PAD_X * SCALE) as i32;
    let top = y.round() as i32 - (sprites::PAD_TOP * SCALE) as i32;
    for (row, cells) in canvas.cells.iter().enumerate() {
        for (column, &index) in cells.iter().enumerate() {
            if index == 0 {
                continue;
            }
            let [r, g, b, _] = sprites::rgba(index);
            let color = 0xff000000 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32;
            for dy in 0..SCALE {
                for dx in 0..SCALE {
                    let px = left + (column * SCALE + dx) as i32;
                    let py = top + (row * SCALE + dy) as i32;
                    if (0..WIDTH as i32).contains(&px) && (0..HEIGHT as i32).contains(&py) {
                        pixels[py as usize * WIDTH + px as usize] = color;
                    }
                }
            }
        }
    }
}

fn write_ppm(path: &str, pixels: &[u32]) -> io::Result<()> {
    let mut file = io::BufWriter::new(std::fs::File::create(path)?);
    write!(file, "P6\n{WIDTH} {HEIGHT}\n255\n")?;
    let rgb: Vec<u8> = pixels
        .iter()
        .flat_map(|&pixel| [(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8])
        .collect();
    file.write_all(&rgb)
}

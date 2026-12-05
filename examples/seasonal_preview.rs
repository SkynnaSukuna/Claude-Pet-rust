//! Render seasonal scenes without opening a desktop window.
//! `cargo run --example seasonal_preview -- target/seasonal-preview`
use clawdpet::brain::{Bounds, Brain, Senses};
use clawdpet::seasonal::{Canvas as PixelCanvas, Input, PetAction, Scene};
#[cfg(not(windows))]
use clawdpet::seasons::ParticleKind;
use clawdpet::seasons::{Season, Weather};
use clawdpet::sprites::{self, Canvas};
use std::io::Write;

fn main() -> std::io::Result<()> {
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/seasonal-preview".into());
    std::fs::create_dir_all(&output)?;
    let (width, height, floor) = (1100_usize, 700_usize, 650.0_f32);
    for season in [
        Season::Winter,
        Season::Spring,
        Season::Summer,
        Season::Autumn,
    ] {
        let mut scene = Scene::new(42);
        scene.set_season(season);
        scene.field.resize(width as f32, floor);
        for x in (0..width).step_by(18) {
            scene.field.deposit(x as f32, 45.0);
        }
        if season == Season::Winter {
            scene.restore_rewards([1; 4]);
        }
        let mut weather = Weather::new(29);
        weather.set_season(season);
        let mut brain = Brain::new(
            Bounds {
                left: 0.0,
                right: width as f32,
                top: 0.0,
                floor,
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
        let mut snapshot = Vec::new();
        let mut interesting = false;
        let mut tail = 0;
        let mut final_time = 0.0;
        for tick in 0..8500 {
            let dt = 0.02;
            if season == Season::Winter {
                brain.set_snow_profile(scene.field.profile(0.0, floor));
            }
            brain.tick(dt, &senses);
            weather.tick_with_field(dt, width as u32, floor as u32, &[], &scene.field);
            for landing in weather.landing_amounts() {
                scene.field.deposit(landing.x, landing.amount);
            }
            let pet = brain.seasonal_pet();
            let request = scene.tick(
                dt,
                Input {
                    width: width as f32,
                    height: height as f32,
                    floor,
                    pointer: None,
                    pet: Some(pet),
                },
            );
            if tick > 1700
                && request.is_some_and(|r| match season {
                    Season::Winter => r.action == PetAction::Build,
                    Season::Autumn => r.action == PetAction::Cheer,
                    _ => {
                        matches!(r.action, PetAction::Swing | PetAction::Slide)
                            && pet.y < floor - 16.0
                    }
                })
                && !interesting
            {
                interesting = true;
                tail = if season == Season::Autumn { 8 } else { 20 };
            }
            if season == Season::Winter {
                brain.set_snow_profile(scene.field.profile(0.0, floor));
            }
            brain.request_seasonal(request);
            if interesting {
                tail -= 1;
            }
            if interesting && tail <= 0 || tick == 8499 {
                let background = match season {
                    Season::Winter => 0xff243546,
                    Season::Spring => 0xff26463f,
                    Season::Summer => 0xff194950,
                    _ => 0xff433b36,
                };
                snapshot = vec![background; width * height];
                scene.draw(&mut snapshot, width);
                #[cfg(windows)]
                clawdpet::win::weather::draw_weather(&mut snapshot, width, &weather);
                #[cfg(not(windows))]
                {
                    let mut art = PixelCanvas {
                        pixels: &mut snapshot,
                        stride: width,
                    };
                    for p in weather.particles() {
                        match p.kind {
                            ParticleKind::Snowflake => {
                                art.rect(p.x, p.y, p.size.round(), p.size.round(), 0xffffffff)
                            }
                            _ => art.leaf(
                                p.x,
                                p.y,
                                p.size,
                                p.angle,
                                match p.kind {
                                    ParticleKind::AutumnLeaf => 0xffffda54,
                                    ParticleKind::Petal => 0xffffa6cd,
                                    ParticleKind::Fluff => 0xfff6ffde,
                                    _ => 0xff7cde6a,
                                },
                            ),
                        }
                    }
                }
                let mut pet_canvas = Canvas::new();
                sprites::compose(brain.view(), &mut pet_canvas);
                let (px, py) = brain.position();
                let left = px.round() as i32 - sprites::PAD_X as i32 * 4;
                let top = py.round() as i32 - sprites::PAD_TOP as i32 * 4;
                let mut art = PixelCanvas {
                    pixels: &mut snapshot,
                    stride: width,
                };
                for (row, cells) in pet_canvas.cells.iter().enumerate() {
                    for (col, &cell) in cells.iter().enumerate() {
                        if cell == 0 {
                            continue;
                        }
                        let [r, g, b, a] = sprites::rgba(cell);
                        let color = u32::from_be_bytes([a, r, g, b]);
                        art.rect(
                            (left + col as i32 * 4) as f32,
                            (top + row as i32 * 4) as f32,
                            4.0,
                            4.0,
                            color,
                        );
                    }
                }
                final_time = tick as f32 * dt;
                break;
            }
        }
        let path = format!("{output}/{}.ppm", season.key());
        let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
        writeln!(file, "P6\n{width} {height}\n255")?;
        for pixel in snapshot {
            file.write_all(&[(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8])?;
        }
        println!("{}: {:.1}s -> {}", season.key(), final_time, path);
    }
    Ok(())
}

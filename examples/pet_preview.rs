//! Render the pet and PatPat animation with the application's real renderer.
//! `cargo run --example pet_preview -- target/pet-preview`
//! Output is PPM; PNG/GIF conversion is optional and does not affect the app.
use clawdpet::brain::{Bounds, Brain, Senses};
use clawdpet::shell::paint_pet;
use clawdpet::sprites::{self, Canvas, Pose, View};
use std::io::{self, Write};
use std::path::Path;

const SCALE: usize = 12;
const WIDTH: usize = sprites::CANVAS_W * SCALE;
const HEIGHT: usize = sprites::CANVAS_H * SCALE;

fn save(output: &Path, name: &str, view: &View) -> io::Result<()> {
    let mut canvas = Canvas::new();
    sprites::compose(view, &mut canvas);
    let mut pixels = vec![0; WIDTH * HEIGHT];
    paint_pet(&canvas, view, SCALE, &mut pixels);
    let mut file = io::BufWriter::new(std::fs::File::create(output.join(name))?);
    writeln!(file, "P6\n{WIDTH} {HEIGHT}\n255")?;
    for pixel in pixels {
        // Composite the premultiplied sprite onto the documentation backdrop.
        let remaining = 255 - (pixel >> 24);
        let channel = |shift: u32, background: u32| {
            (((pixel >> shift) & 255) + (background * remaining + 127) / 255) as u8
        };
        file.write_all(&[channel(16, 20), channel(8, 24), channel(0, 36)])?;
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/pet-preview".into());
    let output = Path::new(&output);
    std::fs::create_dir_all(output)?;
    save(
        output,
        "wave.ppm",
        &View {
            pose: Pose::WaveA,
            ..View::default()
        },
    )?;
    save(
        output,
        "update.ppm",
        &View {
            bubble: sprites::Bubble::Update,
            ..View::default()
        },
    )?;
    let bounds = Bounds {
        left: 0.0,
        right: 1000.0,
        top: 0.0,
        floor: 800.0,
    };
    let senses = Senses {
        hour: 12,
        month: 6,
        day: 10,
        ..Senses::default()
    };
    let mut pet = Brain::new(bounds, SCALE as f32, 133);
    pet.tick(0.02, &senses);
    pet.start_pat();
    for frame in 0..40 {
        if frame == 28 {
            pet.end_pat();
        }
        pet.tick(0.04, &senses);
        save(output, &format!("pat-{frame:02}.ppm"), pet.view())?;
    }
    let mut pet = Brain::new(bounds, SCALE as f32, 133);
    for _ in 0..40 {
        pet.tick(
            0.02,
            &Senses {
                dsh_working: true,
                ..senses
            },
        );
    }
    save(output, "harness.ppm", pet.view())?;
    println!("Pet previews -> {}", output.display());
    Ok(())
}

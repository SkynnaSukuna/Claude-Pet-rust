//! Diagnostic frames for window snow shedding and snow-supported objects.
//! `cargo run --example snow_preview -- target/snow-preview`

#[cfg(windows)]
fn main() -> std::io::Result<()> {
    app::run()
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod app {
    use clawdpet::brain::{Bounds, Brain, Senses};
    use clawdpet::christmas::{Scene as ChristmasScene, Screen};
    use clawdpet::seasonal::{Input, Pet, Scene as WinterScene};
    use clawdpet::seasons::{LandingSurface, Season, Weather};
    use clawdpet::shell::{self, Rect};
    use clawdpet::sprites::{self, Canvas};
    use std::io::{self, Write};

    const WIDTH: usize = 960;
    const HEIGHT: usize = 640;
    const FLOOR: f32 = 600.0;
    const DT: f32 = 0.05;
    const SCALE: usize = 4;
    const BACKGROUND: u32 = 0xff142230;

    pub fn run() -> io::Result<()> {
        let output = std::env::args()
            .nth(1)
            .unwrap_or_else(|| "target/snow-preview".to_owned());
        std::fs::create_dir_all(format!("{output}/shed"))?;
        std::fs::create_dir_all(format!("{output}/support"))?;
        shed_window_snow(&output)?;
        snow_supported_scene(&output)?;
        Ok(())
    }

    fn shed_window_snow(output: &str) -> io::Result<()> {
        let mut winter = WinterScene::new(0x51_0f_51);
        winter.set_season(Season::Winter);
        winter.field.resize(WIDTH as f32, FLOOR);
        let mut weather = Weather::new(0x0044_7711);
        weather.set_season(Season::Winter);
        let ledge = LandingSurface {
            key: 0x05a0,
            host_left: 0.0,
            host_top: 0.0,
            left: 64.0,
            right: WIDTH as f32 - 64.0,
            y: 410.0,
        };
        let input = Input {
            width: WIDTH as f32,
            height: HEIGHT as f32,
            floor: FLOOR,
            pointer: None,
            pet: None,
        };

        // Let genuine precipitation build up on the exposed window top.
        let mut elapsed = 0.0;
        for _ in 0..3000 {
            weather.tick_with_field(DT, WIDTH as u32, FLOOR as u32, &[ledge], &winter.field);
            elapsed += DT;
            for landing in weather.landing_amounts() {
                winter.field.deposit(landing.x, landing.amount);
            }
            winter.tick(DT, input);
            if weather
                .window_snow()
                .iter()
                .map(|pile| pile.amount)
                .sum::<f32>()
                >= 280.0
            {
                break;
            }
        }
        let window_mass = weather
            .window_snow()
            .iter()
            .map(|pile| pile.amount)
            .sum::<f32>();
        // Removing the physical support sheds the saved pile as real debris.
        let mut frames = 0usize;
        let mut shed_mass = 0.0_f32;
        let mut peak_fragments = 0;
        let mut peak_airborne_mass = 0.0_f32;
        for frame in 0..40 {
            weather.tick_with_field(DT, WIDTH as u32, FLOOR as u32, &[], &winter.field);
            peak_fragments = peak_fragments.max(weather.debris().len());
            peak_airborne_mass = peak_airborne_mass.max(
                weather
                    .debris()
                    .iter()
                    .map(|debris| debris.amount)
                    .sum::<f32>(),
            );
            for landing in weather.landing_amounts() {
                winter.field.deposit(landing.x, landing.amount);
                shed_mass += landing.amount;
            }
            winter.tick(DT, input);
            write_layered_frame(&format!("{output}/shed/{frame:02}.ppm"), |pixels| {
                winter.draw(pixels, WIDTH);
                clawdpet::win::weather::draw_weather(pixels, WIDTH, &weather);
            })?;
            frames += 1;
        }
        let airborne_mass: f32 = weather.debris().iter().map(|debris| debris.amount).sum();
        println!(
            "window shed: {window_mass:.1} units, peak {peak_fragments} fragments ({peak_airborne_mass:.1} units), {airborne_mass:.1} still airborne, {shed_mass:.1} deposited, {frames} frames after {elapsed:.1}s accumulation"
        );
        Ok(())
    }

    fn snow_supported_scene(output: &str) -> io::Result<()> {
        let mut winter = WinterScene::new(0x5a_0f_70);
        winter.set_season(Season::Winter);
        winter.field.resize(WIDTH as f32, FLOOR);
        winter.field.deposit(470.0, 15_000.0);
        winter.field.deposit(665.0, 17_000.0);
        for _ in 0..24 {
            winter.field.relax_snow(DT);
        }

        let bounds = Rect {
            left: 0,
            top: 0,
            right: WIDTH as i32,
            bottom: HEIGHT as i32,
        };
        let area = Rect {
            bottom: FLOOR as i32,
            ..bounds
        };
        let mut decorations = ChristmasScene::new_with_kinds(
            vec![Screen {
                bounds,
                work_area: area,
                busy: false,
            }],
            2,
            0x70_0b_1e,
            &[sprites::PropKind::ChristmasTree],
        );
        let sleigh = decorations
            .add_decoration(sprites::PropKind::ChristmasSleigh)
            .expect("one small scene has room for a sleigh");
        let initial = decorations.objects().to_vec();
        let profile = winter.field.profile(0.0, FLOOR).unwrap();
        decorations.follow_snow(std::slice::from_ref(&profile));
        for (object, target_x) in initial.iter().zip([305.0_f32, 635.0]) {
            let current = decorations
                .objects()
                .iter()
                .find(|candidate| candidate.id == object.id)
                .copied()
                .unwrap();
            let (object_width, object_height) = sprites::christmas_prop_size(current.kind).unwrap();
            let object_width = object_width as f32 * current.scale as f32;
            let object_height = object_height as f32 * current.scale as f32;
            let left =
                (target_x - object_width * 0.5).clamp(0.0, (WIDTH as f32 - object_width).max(0.0));
            let bottom = profile
                .surface_at(left + object_width * 0.5)
                .unwrap_or(FLOOR)
                .max(area.top as f32 + object_height);
            assert!(decorations.begin_drag(current.id, (current.x + 4.0, current.y + 4.0)));
            decorations.drag_to((left + 4.0, bottom - object_height - 90.0 + 4.0));
            decorations.end_drag();
        }
        assert!(decorations
            .objects()
            .iter()
            .any(|object| object.id == sleigh));

        let mut weather = Weather::new(0x20_26);
        weather.set_season(Season::Winter);
        let mut brain = Brain::new(
            Bounds {
                left: 0.0,
                right: WIDTH as f32,
                top: 0.0,
                floor: FLOOR,
            },
            SCALE as f32,
            0x5a_0f_70,
        );
        brain.set_snow_profile(winter.field.profile(0.0, FLOOR));
        let start_x = 490.0;
        let initial_profile = winter.field.profile(0.0, FLOOR).unwrap();
        let pet_bottom = initial_profile
            .surface_at(start_x + SCALE as f32 * sprites::WIDTH as f32 * 0.5)
            .unwrap_or(FLOOR);
        brain.grab();
        brain.drag_to(start_x, brain.position().1);
        brain.drag_to(
            start_x,
            pet_bottom - SCALE as f32 * sprites::HEIGHT as f32 - 90.0,
        );
        brain.release();

        let senses = Senses {
            hour: 12,
            month: 12,
            day: 24,
            ..Senses::default()
        };
        let input = |pet: Pet| Input {
            width: WIDTH as f32,
            height: HEIGHT as f32,
            floor: FLOOR,
            pointer: None,
            pet: Some(Pet {
                available: false,
                ..pet
            }),
        };
        let mut pet_contacts = 0usize;
        let mut decoration_contacts = 0usize;
        for frame in 0..40 {
            let profile = winter.field.profile(0.0, FLOOR).unwrap();
            brain.set_snow_profile(Some(profile));
            brain.tick(DT, &senses);
            weather.tick_with_field(DT, WIDTH as u32, FLOOR as u32, &[], &winter.field);
            for landing in weather.landing_amounts() {
                winter.field.deposit(landing.x, landing.amount);
            }
            winter.tick(DT, input(brain.seasonal_pet()));
            if brain.seasonal_pet().grounded {
                pet_contacts += 1;
            }
            let profile = winter.field.profile(0.0, FLOOR).unwrap();
            decorations.tick_with_snow(DT, &[], std::slice::from_ref(&profile));
            let loads = decorations.take_snow_loads();
            decoration_contacts += loads.len();
            for load in loads {
                winter.field.press(load.x, load.width * 0.34, load.fraction);
            }
            let profile = winter.field.profile(0.0, FLOOR).unwrap();
            brain.set_snow_profile(Some(profile.clone()));
            decorations.follow_snow(std::slice::from_ref(&profile));

            write_layered_frame(&format!("{output}/support/{frame:02}.ppm"), |pixels| {
                winter.draw(pixels, WIDTH);
                draw_christmas_objects(pixels, WIDTH, decorations.objects());
                clawdpet::win::weather::draw_weather(pixels, WIDTH, &weather);
                draw_pet(pixels, WIDTH, &brain);
            })?;
        }
        let depth = winter
            .field
            .height_at(start_x + SCALE as f32 * sprites::WIDTH as f32 * 0.5);
        println!(
            "snow support: peak {depth:.1}px at pet, pet grounded {pet_contacts}/40 frames, decoration pressure events {decoration_contacts}"
        );
        Ok(())
    }

    fn draw_christmas_objects(
        pixels: &mut [u32],
        stride: usize,
        objects: &[clawdpet::christmas::Decoration],
    ) {
        for object in objects {
            let scale = object.scale.max(1) as usize;
            if object.kind == sprites::PropKind::ChristmasPresents {
                let mut canvas = sprites::ChristmasPresentCanvas::new();
                sprites::compose_christmas_present_styled(
                    object.frame,
                    object.present_style,
                    &mut canvas,
                );
                draw_cells(
                    pixels,
                    stride,
                    &canvas.cells,
                    scale,
                    object.x.round() as i32,
                    object.y.round() as i32,
                );
                continue;
            }
            let mut canvas = sprites::ChristmasCanvas::new();
            match object.kind {
                sprites::PropKind::ChristmasTree => {
                    sprites::compose_christmas_tree(object.frame, object.tree, &mut canvas)
                }
                sprites::PropKind::Snowman => sprites::compose_melting_snowman(
                    object.frame,
                    object.snowman_melt_stage(),
                    &mut canvas,
                ),
                _ => sprites::compose_christmas_prop(object.kind, object.frame, &mut canvas),
            }
            draw_cells(
                pixels,
                stride,
                &canvas.cells,
                scale,
                object.x.round() as i32,
                object.y.round() as i32,
            );
        }
    }

    fn draw_pet(pixels: &mut [u32], stride: usize, brain: &Brain) {
        let mut canvas = Canvas::new();
        sprites::compose(brain.view(), &mut canvas);
        let (x, y) = brain.position();
        let left = x.round() as i32 - sprites::PAD_X as i32 * SCALE as i32;
        let top = y.round() as i32 - sprites::PAD_TOP as i32 * SCALE as i32;
        draw_cells(pixels, stride, &canvas.cells, SCALE, left, top);
    }

    fn draw_cells<const W: usize, const H: usize>(
        pixels: &mut [u32],
        stride: usize,
        cells: &[[u8; W]; H],
        scale: usize,
        left: i32,
        top: i32,
    ) {
        let height = pixels.len() / stride.max(1);
        for (row, cells) in cells.iter().enumerate() {
            for (column, &cell) in cells.iter().enumerate() {
                if cell == 0 {
                    continue;
                }
                let source = shell::pixel(sprites::rgba(cell));
                for dy in 0..scale {
                    let y = top + (row * scale + dy) as i32;
                    if y < 0 || y as usize >= height {
                        continue;
                    }
                    for dx in 0..scale {
                        let x = left + (column * scale + dx) as i32;
                        if x < 0 || x as usize >= stride {
                            continue;
                        }
                        let index = y as usize * stride + x as usize;
                        pixels[index] = over(pixels[index], source);
                    }
                }
            }
        }
    }

    /// Source RGB is premultiplied by `shell::pixel`, as for a layered Win32 DIB.
    fn over(destination: u32, source: u32) -> u32 {
        let alpha = source >> 24;
        let inverse = 255 - alpha;
        let blend = |shift: u32| {
            ((source >> shift) & 0xff) + (((destination >> shift) & 0xff) * inverse + 127) / 255
        };
        let output_alpha = alpha + ((destination >> 24) * inverse + 127) / 255;
        output_alpha << 24 | blend(16).min(255) << 16 | blend(8).min(255) << 8 | blend(0).min(255)
    }

    fn write_layered_frame(path: &str, draw: impl FnOnce(&mut [u32])) -> io::Result<()> {
        let mut pixels = vec![0; WIDTH * HEIGHT];
        draw(&mut pixels);
        let mut file = io::BufWriter::new(std::fs::File::create(path)?);
        writeln!(file, "P6\n{WIDTH} {HEIGHT}\n255")?;
        let mut rgb = [0_u8; 3];
        for pixel in pixels {
            let pixel = over(BACKGROUND, pixel);
            rgb.copy_from_slice(&[(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8]);
            file.write_all(&rgb)?;
        }
        Ok(())
    }
}

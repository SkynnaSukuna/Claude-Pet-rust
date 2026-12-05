//! Shared pixel rendering for detached seasonal material.

use crate::seasons::{Particle, ParticleKind};

/// Render detached material as many separated pixel grains. Each 6x6 cell
/// contains at most twelve occupied pixels, so the cloud keeps the same visible
/// area (six pixels per Field unit) without looking like a solid airborne hill.
/// The clipped tile traversal is bounded by the viewport, even for huge loads.
pub(crate) fn draw_loose_material(
    pixels: &mut [u32],
    stride: usize,
    particle: &Particle,
    amount: f32,
) {
    let height = pixels.len().checked_div(stride).unwrap_or(0);
    if height == 0
        || ![particle.x, particle.y, particle.angle, amount]
            .iter()
            .all(|value| value.is_finite())
        || amount <= 0.0
    {
        return;
    }
    const CELL: i32 = 6;
    const GRAIN: [(i32, i32); 12] = [
        (1, 0),
        (2, 0),
        (0, 1),
        (1, 1),
        (2, 1),
        (3, 1),
        (0, 2),
        (1, 2),
        (2, 2),
        (3, 2),
        (1, 3),
        (2, 3),
    ];
    let area = (f64::from(amount) * f64::from(super::MATERIAL_CELL_WIDTH))
        .round()
        .max(1.0);
    let grains = (area / GRAIN.len() as f64).ceil();
    let columns = (grains * 1.65).sqrt().ceil().min(grains).max(1.0);
    let rows = (grains / columns).ceil();
    let origin_x = (f64::from(particle.x) - columns * f64::from(CELL) * 0.5).round();
    let origin_y = (f64::from(particle.y) - rows * f64::from(CELL) * 0.5).round();
    let left = origin_x.max(0.0).min(stride as f64) as i32;
    let right = (origin_x + columns * f64::from(CELL))
        .max(0.0)
        .min(stride as f64) as i32;
    let top = origin_y.max(0.0).min(height as f64) as i32;
    let bottom = (origin_y + rows * f64::from(CELL))
        .max(0.0)
        .min(height as f64) as i32;
    if left >= right || top >= bottom {
        return;
    }
    let first_x = left - (f64::from(left) - origin_x).rem_euclid(f64::from(CELL)) as i32;
    let first_y = top - (f64::from(top) - origin_y).rem_euclid(f64::from(CELL)) as i32;
    let rotation = ((particle.angle / std::f32::consts::FRAC_PI_2).round() as i32).rem_euclid(4);
    let seed = particle.size.to_bits() ^ particle.spin.to_bits().rotate_left(13);
    for cell_y in (first_y..bottom).step_by(CELL as usize) {
        let row = ((f64::from(cell_y) - origin_y) / f64::from(CELL)).round();
        if row < 0.0 || row >= rows {
            continue;
        }
        for cell_x in (first_x..right).step_by(CELL as usize) {
            let column = ((f64::from(cell_x) - origin_x) / f64::from(CELL)).round();
            if column < 0.0 || column >= columns {
                continue;
            }
            let slot = row * columns + column;
            let count = (area - slot * GRAIN.len() as f64).clamp(0.0, GRAIN.len() as f64) as usize;
            if count == 0 {
                continue;
            }
            let hash = (column as u64)
                .wrapping_mul(0x9e37_79b9)
                .wrapping_add((row as u64).wrapping_mul(0x85eb_ca6b))
                ^ u64::from(seed);
            let dx = ((hash >> 8) % 3) as i32;
            let dy = ((hash >> 16) % 3) as i32;
            let turn = (rotation + (hash % 4) as i32).rem_euclid(4);
            for &(x, y) in &GRAIN[..count] {
                let (x, y) = match turn {
                    1 => (3 - y, x),
                    2 => (3 - x, 3 - y),
                    3 => (y, 3 - x),
                    _ => (x, y),
                };
                let x = cell_x + dx + x;
                let y = cell_y + dy + y;
                if x >= 0 && y >= 0 && (x as usize) < stride && (y as usize) < height {
                    pixels[y as usize * stride + x as usize] =
                        material_color(particle.kind, x, y, particle.phase);
                }
            }
        }
    }
}

/// Packed leaf veins and petal/fluff highlights stay inside their material's
/// footprint, rather than adding decoration which would inflate its volume.
pub(crate) fn material_color(kind: ParticleKind, x: i32, y: i32, phase: f32) -> u32 {
    let palette = match kind {
        ParticleKind::Snowflake => [0xffeef9ff, 0xffffffff, 0xffbddae8],
        ParticleKind::AutumnLeaf => [0xffedb531, 0xffffdf57, 0xffc59025],
        ParticleKind::SummerLeaf | ParticleKind::SpringLeaf => [0xff4f974c, 0xffa8cf71, 0xff367e41],
        ParticleKind::Petal => [0xffef9fbe, 0xffffebf3, 0xffffb3d9],
        ParticleKind::Fluff => [0xffffffee, 0xfff9dbee, 0xffe6ebcb],
    };
    let pattern = (x.div_euclid(3) + y.div_euclid(3) + i32::from(phase.sin() > 0.0)).rem_euclid(7);
    palette[if pattern == 0 {
        2
    } else {
        usize::from(pattern <= 2)
    }]
}

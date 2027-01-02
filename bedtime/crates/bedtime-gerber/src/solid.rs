//! Extrude the final coverage boundary, including routed voids and drills.
use super::physical::Film;
use bedtime_ui::egui::{Color32, ColorImage, Vec2, vec2};

pub struct Wall {
    pub a: Vec2,
    pub b: Vec2,
    pub normal: Vec2,
    pub color: Color32,
}

// Scan both axes and coalesce consecutive edges. A rectangular board costs
// four quads regardless of texture resolution. Limit hostile noisy outlines.
pub fn walls(image: &ColorImage, plated: &[&Film], finish: [u8; 3]) -> Option<Vec<Wall>> {
    let [w, h] = image.size;
    let mut out = vec![];
    for vertical in [false, true] {
        let (across, along, step, stride, normal) = if vertical {
            (w, h, 1, w, Vec2::X)
        } else {
            (h, w, w, 1, Vec2::Y)
        };
        let point = |i: usize, j: usize| {
            if vertical {
                vec2(i as f32, j as f32)
            } else {
                vec2(j as f32, i as f32)
            }
        };
        for i in 0..=across {
            let mut run = None;
            for j in 0..=along {
                let index = i * step + j * stride;
                let edge = if j == along {
                    None
                } else {
                    let before = i > 0 && image.pixels[index - step].a() >= 128;
                    let after = i < across && image.pixels[index].a() >= 128;
                    if before == after {
                        None
                    } else {
                        let void = if i == 0 || i == across {
                            None
                        } else if before {
                            Some(index)
                        } else {
                            Some(index - step)
                        };
                        let metal = void.is_some_and(|v| plated.iter().any(|f| f.alpha[v] >= 128));
                        Some((before, metal))
                    }
                };
                if run.map(|(_, e)| e) == edge {
                    continue;
                }
                if let Some((start, (positive, metal))) = run {
                    if out.len() >= 100_000 {
                        return None;
                    }
                    let [r, g, b] = if metal { finish } else { [174, 140, 82] };
                    out.push(Wall {
                        a: point(i, start),
                        b: point(i, j),
                        normal: if positive { normal } else { -normal },
                        color: Color32::from_rgb(r, g, b),
                    });
                }
                run = edge.map(|e| (j, e));
            }
        }
    }
    Some(out)
}

#[test]
fn coalesces_outer_edges_and_lines_only_plated_voids() {
    let mut image = ColorImage::filled([8, 6], Color32::WHITE);
    let mut alpha = vec![0; 48];
    alpha[18] = 255;
    let film = Film {
        kind: super::Kind::Drill,
        bottom: false,
        alpha: alpha.into(),
        plated: true,
    };
    let metal = Color32::from_rgb(240, 180, 30);
    for i in [18, 21] {
        image.pixels[i] = Color32::TRANSPARENT;
    }
    let walls = walls(&image, &[&film], [240, 180, 30]).unwrap();
    assert_eq!(walls.len(), 12);
    assert_eq!(walls.iter().filter(|w| w.color == metal).count(), 4);
}

use crate::plot::{self, Plot};
use bedtime_ui::egui::Color32;
use std::{fs, path::Path};
use tiny_skia::{BlendMode, FillRule, LineCap, LineJoin, Paint, Pixmap, Rect, Stroke, Transform};

pub const EXTENSIONS: &[&str] = &[
    "gbr", "ger", "pho", "gtl", "gbl", "gts", "gbs", "gto", "gbo", "gtp", "gbp", "gko", "gm1",
    "drl", "xln",
];
const SUFFIXES: &[&str] = &[
    "f_cu",
    "b_cu",
    "f_mask",
    "b_mask",
    "f_silks",
    "b_silks",
    "f_silkscreen",
    "b_silkscreen",
    "f_paste",
    "b_paste",
    "edge_cuts",
    "f_fab",
    "b_fab",
    "f_crtyd",
    "b_crtyd",
];

// Only strip known export suffixes: e.g. board-v2 must not join board-v1.
fn identify(path: &Path) -> Option<(String, String)> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    let stem = path.file_stem()?.to_str()?.to_lowercase();
    if matches!(ext.as_str(), "drl" | "xln") {
        let base = stem
            .strip_suffix("-npth")
            .or_else(|| stem.strip_suffix("-pth"))
            .unwrap_or(&stem);
        return Some((base.into(), ext));
    }
    if let Some((base, suffix)) = stem.rsplit_once('-')
        && (SUFFIXES.contains(&suffix)
            || suffix
                .strip_prefix("in")
                .and_then(|s| s.strip_suffix("_cu"))
                .is_some_and(|n| n.parse::<u8>().is_ok()))
    {
        return Some((base.into(), suffix.into()));
    }
    Some((stem, ext))
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, PartialOrd, Ord)]
pub enum Kind {
    Back,
    Inner,
    Front,
    Mask,
    Paste,
    Silk,
    Unknown,
    Outline,
    Drill,
}
fn kind(suffix: &str, function: &str) -> Kind {
    let f = function.to_lowercase();
    match f.split(',').next().unwrap_or("") {
        "copper" if f.contains(",top") => Kind::Front,
        "copper" if f.contains(",bot") => Kind::Back,
        "copper" => Kind::Inner,
        "soldermask" => Kind::Mask,
        "paste" => Kind::Paste,
        "legend" => Kind::Silk,
        "profile" => Kind::Outline,
        _ => match suffix {
            "gtl" | "f_cu" => Kind::Front,
            "gbl" | "b_cu" => Kind::Back,
            "gts" | "gbs" | "f_mask" | "b_mask" => Kind::Mask,
            "gtp" | "gbp" | "f_paste" | "b_paste" => Kind::Paste,
            "gto" | "gbo" | "f_silks" | "b_silks" | "f_silkscreen" | "b_silkscreen" => Kind::Silk,
            "gko" | "gm1" | "edge_cuts" => Kind::Outline,
            s if s.ends_with("_cu") => Kind::Inner,
            _ => Kind::Unknown,
        },
    }
}
// Back coatings go under back copper. X2 L1 is top, so numbered inner
// layers run in descending order when painting from the bottom upwards.
fn stack_key(kind: Kind, suffix: &str, function: &str) -> (u8, std::cmp::Reverse<u32>) {
    let f = function.to_ascii_lowercase();
    let bottom = if f.is_empty() {
        suffix.starts_with("b_") || matches!(suffix, "gbs" | "gbp" | "gbo")
    } else {
        f.split(',').any(|field| matches!(field, "bot" | "bottom"))
    };
    let rank = match kind {
        Kind::Silk if bottom => 0,
        Kind::Paste if bottom => 1,
        Kind::Mask if bottom => 2,
        Kind::Back => 3,
        Kind::Inner => 4,
        Kind::Front => 5,
        Kind::Mask => 6,
        Kind::Paste => 7,
        Kind::Silk => 8,
        Kind::Unknown => 9,
        Kind::Outline => 10,
        Kind::Drill => 11,
    };
    let index = if kind == Kind::Inner {
        f.split(',')
            .nth(1)
            .and_then(|s| s.strip_prefix('l'))
            .or_else(|| suffix.strip_prefix("in")?.strip_suffix("_cu"))
            .and_then(|s| s.parse().ok())
            .unwrap_or_default()
    } else {
        0
    };
    (rank, std::cmp::Reverse(index))
}

#[derive(Default)]
pub struct Board {
    pub warnings: Vec<String>,
    pub layers: Vec<Layer>,
    pub size: [usize; 2],
    pub mm: [f32; 2],
    pub mm_to_texture: Transform,
}
pub struct Layer {
    pub name: String,
    pub kind: Kind,
    pub film: Option<crate::physical::Film>,
    pub pixels: Vec<Color32>,
    pub tools: Vec<String>,
    pub centers: Vec<[f32; 2]>,
}

pub fn load(path: &Path, source: &str, max_side: usize) -> Board {
    let mut board = Board::default();
    let mut plots = Vec::new();
    let mut bounds: Option<Rect> = None;
    let mut total = 0;
    let mut add = |file: &Path, src: &str, board: &mut Board| {
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let suffix = identify(file).unwrap_or_default().1;
        let drill = matches!(suffix.as_str(), "drl" | "xln");
        let result = if drill {
            crate::drill::parse(src)
        } else {
            plot::parse(src)
        };
        match result {
            Err(e) => board.warnings.push(format!("{name}: {e}")),
            Ok(plot) => {
                total += plot.marks.len();
                if total > 500_000 {
                    board.warnings.push(format!("{name}: board too complex"));
                    return;
                }
                for m in &plot.marks {
                    let r = m.bounds();
                    bounds = Some(bounds.and_then(|b| b.join(&r)).unwrap_or(r));
                }
                board
                    .warnings
                    .extend(plot.warnings.iter().map(|w| format!("{name}: {w}")));
                let kind = if drill {
                    Kind::Drill
                } else {
                    kind(&suffix, &plot.function)
                };
                let key = stack_key(kind, &suffix, &plot.function);
                plots.push((key, kind, name, plot));
            }
        }
    };
    add(path, source, &mut board);
    if let Some((base, _)) = identify(path)
        && !base.is_empty()
        && let Some(parent) = path.parent()
        && let Ok(dir) = fs::read_dir(parent)
    {
        let mut siblings: Vec<_> = dir
            .flatten()
            .filter(|e| {
                e.path() != path
                    && identify(&e.path()).is_some_and(|(b, _)| b == base)
                    && e.file_type().is_ok_and(|t| t.is_file())
            })
            .take(32)
            .collect();
        siblings.sort_by_key(|e| e.file_name());
        if siblings.len() == 32 {
            board
                .warnings
                .push("Only the first 32 layers are shown".into());
        }
        let mut bytes = source.len() as u64;
        for e in siblings.into_iter().take(31) {
            bytes = bytes.saturating_add(e.metadata().map(|m| m.len()).unwrap_or_default());
            if bytes > 64 << 20 {
                board
                    .warnings
                    .push("Board exceeds 64 MiB; remaining layers skipped".into());
                break;
            }
            match fs::read_to_string(e.path()) {
                Ok(src) => add(&e.path(), &src, &mut board),
                Err(err) => board
                    .warnings
                    .push(format!("{}: {err}", e.path().display())),
            }
        }
    }
    let Some(bounds) = bounds else {
        return board;
    };
    let w = bounds.width();
    let h = bounds.height();
    if w <= 0. || h <= 0. {
        board.warnings.push("Empty bounds".into());
        return board;
    }
    // One shared board transform, including negative Gerber coordinates. Budget
    // ~24M texels across all layers, independent of the number of visible ones.
    let scale = (24000000. / plots.len() as f32)
        .sqrt()
        .min(3072.)
        .min(max_side.saturating_sub(3) as f32)
        / w.max(h);
    board.mm = [w, h];
    board.size = [
        (w * scale).ceil() as usize + 2,
        (h * scale).ceil() as usize + 2,
    ];
    let tx = Transform::from_row(
        scale,
        0.,
        0.,
        -scale,
        1. - bounds.left() * scale,
        1. + bounds.bottom() * scale,
    );
    board.mm_to_texture = tx;
    plots.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
    for (key, kind, name, mut plot) in plots {
        let tools = plot
            .drill_counts
            .iter()
            .map(|(&um, &(hits, slots))| {
                let mut label = format!("Ø {:.3} mm · {hits} hits", um as f32 / 1000.);
                if slots > 0 {
                    label.push_str(&format!(" · {slots} slot segments"));
                }
                label
            })
            .collect();
        let centers = std::mem::take(&mut plot.drill_centers);
        let profile = if kind == Kind::Outline {
            crate::physical::profile(&plot, board.size, tx)
        } else {
            None
        };
        let pixels = raster(plot, board.size, tx);
        let alpha = match kind {
            Kind::Outline => profile,
            Kind::Front | Kind::Back | Kind::Mask | Kind::Silk | Kind::Drill => {
                Some(pixels.iter().map(|p| p.a()).collect())
            }
            _ => None,
        };
        let film = alpha.map(|alpha| crate::physical::Film {
            kind,
            plated: kind == Kind::Drill
                && Path::new(&name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|stem| stem.to_ascii_lowercase().ends_with("-pth")),
            bottom: key.0 < 4,
            alpha: alpha.into(),
        });
        board.layers.push(Layer {
            film,
            name,
            kind,
            pixels,
            tools,
            centers,
        });
    }
    board
}
fn raster(plot: Plot, [w, h]: [usize; 2], tx: Transform) -> Vec<Color32> {
    let mut pixels = Pixmap::new(w as u32, h as u32).unwrap();
    for mark in plot.marks {
        let mut paint = Paint::default();
        if mark.clear {
            paint.blend_mode = BlendMode::Clear;
        }
        if mark.stroke > 0. {
            let pen = Stroke {
                width: mark.stroke,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            pixels.stroke_path(&mark.path, &paint, &pen, tx, None);
        } else {
            pixels.fill_path(&mark.path, &paint, FillRule::EvenOdd, tx, None);
        }
    }
    pixels
        .pixels()
        .iter()
        .map(|p| Color32::from_white_alpha(p.alpha()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_orders_outer_coatings_and_inner_copper() {
        let keys = [
            stack_key(Kind::Silk, "gbo", ""),
            stack_key(Kind::Mask, "b_mask", ""),
            stack_key(Kind::Back, "gbl", ""),
            stack_key(Kind::Inner, "", "Copper,L10,Inr"),
            stack_key(Kind::Inner, "in2_cu", ""),
            stack_key(Kind::Front, "gtl", ""),
            stack_key(Kind::Mask, "", "Soldermask,Top"),
        ];
        assert!(keys.windows(2).all(|p| p[0] < p[1]));
    }

    #[test]
    fn matches_only_known_siblings() {
        let base = |name: &str| identify(Path::new(name)).map(|p| p.0);
        assert_eq!(base("rev-a-F_Cu.gbr"), base("rev-a.GBL"));
        assert_eq!(base("rev-a-In2_Cu.gbr"), base("rev-a-Edge_Cuts.gbr"));
        assert_ne!(base("rev-a.gtl"), base("rev-b.gtl"));
        assert_ne!(base("rev-a.gtl"), base("rev-a-backup.gbr"));
        assert_eq!(base("rev-a.txt"), None);
    }

    #[test]
    fn demo_aligns_layers_and_keeps_clear_flashes_local() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/fixtures/gerber/demo-F_Cu.gbr");
        let b = load(&file, &fs::read_to_string(&file).unwrap(), 2048);
        assert!(b.size[0] <= 2048);
        assert!(b.warnings.is_empty(), "{:?}", b.warnings);
        assert_eq!(
            b.layers.iter().map(|l| l.kind).collect::<Vec<_>>(),
            [
                Kind::Mask,
                Kind::Back,
                Kind::Front,
                Kind::Mask,
                Kind::Silk,
                Kind::Outline,
                Kind::Drill
            ]
        );
        assert!((b.mm[0] - 40.15).abs() < 0.01 && (b.mm[1] - 24.15).abs() < 0.01);
        let sample = |layer: usize, x: f32, y: f32| {
            let scale = (b.size[0] - 2) as f32 / b.mm[0];
            let col = 1 + ((x + 0.075) * scale) as usize;
            let row = 1 + ((24.075 - y) * scale) as usize;
            b.layers[layer].pixels[row * b.size[0] + col].a()
        };
        assert_eq!(sample(6, 4., 18.), 255);
        assert_eq!(sample(6, 4.8, 18.), 0);
        assert_eq!(sample(2, 4., 18.), 0);
        assert_eq!(sample(1, 4., 18.), 255);
        assert_eq!(sample(2, 4.8, 18.), 255);
        assert_eq!(sample(4, 18.7, 17.), 255);
    }

    #[test]
    fn normalizes_inch_coordinates_and_regions() {
        let plot = plot::parse(
            "%FSLAX24Y24*%%MOIN*%G36*X-10000Y0D02*X0D01*Y5000D01*X-10000Y0D01*G37*M02*",
        )
        .unwrap();
        let bounds = plot.marks[0].bounds();
        assert_eq!(bounds.left(), -25.4);
        assert_eq!(bounds.height(), 12.7);
    }

    #[test]
    fn unsupported_geometry_is_not_silent() {
        assert!(plot::parse("%FSTAX24Y24*%").is_err());
        let p =
            plot::parse("%FSLAX24Y24*%%MOMM*%%ADD10C,1*%%ADD11Macro,2*%D10*X0Y0D03*D11*X1Y1D03*")
                .unwrap();
        assert!(!p.warnings.is_empty());
        assert_eq!(p.marks.len(), 1);
    }
}

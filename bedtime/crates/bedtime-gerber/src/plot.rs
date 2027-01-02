//! RS-274X subset. Coordinates and stroke widths are normalized to mm.
use std::collections::HashMap;
use tiny_skia::{Path, PathBuilder, Rect};

type Result<T> = std::result::Result<T, String>;
#[derive(Default)]
pub struct Plot {
    pub function: String,
    pub marks: Vec<Mark>,
    pub warnings: Vec<String>,
    pub drill_centers: Vec<[f32; 2]>,
    pub drill_counts: std::collections::BTreeMap<u32, (usize, usize)>, // diameter (µm) → hits, slot segments
}
pub struct Mark {
    pub path: Path,
    pub stroke: f32,
    pub clear: bool,
}
impl Mark {
    pub fn bounds(&self) -> Rect {
        let r = self.stroke / 2.;
        self.path
            .bounds()
            .outset(r, r)
            .unwrap_or(self.path.bounds())
    }
}

#[derive(Clone, Copy)]
enum Tool {
    Circle(f32),
    Rect(f32, f32),
    Oval(f32, f32),
}
impl Tool {
    fn flash(self, x: f32, y: f32) -> Option<(Path, f32)> {
        let mut b = PathBuilder::new();
        let width = match self {
            Self::Circle(d) => {
                b.push_circle(x, y, d / 2.);
                0.
            }
            Self::Rect(w, h) => {
                b.push_rect(Rect::from_xywh(x - w / 2., y - h / 2., w, h)?);
                0.
            }
            Self::Oval(w, h) if w == h => {
                b.push_circle(x, y, w / 2.);
                0.
            }
            Self::Oval(w, h) => {
                let dx = (w - h).max(0.) / 2.;
                let dy = (h - w).max(0.) / 2.;
                b.move_to(x - dx, y - dy);
                b.line_to(x + dx, y + dy);
                w.min(h)
            }
        };
        Some((b.finish()?, width))
    }
}
fn number(s: &str) -> Result<f32> {
    s.parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && v.abs() < 1e14)
        .ok_or_else(|| "Invalid number".into())
}
fn integer(s: &str) -> Result<u32> {
    s.parse().map_err(|_| "Invalid command number".into())
}
fn warn(plot: &mut Plot, message: &str) {
    if !plot.warnings.iter().any(|s| s == message) {
        plot.warnings.push(message.into());
    }
}

pub fn parse(text: &str) -> Result<Plot> {
    let mut plot = Plot::default();
    let mut tools = HashMap::new();
    let (mut tool, mut op, mut mode) = (0, 2, 1);
    let mut unit = 25.4;
    let mut decimal = None;
    let (mut x, mut y) = (0., 0.);
    let mut clear = false;
    let mut region: Option<PathBuilder> = None;
    let mut budget = 2_000_000usize;
    for (index, block) in text.split('%').enumerate() {
        let block = block.trim();
        if index % 2 == 1 && block.starts_with("AM") {
            continue;
        }
        for raw in block.split('*') {
            let s = raw.trim();
            if s.is_empty() || s.starts_with("G04") || s.starts_with("G4 ") {
                continue;
            }
            if s.len() > 4096 || !s.is_ascii() {
                return Err("Invalid Gerber command".into());
            }
            if let Some(fs) = s.strip_prefix("FSLAX") {
                let (a, b) = fs.split_once('Y').ok_or("Missing Y format")?;
                if a != b || a.len() != 2 || !a.bytes().all(|c| c.is_ascii_digit()) {
                    return Err("Unsupported coordinate format".into());
                }
                decimal = Some(10f32.powi((a.as_bytes()[1] - b'0') as i32));
                continue;
            }
            if let Some(f) = s.strip_prefix("TF.FileFunction,") {
                plot.function = f.into();
                continue;
            }
            if let Some(ad) = s.strip_prefix("ADD") {
                let n = ad.bytes().take_while(u8::is_ascii_digit).count();
                let id = integer(&ad[..n])?;
                let (shape, args) = ad[n..].split_once(',').unwrap_or(("", ""));
                let dims: Vec<_> = args
                    .split('X')
                    .filter(|v| !v.is_empty())
                    .map(|v| number(v).map(|v| v * unit))
                    .collect::<Result<_>>()?;
                let aperture = match (shape, dims.as_slice()) {
                    ("C", [d]) if *d > 0. => Tool::Circle(*d),
                    ("R", [w, h]) if *w > 0. && *h > 0. => Tool::Rect(*w, *h),
                    ("O", [w, h]) if *w > 0. && *h > 0. => Tool::Oval(*w, *h),
                    _ => {
                        warn(
                            &mut plot,
                            "Unsupported apertures omitted (macros, holes or polygons)",
                        );
                        continue;
                    }
                };
                tools.insert(id, aperture);
                continue;
            }
            match s {
                "MOMM" | "G71" => {
                    unit = 1.;
                    continue;
                }
                "MOIN" | "G70" => {
                    unit = 25.4;
                    continue;
                }
                "LPD" => {
                    clear = false;
                    continue;
                }
                "LPC" => {
                    clear = true;
                    continue;
                }
                "M02" | "M2" | "M00" | "IPPOS" | "LN" | "LMN" | "LR0" | "LS1" => continue,
                _ if ["TF", "TA", "TO", "TD", "LN", "IN"]
                    .iter()
                    .any(|p| s.starts_with(p)) =>
                {
                    continue;
                }
                _ if index % 2 == 1 => return Err(format!("Unsupported parameter: {s:.40}")),
                _ => {}
            }
            let (mut nx, mut ny, mut i, mut j) = (x, y, 0., 0.);
            let mut execute = false;
            let mut rest = s;
            while !rest.is_empty() {
                let key = rest.as_bytes()[0];
                rest = &rest[1..];
                let n = rest
                    .find(|c: char| c.is_ascii_alphabetic())
                    .unwrap_or(rest.len());
                let arg = &rest[..n];
                rest = &rest[n..];
                match key {
                    b'G' => match integer(arg)? {
                        g @ 1..=3 => mode = g,
                        36 => region = Some(PathBuilder::new()),
                        37 => {
                            let path = region
                                .take()
                                .and_then(PathBuilder::finish)
                                .ok_or("Invalid region")?;
                            plot.marks.push(Mark {
                                path,
                                stroke: 0.,
                                clear,
                            });
                        }
                        54 | 75 | 90 => (),
                        g => return Err(format!("Unsupported G{g}")),
                    },
                    b'D' => match integer(arg)? {
                        d @ 1..=3 => {
                            op = d;
                            execute = true;
                        }
                        d if d >= 10 => tool = d,
                        _ => return Err("Invalid D code".into()),
                    },
                    b'X' | b'Y' | b'I' | b'J' => {
                        let value = number(arg)? * unit
                            / if arg.contains('.') {
                                1.
                            } else {
                                decimal.ok_or("Missing FS coordinate format")?
                            };
                        if value.abs() > 1e6 {
                            return Err("Coordinate out of range".into());
                        }
                        match key {
                            b'X' => nx = value,
                            b'Y' => ny = value,
                            b'I' => i = value,
                            _ => j = value,
                        }
                        execute = true;
                    }
                    _ => return Err(format!("Unsupported command: {s:.40}")),
                }
            }
            if !execute {
                continue;
            }
            let (px, py) = (x, y);
            (x, y) = (nx, ny);
            budget = budget.checked_sub(1).ok_or("Plot too complex")?;
            if op == 2 {
                if let Some(r) = &mut region {
                    r.move_to(x, y);
                }
                continue;
            }
            let mut line = PathBuilder::new();
            if op == 1 {
                if region.is_none() {
                    line.move_to(px, py);
                }
                let b = region.as_mut().unwrap_or(&mut line);
                if mode != 1 {
                    let (cx, cy) = (px + i, py + j);
                    let radius = i.hypot(j);
                    let start = (-j).atan2(-i);
                    let delta = (y - cy).atan2(x - cx) - start;
                    let sign = if mode == 2 { -1. } else { 1. };
                    let mut sweep = (sign * delta).rem_euclid(std::f32::consts::TAU);
                    if x == px && y == py {
                        sweep = std::f32::consts::TAU;
                    }
                    let steps = (sweep * (radius / 0.02).sqrt()).ceil().clamp(2., 2048.) as usize;
                    budget = budget.checked_sub(steps).ok_or("Plot too complex")?;
                    for k in 1..steps {
                        let a = start + sign * sweep * k as f32 / steps as f32;
                        b.line_to(cx + radius * a.cos(), cy + radius * a.sin());
                    }
                }
                b.line_to(x, y);
                if region.is_some() {
                    continue;
                }
            }
            let Some(&aperture) = tools.get(&tool) else {
                warn(&mut plot, "Missing or unsupported tools omitted");
                continue;
            };
            let mark = if op == 3 || (x == px && y == py && mode == 1) {
                aperture.flash(x, y)
            } else if let Tool::Circle(d) = aperture {
                line.finish().map(|path| (path, d))
            } else {
                warn(&mut plot, "Non-circular strokes omitted");
                continue;
            };
            if let Some((path, stroke)) = mark {
                plot.marks.push(Mark {
                    path,
                    stroke,
                    clear,
                });
            }
        }
    }
    if region.is_some() {
        return Err("Unclosed region".into());
    }
    if plot.marks.is_empty() {
        return Err(plot
            .warnings
            .first()
            .cloned()
            .unwrap_or_else(|| "No drawable Gerber geometry".into()));
    }
    Ok(plot)
}

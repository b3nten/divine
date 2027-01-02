//! Absolute Excellon drill hits and linear slots in the same mm space as Gerber.
use crate::plot::{Mark, Plot};
use std::collections::HashMap;
use tiny_skia::PathBuilder;

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Default)]
struct Coordinates {
    unit: Option<f32>,
    digits: Option<(usize, usize)>,
    // Excellon LZ *includes* leading zeros, TZ includes trailing zeros.
    leading: Option<bool>,
}

fn number(s: &str) -> Result<f32> {
    s.parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && v.abs() <= 1e12)
        .ok_or("Invalid drill number")
}

impl Coordinates {
    fn format(&mut self, whole: usize, frac: usize) -> Result<()> {
        if whole == 0
            || frac == 0
            || whole > 6
            || frac > 8
            || self.digits.is_some_and(|old| old != (whole, frac))
        {
            return Err("Invalid or conflicting drill format");
        }
        self.digits = Some((whole, frac));
        Ok(())
    }
    fn value(&self, raw: &str) -> Result<f32> {
        let unit = self.unit.ok_or("Missing drill units")?;
        let mut v = number(raw)?;
        if v == 0. {
            return Ok(0.);
        }
        if !raw.contains('.') {
            let (whole, frac) = self
                .digits
                .ok_or("Fixed-point drill coordinates need FILE_FORMAT or a unit digit pattern")?;
            let n = raw.trim_start_matches(['+', '-']).len();
            let omitted = (whole + frac)
                .checked_sub(n)
                .ok_or("Drill coordinate exceeds declared format")?;
            if omitted > 0
                && self
                    .leading
                    .ok_or("Short drill coordinate without LZ/TZ declaration")?
            {
                v *= 10f32.powi(omitted as i32);
            }
            v /= 10f32.powi(frac as i32);
        }
        let mm = v * unit;
        if mm.abs() > 1e6 {
            return Err("Drill position out of range");
        }
        Ok(mm)
    }
    fn point(&self, mut s: &str, mut pos: [f32; 2]) -> Result<[f32; 2]> {
        while !s.is_empty() {
            let axis = match s.as_bytes()[0] {
                b'X' => 0,
                b'Y' => 1,
                _ => return Err("Expected X or Y"),
            };
            s = &s[1..];
            let end = s.find(['X', 'Y']).unwrap_or(s.len());
            pos[axis] = self.value(&s[..end])?;
            s = &s[end..];
        }
        Ok(pos)
    }
}

#[derive(Default)]
struct Reader {
    coords: Coordinates,
    tools: HashMap<u16, f32>,
    selected: Option<u16>,
    pos: [f32; 2],
    routing: bool,
    down: bool,
    plot: Plot,
}
impl Reader {
    fn mark(&mut self, from: [f32; 2], to: [f32; 2]) -> Result<()> {
        let d = *self
            .selected
            .and_then(|id| self.tools.get(&id))
            .ok_or("Missing drill tool or diameter")?;
        if self.plot.marks.len() >= 500_000 {
            return Err("Too many drill operations");
        }
        let (path, stroke) = if from == to {
            (PathBuilder::from_circle(to[0], to[1], d / 2.), 0.)
        } else {
            let mut line = PathBuilder::new();
            line.move_to(from[0], from[1]);
            line.line_to(to[0], to[1]);
            (line.finish(), d)
        };
        let counts = self
            .plot
            .drill_counts
            .entry((d * 1000.).round() as u32)
            .or_default();
        if from == to {
            counts.0 += 1;
            self.plot.drill_centers.push(to);
        } else {
            counts.1 += 1;
        }
        self.plot.marks.push(Mark {
            path: path.ok_or("Invalid drill geometry")?,
            stroke,
            clear: false,
        });
        self.pos = to;
        Ok(())
    }
    fn line(&mut self, s: &str) -> Result<()> {
        if let Some(fmt) = s.strip_prefix(";FILE_FORMAT=") {
            let (a, b) = fmt.split_once(':').ok_or("Invalid FILE_FORMAT")?;
            return self.coords.format(
                a.parse().map_err(|_| "Invalid FILE_FORMAT")?,
                b.parse().map_err(|_| "Invalid FILE_FORMAT")?,
            );
        }
        let s = s.split(';').next().unwrap_or_default().trim();
        match s {
            "" | "M48" | "%" | "M95" | "G90" | "ICI,OFF" | "FMAT,2" | "VER,1" | "G40" => {
                return Ok(());
            }
            "G91" | "ICI,ON" => return Err("Incremental drills not supported"),
            "G05" => {
                self.routing = false;
                self.down = false;
                return Ok(());
            }
            "M15" => {
                self.down = true;
                return Ok(());
            }
            "M16" | "M17" => {
                self.down = false;
                return Ok(());
            }
            _ => (),
        }
        let mut fields = s.split(',');
        if let Some(units @ ("INCH" | "METRIC" | "M71" | "M72")) = fields.next() {
            self.coords.unit = Some(if matches!(units, "M71" | "METRIC") {
                1.
            } else {
                25.4
            });
            for field in fields {
                match field {
                    "LZ" => self.coords.leading = Some(true),
                    "TZ" => self.coords.leading = Some(false),
                    pattern => {
                        let (a, b) = pattern
                            .split_once('.')
                            .ok_or("Invalid drill digit pattern")?;
                        if !a.bytes().chain(b.bytes()).all(|c| c == b'0') {
                            return Err("Invalid drill digit pattern");
                        }
                        self.coords.format(a.len(), b.len())?;
                    }
                }
            }
            return Ok(());
        }
        if let Some(tool) = s.strip_prefix('T') {
            let n = tool.bytes().take_while(u8::is_ascii_digit).count();
            let id = tool[..n].parse().map_err(|_| "Invalid tool number")?;
            if n == tool.len() {
                self.selected = Some(id);
                return Ok(());
            }
            let (_, dia) = tool[n..].split_once('C').ok_or("Missing drill diameter")?;
            let d = number(dia.split(['F', 'S']).next().unwrap_or_default())?
                * self.coords.unit.ok_or("Missing drill units")?;
            if !(0.0001..=1000.).contains(&d) {
                return Err("Invalid drill diameter");
            }
            self.tools.insert(id, d);
            return Ok(());
        }
        if let Some((a, b)) = s.split_once("G85") {
            if b.is_empty() {
                return Err("Missing slot endpoint");
            }
            let start = self.coords.point(a, self.pos)?;
            return self.mark(start, self.coords.point(b, start)?);
        }
        let s = if let Some(move_to) = s.strip_prefix("G00") {
            self.routing = true;
            self.pos = self.coords.point(move_to, self.pos)?;
            return Ok(());
        } else if let Some(cut) = s.strip_prefix("G01") {
            self.routing = true;
            cut
        } else {
            s
        };
        if !s.starts_with(['X', 'Y']) {
            return Err("Unsupported drill command");
        }
        let end = self.coords.point(s, self.pos)?;
        if self.routing && !self.down {
            self.pos = end;
            return Ok(());
        }
        self.mark(if self.routing { self.pos } else { end }, end)
    }
}

pub fn parse(src: &str) -> std::result::Result<Plot, String> {
    let mut reader = Reader::default();
    for (i, line) in src.lines().enumerate() {
        let s = line.trim();
        if matches!(s, "M30" | "M00") {
            break;
        }
        reader
            .line(s)
            .map_err(|e| format!("line {}: {e} ({s:.35})", i + 1))?;
    }
    if reader.plot.marks.is_empty() {
        return Err("No drill hits or slots".into());
    }
    Ok(reader.plot)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_zero_conventions_match() {
        for (format, x) in [("TZ", "12300"), ("LZ", "0123")] {
            let p = parse(&format!(
                "M48\nMETRIC,{format},000.000\nT01C0.8\n%\nT1\nX-{x}Y000000\nM30"
            ))
            .unwrap();
            assert!((p.marks[0].bounds().left() + 12.7).abs() < 0.001);
        }
    }
    #[test]
    fn inch_slots_and_retracted_travel() {
        let p=parse(";FILE_FORMAT=2:4\nINCH,TZ\nT1C0.1\nT1\nX0Y0G85X10000\nG00X20000\nM15\nG01Y10000\nM16\nG05\nX30000").unwrap();
        assert_eq!(p.marks.len(), 3);
        assert_eq!(p.drill_counts[&2540], (1, 2));
        assert!((p.marks[0].bounds().width() - 27.94).abs() < 0.001);
        assert!((p.marks[1].bounds().height() - 27.94).abs() < 0.001);
        assert_eq!(p.marks[2].stroke, 0.);
    }
    #[test]
    fn reject_ambiguous_or_unknown_geometry() {
        for line in ["X1234Y5678", "G91", "T2\nX1.0Y2.0", "G02X1.Y2."] {
            assert!(parse(&format!("METRIC\nT1C1.0\nT1\nX0.0Y0.0\n{line}")).is_err());
        }
    }
}

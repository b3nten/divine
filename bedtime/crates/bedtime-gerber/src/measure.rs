//! Keep endpoints in file coordinates, never in texture or window pixels.
use bedtime_ui::egui::{self, Color32, Pos2, Rect, Vec2, pos2, vec2};
use tiny_skia::Transform;

pub struct Projection {
    origin: Pos2,
    points_per_mm: Vec2,
}

impl Projection {
    // Reuse the exact raster transform: the mask has a one-pixel border and
    // rounded dimensions, so interpolating from the artwork bounds would drift.
    pub fn new(tx: Transform, dst: Rect, scale: f32, flipped: bool) -> Self {
        let x = if flipped {
            dst.right() - tx.tx * scale
        } else {
            dst.left() + tx.tx * scale
        };
        Self {
            origin: pos2(x, dst.top() + tx.ty * scale),
            points_per_mm: vec2(if flipped { -tx.sx } else { tx.sx }, tx.sy) * scale,
        }
    }
    fn screen(&self, mm: Pos2) -> Pos2 {
        self.origin + mm.to_vec2() * self.points_per_mm
    }
    fn file(&self, screen: Pos2) -> Pos2 {
        ((screen - self.origin) / self.points_per_mm).to_pos2()
    }
    fn nearest(&self, point: Pos2, centers: impl Iterator<Item = [f32; 2]>) -> Option<Pos2> {
        let mut best = None;
        let mut limit = (9. / self.points_per_mm.x).powi(2);
        for [x, y] in centers {
            let p = pos2(x, y);
            let d = point.distance_sq(p);
            if d < limit {
                limit = d;
                best = Some(p);
            }
        }
        best
    }
}

#[derive(Default)]
pub struct Ruler {
    pub enabled: bool,
    start: Option<Pos2>,
    end: Option<Pos2>,
}
impl Ruler {
    pub fn clear(&mut self) {
        self.start = None;
        self.end = None;
    }
    fn click(&mut self, mm: Pos2) {
        if self.start.is_none() || self.end.is_some() {
            self.start = Some(mm);
            self.end = None;
        } else {
            self.end = Some(mm);
        }
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        map: Projection,
        centers: impl Iterator<Item = [f32; 2]>,
        accent: Color32,
        background: Color32,
    ) -> String {
        let mut cursor = response.hover_pos().map(|pos| map.file(pos));
        let mut snapped = false;
        if self.enabled {
            response
                .clone()
                .on_hover_cursor(egui::CursorIcon::Crosshair);
            if response.secondary_clicked() {
                self.clear();
            }
            if let Some(pos) = cursor {
                if !ui.input(|i| i.modifiers.alt)
                    && let Some(center) = map.nearest(pos, centers)
                {
                    cursor = Some(center);
                    snapped = true;
                }
                if response.clicked() {
                    self.click(cursor.unwrap());
                }
            }
        }
        let mut text = match cursor {
            Some(p) => format!(
                "X {:.3}   Y {:.3} mm{}",
                p.x,
                p.y,
                if snapped { " · drill center" } else { "" }
            ),
            None => String::from("X —   Y — mm"),
        };
        if self.enabled {
            let painter = ui.painter_at(response.rect);
            let marker = |p| {
                painter.circle(map.screen(p), 4., background, (2., accent));
            };
            if let Some(a) = self.start {
                if let Some(b) = self.end.or(cursor) {
                    let line = [map.screen(a), map.screen(b)];
                    painter.line_segment(line, (4., background));
                    painter.line_segment(line, (1.5, accent));
                    marker(b);
                    let d = b - a;
                    text.push_str(&format!(
                        "    Distance {:.3}   ΔX {:+.3}   ΔY {:+.3} mm",
                        d.length(),
                        d.x,
                        d.y
                    ));
                } else {
                    text.push_str("    Click endpoint");
                }
                marker(a);
            } else {
                text.push_str("    Click start · Alt for free placement");
            }
            if snapped && let Some(pos) = cursor {
                painter.circle_stroke(map.screen(pos), 7., (1.5, accent));
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_coordinates_survive_flip_pan_and_zoom() {
        let tx = Transform::from_row(10., 0., 0., -10., 51., 201.);
        let dst = Rect::from_min_size(pos2(30., -20.), vec2(804., 404.));
        for flipped in [false, true] {
            let m = Projection::new(tx, dst, 2., flipped);
            let p = pos2(-2., 5.);
            let screen = pos2(if flipped { 772. } else { 92. }, 282.);
            assert_eq!(m.screen(p), screen);
            assert_eq!(m.file(screen), p);
            assert_eq!(
                m.nearest(p, [[0., 5.], [-1.75, 5.], [-2., 5.1]].into_iter()),
                Some(pos2(-2., 5.1))
            );
            assert_eq!(m.nearest(p, [[-2., 5.5]].into_iter()), None);
        }
    }
    #[test]
    fn two_clicks_lock_then_restart() {
        let mut ruler = Ruler::default();
        ruler.click(pos2(4., 18.));
        ruler.click(pos2(36., 18.));
        assert_eq!(ruler.end.unwrap().distance(ruler.start.unwrap()), 32.);
        ruler.click(pos2(2., 3.));
        assert_eq!(ruler.start, Some(pos2(2., 3.)));
        assert_eq!(ruler.end, None);
        ruler.clear();
        assert_eq!(ruler.start, None);
    }
}

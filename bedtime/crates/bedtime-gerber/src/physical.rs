//! A bare-board surface preview, not a fabrication or stackup model.
use crate::{Layer, board::Kind, plot::Plot};
use bedtime_ui::{
    Segmented, Text,
    egui::{self, Color32},
};
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use std::{collections::HashMap, sync::Arc};
use tiny_skia::{FillRule, Mask, PathBuilder, Point, Transform};

// Profile strokes are separate D01 operations, sometimes in reverse order.
// Stitch their centerlines into closed paths; even/odd filling preserves routes
// inside the perimeter. Never implicitly close an open chain across the board.
pub fn profile(plot: &Plot, [w, h]: [usize; 2], tx: Transform) -> Option<Vec<u8>> {
    let key = |p: Point| ((p.x * 1000.).round() as i64, (p.y * 1000.).round() as i64);
    let mut edges = HashMap::<_, Vec<usize>>::new();
    let mut path = PathBuilder::new();
    let mut used = vec![false; plot.marks.len()];
    for (i, m) in plot.marks.iter().enumerate() {
        if m.clear {
            return None;
        }
        if m.stroke == 0. {
            path.push_path(&m.path);
            used[i] = true;
        } else {
            let points = m.path.points();
            for p in [points.first()?, points.last()?] {
                edges.entry(key(*p)).or_default().push(i);
            }
        }
    }
    if edges.values().any(|v| v.len() != 2) {
        return None;
    }
    for i in 0..used.len() {
        if used[i] {
            continue;
        }
        let first = plot.marks[i].path.points()[0];
        path.move_to(first.x, first.y);
        let start = key(first);
        let mut end = start;
        loop {
            let next = *edges.get(&end)?.iter().find(|&&j| !used[j])?;
            used[next] = true;
            let pts = plot.marks[next].path.points();
            if key(pts[0]) == end {
                for p in pts.iter().skip(1) {
                    path.line_to(p.x, p.y);
                }
                end = key(*pts.last()?);
            } else {
                for p in pts.iter().rev().skip(1) {
                    path.line_to(p.x, p.y);
                }
                end = key(pts[0]);
            }
            if end == start {
                path.close();
                break;
            }
        }
    }
    let mut mask = Mask::new(w as u32, h as u32)?;
    mask.fill_path(&path.finish()?, FillRule::EvenOdd, true, tx);
    mask.data().iter().any(|&p| p != 0).then(|| mask.take())
}

#[derive(Clone)]
pub struct Film {
    pub kind: Kind,
    pub plated: bool,
    pub bottom: bool,
    pub alpha: Arc<[u8]>,
}
impl Film {
    pub fn applies(&self, bottom: bool) -> bool {
        matches!(self.kind, Kind::Outline | Kind::Drill) || self.bottom == bottom
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Style {
    mask: usize,
    finish: usize,
}
const NAMES: [&str; 5] = ["Green", "Black", "Blue", "Red", "Purple"];
const COATS: [([u8; 3], [u8; 3]); 5] = [
    ([15, 87, 61], [34, 143, 92]),
    ([27, 30, 36], [57, 62, 70]),
    ([18, 59, 122], [36, 106, 168]),
    ([126, 25, 36], [192, 51, 49]),
    ([71, 36, 111], [128, 74, 164]),
];
const FINISHES: [[u8; 3]; 2] = [[236, 185, 74], [206, 215, 224]];
const FR4: [u8; 3] = [167, 137, 78];
fn mix(a: [u8; 3], b: [u8; 3], weight: u8) -> [u8; 3] {
    let t = weight as u16;
    std::array::from_fn(|i| ((a[i] as u16 * (255 - t) + b[i] as u16 * t + 127) / 255) as u8)
}

fn render(size: [usize; 2], films: Vec<Film>, style: Style) -> egui::ColorImage {
    let [w, h] = size;
    let n = w * h;
    // Combine like films before shading. Solder mask artwork describes
    // openings, not the area covered with lacquer.
    let mut body = vec![0u8; n];
    let mut cu = vec![0u8; n];
    let mut openings = vec![0u8; n];
    let mut silk = vec![0u8; n];
    let mut holes = vec![0u8; n];
    let has = |k| films.iter().any(|f| f.kind == k);
    if !has(Kind::Outline) {
        body.fill(255);
    }
    if !has(Kind::Mask) {
        openings.fill(255);
    }
    for film in films {
        let target = match film.kind {
            Kind::Front | Kind::Back => &mut cu,
            Kind::Mask => &mut openings,
            Kind::Silk => &mut silk,
            Kind::Outline => &mut body,
            Kind::Drill => &mut holes,
            _ => continue,
        };
        for (dst, &src) in target.iter_mut().zip(film.alpha.iter()) {
            *dst = (*dst).max(src);
        }
    }
    let (base, trace) = COATS[style.mask];
    let mut out = egui::ColorImage::filled(size, Color32::TRANSPARENT);
    for (i, pixel) in out.pixels.iter_mut().enumerate() {
        if body[i] == 0 || holes[i] == 255 {
            continue;
        }
        let mut rgb = mix(base, trace, cu[i]);
        if openings[i] > 0 {
            rgb = mix(rgb, mix(FR4, FINISHES[style.finish], cu[i]), openings[i]);
        }
        if silk[i] > 0 {
            rgb = mix(rgb, [248, 247, 232], silk[i]);
        }
        // A narrow exposed laminate rim follows both routed edges and cutouts.
        if i < w
            || i + w >= n
            || i % w == 0
            || i % w == w - 1
            || [i - 1, i + 1, i - w, i + w].iter().any(|&j| body[j] < 128)
        {
            rgb = FR4;
        }
        let a = (body[i] as u16 * (255 - holes[i]) as u16 / 255) as u8;
        *pixel = Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], a);
    }
    out
}

#[derive(Default)]
pub struct Surface {
    style: Style,
    key: Option<(Style, bool, u32)>,
    task: Option<Task<(egui::ColorImage, Option<Vec<super::solid::Wall>>)>>,
    walls: Option<Vec<super::solid::Wall>>,
    texture: Option<egui::TextureHandle>,
}
impl Surface {
    pub fn solid(&self) -> Option<(&egui::TextureHandle, &[super::solid::Wall])> {
        Some((self.texture.as_ref()?, self.walls.as_deref()?))
    }
    pub fn invalidate(&mut self) {
        self.walls = None;
        self.key = None;
        self.task = None;
        self.texture = None;
    }
    pub fn controls(&mut self, ui: &mut egui::Ui) {
        ui.add(Text::small("Solder mask"));
        ui.add(Segmented::with(
            &mut self.style.mask,
            &[0, 1, 2, 3, 4],
            |&i| NAMES[i].into(),
        ));
        ui.add(Text::small("Pad finish"));
        ui.add(Segmented::with(&mut self.style.finish, &[0, 1], |&i| {
            ["Gold", "Silver"][i].into()
        }));
    }
    pub fn update(
        &mut self,
        ui: &mut egui::Ui,
        layers: &[Layer],
        bottom: bool,
    ) -> Vec<&'static str> {
        let mut visible = 0u32;
        let mut films = Vec::new();
        for (i, l) in layers.iter().enumerate() {
            if l.visible
                && let Some(f) = &l.film
                && f.applies(bottom)
            {
                visible |= 1 << i;
                films.push(f.clone());
            }
        }
        let has = |k| films.iter().any(|f| f.kind == k);
        let mut notes = vec![];
        if !has(Kind::Outline) {
            notes.push("No closed profile: using artwork bounds");
        }
        if !has(Kind::Mask) {
            notes.push("No mask: showing bare laminate and metal");
        }
        if !has(if bottom { Kind::Back } else { Kind::Front }) {
            notes.push("No visible copper on this side");
        }
        let key = (self.style, bottom, visible);
        if self.key != Some(key) {
            self.invalidate();
            self.key = Some(key);
            let size = layers[0].texture.size();
            let style = self.style;
            self.task = Some(AsyncComputeTaskPool::get().spawn(async move {
                let image = render(size, films.clone(), style);
                let plated: Vec<_> = films.iter().filter(|f| f.plated).collect();
                let walls = super::solid::walls(&image, &plated, FINISHES[style.finish]);
                (image, walls)
            }));
        }
        if let Some(task) = &mut self.task {
            if let Some((image, walls)) = block_on(poll_once(task)) {
                self.walls = walls;
                self.texture = Some(ui.ctx().load_texture(
                    "PCB surface",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
                self.task = None;
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(16));
            }
        }
        if self.texture.is_some() && self.walls.is_none() {
            notes.push("Profile too complex for extrusion; showing flat surface");
        }
        notes
    }
    pub fn draw(&self, painter: &egui::Painter, dst: egui::Rect, uv: egui::Rect, text: Color32) {
        if let Some(texture) = &self.texture {
            painter.image(texture.id(), dst, uv, Color32::WHITE);
        } else {
            painter.text(
                painter.clip_rect().center(),
                egui::Align2::CENTER_CENTER,
                "Rendering board…",
                egui::FontId::default(),
                text,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    #[test]
    fn openings_expose_metal_and_drills_cut_both_sides() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/fixtures/gerber/demo-F_Cu.gbr");
        let board = crate::board::load(&file, &std::fs::read_to_string(&file).unwrap(), 804);
        let tx = board.mm_to_texture;
        for bottom in [false, true] {
            let films: Vec<_> = board
                .layers
                .iter()
                .filter_map(|l| l.film.clone())
                .filter(|f| f.applies(bottom))
                .collect();
            assert_eq!(films.iter().filter(|f| f.kind == Kind::Mask).count(), 1);
            assert!(films.iter().any(|f| f.kind == Kind::Outline));
            let style = Style {
                mask: if bottom { 4 } else { 0 },
                finish: usize::from(bottom),
            };
            let image = render(board.size, films, style);
            let sample = |x: f32, y: f32| {
                image[((x * tx.sx + tx.tx) as usize, (y * tx.sy + tx.ty) as usize)]
            };
            assert_eq!(sample(0.1, 0.1), Color32::TRANSPARENT);
            assert_eq!(sample(4., 18.), Color32::TRANSPARENT);
            assert_eq!(sample(4.8, 18.).to_array()[..3], FINISHES[style.finish]);
            assert_eq!(sample(20., 12.).to_array()[..3], COATS[style.mask].0);
            if !bottom {
                assert_eq!(sample(7., 18.).to_array()[..3], COATS[0].1);
                assert_eq!(sample(18.7, 17.).to_array()[..3], [248, 247, 232]);
            } else {
                assert_eq!(sample(18.7, 17.).to_array()[..3], COATS[4].0);
            }
        }
    }
    #[test]
    fn reversed_edges_and_interior_routes() {
        let src = "%MOMM*%%FSLAX20Y20*%%ADD10C,0.1*%D10*X1Y1D02*X9D01*X9Y9D02*X9Y1D01*X1Y9D02*X9Y9D01*X1Y1D02*X1Y9D01*X3Y3D02*X7D01*Y7D01*X3D01*Y3D01*";
        let mut plot = crate::plot::parse(src).unwrap();
        let mask = profile(&plot, [10, 10], Transform::default()).unwrap();
        assert_eq!(mask[22], 255);
        assert_eq!(mask[55], 0);
        plot.marks.pop();
        assert!(profile(&plot, [10, 10], Transform::default()).is_none());
    }
}

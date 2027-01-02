//! Orthographic preview of parallel artwork planes. Spacing is illustrative.
use bedtime_ui::egui::{self, Pos2, Rect, Vec2, vec2};

pub struct Stack {
    pub thickness: f32,
    pub spread: f32,
    yaw: f32,
    tilt: f32,
}
impl Default for Stack {
    fn default() -> Self {
        Self {
            thickness: 1.6,
            spread: 0.65,
            yaw: -0.36,
            tilt: 1.04,
        }
    }
}
impl Stack {
    pub fn orbit(&mut self, drag: Vec2) {
        self.yaw += drag.x * 0.008;
        self.tilt = (self.tilt + drag.y * 0.008).clamp(0., 1.52);
    }
    pub fn reset(&mut self) {
        self.yaw = Self::default().yaw;
        self.tilt = Self::default().tilt;
    }
    fn project(&self, p: Vec2, z: f32) -> Vec2 {
        let (s, c) = self.yaw.sin_cos();
        let (t, u) = self.tilt.sin_cos();
        vec2(p.x * c - p.y * s, (p.x * s + p.y * c) * u - z * t)
    }
    pub fn layout(&self, rect: Rect, size: Vec2, count: usize, zoom: f32, pan: Vec2) -> Layout {
        let depth = if count > 1 {
            size.max_elem() * self.spread
        } else {
            0.
        };
        self.fit(rect, size, count, zoom, pan, depth)
    }
    fn fit(
        &self,
        rect: Rect,
        size: Vec2,
        count: usize,
        zoom: f32,
        pan: Vec2,
        depth: f32,
    ) -> Layout {
        let (s, c) = self.yaw.sin_cos();
        let width = size.x * c.abs() + size.y * s.abs();
        let height =
            (size.x * s.abs() + size.y * c.abs()) * self.tilt.cos() + depth * self.tilt.sin();
        let scale = (rect.width() / width).min(rect.height() / height) * 0.92 * zoom;
        Layout {
            center: rect.center() + pan,
            size,
            scale,
            depth,
            count,
        }
    }
    pub fn draw_solid(
        &self,
        painter: &egui::Painter,
        (texture, walls): (&egui::TextureHandle, &[super::solid::Wall]),
        uv: Rect,
        camera: &super::Camera,
        texels_per_mm: f32,
    ) {
        let size = texture.size_vec2();
        let depth = self.thickness * texels_per_mm;
        let layout = self.fit(painter.clip_rect(), size, 2, camera.zoom, camera.pan, depth);
        let flip = if uv.min.x > uv.max.x { -1. } else { 1. };
        let (s, c) = self.yaw.sin_cos();
        let toward = vec2(s * flip, c);
        // At positive elevation the near face occludes the walls. Draw only
        // front-facing sides, from the back of the board toward the camera.
        let mut visible: Vec<_> = walls.iter().filter(|w| w.normal.dot(toward) > 0.).collect();
        visible
            .sort_unstable_by(|a, b| ((a.a + a.b).dot(toward)).total_cmp(&(b.a + b.b).dot(toward)));
        let mut sides = egui::Mesh::default();
        for w in visible {
            let base = sides.vertices.len() as u32;
            let light = 0.72 + 0.24 * w.normal.dot(toward);
            for (point, z, gain) in [
                (w.a, 0.5, light),
                (w.b, 0.5, light),
                (w.b, -0.5, light * 0.55),
                (w.a, -0.5, light * 0.55),
            ] {
                let local = (point - size * 0.5) * vec2(flip, 1.);
                let pos = layout.center + self.project(local, z * depth) * layout.scale;
                let [r, g, b, _] = w.color.to_array();
                let shade = |v: u8| (v as f32 * gain) as u8;
                sides.colored_vertex(pos, egui::Color32::from_rgb(shade(r), shade(g), shade(b)));
            }
            sides.add_triangle(base, base + 1, base + 2);
            sides.add_triangle(base, base + 2, base + 3);
        }
        painter.add(sides);
        let mut face = egui::Mesh::with_texture(texture.id());
        face.add_rect_with_uv(
            Rect::from_min_size(Pos2::ZERO, size),
            uv,
            egui::Color32::WHITE,
        );
        painter.add(self.plane(&layout, 1, face));
    }
    pub fn plane(&self, layout: &Layout, index: usize, mut mesh: egui::Mesh) -> egui::Mesh {
        let z =
            layout.depth * (index as f32 / (layout.count.saturating_sub(1).max(1) as f32) - 0.5);
        for vertex in &mut mesh.vertices {
            let local = vertex.pos.to_vec2() - layout.size * 0.5;
            vertex.pos = layout.center + self.project(local, z) * layout.scale;
        }
        mesh
    }
}
pub struct Layout {
    center: Pos2,
    size: Vec2,
    scale: f32,
    depth: f32,
    count: usize,
}

#[test]
fn solid_projects_a_face_and_two_visible_sides_after_flipping() {
    let ctx = egui::Context::default();
    let image = egui::ColorImage::filled([80, 40], egui::Color32::WHITE);
    let walls = super::solid::walls(&image, &[], [0; 3]).unwrap();
    let texture = ctx.load_texture("solid test", image, egui::TextureOptions::LINEAR);
    for flipped in [false, true] {
        let mut uv = Rect::from_min_size(Pos2::ZERO, Vec2::splat(1.));
        if flipped {
            std::mem::swap(&mut uv.min.x, &mut uv.max.x);
        }
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(400., 300.));
            Stack::default().draw_solid(
                &ui.painter_at(rect),
                (&texture, &walls),
                uv,
                &super::Camera::default(),
                2.,
            );
        });
        output.textures_delta.clear();
        let meshes: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Mesh(m) => Some(m),
                _ => None,
            })
            .collect();
        assert_eq!(meshes.len(), 2);
        assert_eq!(meshes[0].vertices.len(), 8);
        assert_eq!(meshes[1].texture_id, texture.id());
        for mesh in meshes {
            assert!(mesh.is_valid());
            assert!(mesh.calc_bounds().is_finite());
        }
    }
}

#[test]
fn stack_fits_and_orders_parallel_planes() {
    let stack = Stack::default();
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(500., 300.));
    let size = vec2(2048., 1240.);
    let layout = stack.layout(rect, size, 5, 1., Vec2::ZERO);
    let mut mesh = egui::Mesh::default();
    mesh.add_rect_with_uv(
        Rect::from_min_size(Pos2::ZERO, size),
        Rect::ZERO,
        egui::Color32::WHITE,
    );
    let bottom = stack.plane(&layout, 0, mesh.clone());
    let top = stack.plane(&layout, 4, mesh);
    for (a, b) in bottom.vertices.iter().zip(&top.vertices) {
        assert!(rect.contains(a.pos) && rect.contains(b.pos));
        assert!(a.pos.y > b.pos.y);
    }
}

//! A Gerber document plus its sibling artwork, composited in board space.
mod board;
mod drill;
mod measure;
mod physical;
mod plot;
mod solid;
mod stack;
use bedtime_document::TextBuffer;
use bedtime_ui::{Button, Checkbox, Text, UiContext, egui, theme::color};
#[cfg(feature = "persistence")]
use bedtime_workbench::persistence::ReflectPersist;
use bedtime_workbench::{
    BedtimeWorldExt, Format, FormatId, FormatsAppExt, Panel, TEXT, ViewersAppExt, viewer_document,
};
use bevy::{
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task, block_on, poll_once},
};
use board::{Board, Kind};
use egui::{Color32, Vec2};
use std::path::PathBuf;

pub const GERBER: FormatId = FormatId("gerber");
pub struct GerberPlugin;
impl Plugin for GerberPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<GerberPanel>()
            .register_format(
                Format::new(GERBER)
                    .extensions(board::EXTENSIONS.iter().copied())
                    .conforms_to([TEXT]),
            )
            .register_viewer::<TextBuffer, GerberPanel>("Gerber")
            .formats([GERBER])
            .set_default_viewer::<GerberPanel>(GERBER);
    }
}
#[bedtime_ui::panel]
#[derive(Default, Reflect)]
#[reflect(Component, Default)]
#[cfg_attr(feature = "persistence", reflect(Persist))]
pub struct GerberPanel {
    #[reflect(ignore)]
    state: State,
}
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Mode {
    #[default]
    Artwork,
    Physical,
    Exploded,
}
#[derive(Default)]
struct State {
    mode: Mode,
    surface: physical::Surface,
    source: Option<(PathBuf, u64)>,
    task: Option<Task<Board>>,
    layers: Vec<Layer>,
    warnings: Vec<String>,
    mm: [f32; 2],
    view: Camera,
    flipped: bool,
    flat: bool,
    stack: stack::Stack,
    ruler: measure::Ruler,
    mm_to_texture: tiny_skia::Transform,
}
struct Layer {
    name: String,
    kind: Kind,
    ink: Option<Color32>,
    visible: bool,
    tools: Vec<String>,
    centers: Vec<[f32; 2]>,
    opacity: u8,
    film: Option<physical::Film>,
    texture: egui::TextureHandle,
}
fn default_opacity(kind: Kind) -> u8 {
    if matches!(kind, Kind::Outline | Kind::Drill) {
        100
    } else {
        76
    }
}
struct Camera {
    zoom: f32,
    pan: Vec2,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            zoom: 1.,
            pan: Vec2::ZERO,
        }
    }
}
impl Panel for GerberPanel {
    const LABEL: &'static str = "Gerber";
    fn draw(ui: &mut egui::Ui, world: &mut World, context: &UiContext<'_>, panel: Entity) {
        let Some(doc) = viewer_document::<TextBuffer>(ui, world, panel) else {
            return;
        };
        let path = world.bedtime().holder_file(panel).unwrap_or_default();
        let mut panel_state = world.get_mut::<Self>(panel).unwrap();
        let s = &mut panel_state.state;
        if s.source
            .as_ref()
            .is_none_or(|(p, r)| *p != path || *r != doc.revision)
        {
            if s.source.as_ref().is_some_and(|(p, _)| *p != path) {
                *s = State::default();
            }
            s.source = Some((path.clone(), doc.revision));
            let max_side = ui.input(|i| i.max_texture_side);
            s.task = Some(AsyncComputeTaskPool::get().spawn(async move {
                if doc.model.len() > 64 << 20 {
                    return Board {
                        warnings: vec!["Gerber exceeds 64 MiB".into()],
                        ..Default::default()
                    };
                }
                board::load(&path, &doc.model.range_text(0..doc.model.len()), max_side)
            }));
        }
        if let Some(task) = s.task.as_mut() {
            if let Some(board) = block_on(poll_once(task)) {
                s.task = None;
                s.install(ui.ctx(), board);
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(30));
                ui.add(bedtime_ui::Spinner::new());
                return;
            }
        }
        s.draw(ui, context, panel);
    }
}
impl State {
    fn install(&mut self, ctx: &egui::Context, board: Board) {
        self.surface.invalidate();
        self.mm = board.mm;
        self.mm_to_texture = board.mm_to_texture;
        self.warnings = board.warnings;
        self.layers = board
            .layers
            .into_iter()
            .map(|layer| {
                let old = self.layers.iter().find(|v| v.name == layer.name);
                let texture = ctx.load_texture(
                    &layer.name,
                    egui::ColorImage::new(board.size, layer.pixels),
                    egui::TextureOptions::LINEAR,
                );
                Layer {
                    name: layer.name,
                    film: layer.film,
                    tools: layer.tools,
                    centers: layer.centers,
                    opacity: old.map_or_else(|| default_opacity(layer.kind), |l| l.opacity),
                    kind: layer.kind,
                    visible: old.is_none_or(|l| l.visible),
                    ink: old.and_then(|l| l.ink),
                    texture,
                }
            })
            .collect();
    }
    fn draw(&mut self, ui: &mut egui::Ui, context: &UiContext<'_>, panel: Entity) {
        let p = &context.theme.palette;
        let ink = |kind| {
            color(match kind {
                Kind::Front => p.terminal[1],
                Kind::Back => p.terminal[4],
                Kind::Inner => p.terminal[5],
                Kind::Mask => p.terminal[2],
                Kind::Silk => p.text,
                Kind::Outline => p.warning,
                Kind::Paste => p.terminal[6],
                Kind::Unknown => p.accent,
                Kind::Drill => p.terminal[14],
            })
        };
        self.canvas(ui, context, panel, ink);
    }
    fn layers_menu(&mut self, ui: &mut egui::Ui, ink: impl Fn(Kind) -> Color32) {
        ui.set_width(290.);
        ui.horizontal_wrapped(|ui| {
            if ui.add(Button::new("Show all")).clicked() {
                for l in &mut self.layers {
                    l.visible = true;
                }
            }
            if self.mode != Mode::Physical && ui.add(Button::new("Theme colors")).clicked() {
                for l in &mut self.layers {
                    l.ink = None;
                    l.opacity = default_opacity(l.kind);
                }
            }
        });
        let mut solo = None;
        egui::ScrollArea::vertical()
            .max_height(360.)
            .show(ui, |ui| {
                for (i, l) in self.layers.iter_mut().enumerate().rev() {
                    if self.mode == Mode::Physical {
                        if l.film.as_ref().is_some_and(|f| f.applies(self.flipped)) {
                            ui.add(Checkbox::new(&mut l.visible, &l.name));
                        }
                        continue;
                    }
                    ui.horizontal(|ui| {
                        let mut c = l.ink.unwrap_or_else(|| ink(l.kind));
                        if ui.color_edit_button_srgba(&mut c).changed() {
                            l.ink = Some(c);
                        }
                        if ui.add(Button::new("Solo").ghost()).clicked() {
                            solo = Some(i);
                        }
                        ui.add(Checkbox::new(&mut l.visible, &l.name));
                    });
                    ui.horizontal(|ui| {
                        ui.add(
                            bedtime_ui::Slider::new(&mut l.opacity, 0..=100)
                                .label(format!("{} opacity", l.name)),
                        );
                        ui.add(Text::small(format!("{}%", l.opacity)).muted());
                    });
                    for tool in &l.tools {
                        ui.add(Text::small(tool).muted().wrap());
                    }
                }
            });
        if let Some(i) = solo {
            for (j, l) in self.layers.iter_mut().enumerate() {
                l.visible = i == j;
            }
        }
    }
    fn orbiting(&self) -> bool {
        self.mode == Mode::Exploded || (self.mode == Mode::Physical && !self.flat)
    }
    fn canvas(
        &mut self,
        ui: &mut egui::Ui,
        context: &UiContext<'_>,
        panel: Entity,
        ink: impl Fn(Kind) -> Color32,
    ) {
        let p = &context.theme.palette;
        let id = egui::Id::new((panel, "gerber"));
        let (rect, r) = ui.allocate_exact_size(
            ui.available_size().max(Vec2::splat(1.)),
            egui::Sense::click_and_drag(),
        );
        if r.clicked() || r.secondary_clicked() {
            r.request_focus();
        }
        let mut notes = Vec::new();
        if self.mode == Mode::Physical && !self.layers.is_empty() {
            notes = self.surface.update(ui, &self.layers, self.flipped);
        }
        let orbit = self.orbiting();
        let mut status = String::new();
        if !self.layers.is_empty() {
            let camera = &mut self.view;
            if (orbit || !self.ruler.enabled) && r.double_clicked() {
                *camera = Camera::default();
                self.stack.reset();
            } else if orbit && r.dragged_by(egui::PointerButton::Primary) {
                self.stack.orbit(r.drag_delta());
            } else {
                camera.pan += r.drag_delta();
            }
            if r.hovered()
                && !egui::Popup::is_any_open(ui.ctx())
                && let Some(pos) = r.hover_pos()
            {
                let factor = ui.input_mut(|input| {
                    let wheel = input.smooth_scroll_delta.y;
                    input.smooth_scroll_delta = Vec2::ZERO;
                    (wheel / 240.).exp() * input.zoom_delta()
                });
                let zoom = (camera.zoom * factor).clamp(0.1, 64.);
                camera.pan += (pos - rect.center() - camera.pan) * (1. - zoom / camera.zoom);
                camera.zoom = zoom;
            }
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 0., color(p.background));
            let size = self.layers[0].texture.size_vec2();
            let scale = (rect.width() / size.x).min(rect.height() / size.y) * 0.94 * camera.zoom;
            let dst = egui::Rect::from_center_size(rect.center() + camera.pan, size * scale);
            let mut uv = egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(1., 1.));
            if self.flipped {
                std::mem::swap(&mut uv.min.x, &mut uv.max.x);
            }

            if self.mode == Mode::Physical {
                if orbit && let Some(solid) = self.surface.solid() {
                    self.stack
                        .draw_solid(&painter, solid, uv, camera, self.mm_to_texture.sx);
                } else {
                    self.surface.draw(&painter, dst, uv, color(p.text));
                }
            } else {
                // Holes stay on top even when viewing from below. Tint rather than
                // punching through the other textures so Solo and overrides still work.
                let layout =
                    self.stack
                        .layout(rect, size, self.layers.len(), camera.zoom, camera.pan);
                let artwork = self.layers.partition_point(|l| l.kind != Kind::Drill);
                for i in 0..self.layers.len() {
                    let l = &self.layers[if self.flipped && i < artwork {
                        artwork - 1 - i
                    } else {
                        i
                    }];
                    if !l.visible {
                        continue;
                    }
                    let tint = l
                        .ink
                        .unwrap_or_else(|| ink(l.kind))
                        .gamma_multiply(l.opacity as f32 / 100.);
                    if self.mode == Mode::Exploded {
                        let mut mesh = egui::Mesh::with_texture(l.texture.id());
                        mesh.add_rect_with_uv(
                            egui::Rect::from_min_size(egui::Pos2::ZERO, size),
                            uv,
                            tint,
                        );
                        painter.add(self.stack.plane(&layout, i, mesh));
                    } else {
                        painter.image(l.texture.id(), dst, uv, tint);
                    }
                }
            }
            if orbit {
                status = if self.mode == Mode::Physical {
                    format!(
                        "{:.2} mm thick · Drag to orbit · Right-drag to pan",
                        self.stack.thickness
                    )
                } else {
                    "Illustrative spacing · Drag to orbit · Right-drag to pan".into()
                };
            } else if scale > 0. {
                let map = measure::Projection::new(self.mm_to_texture, dst, scale, self.flipped);
                status = self.ruler.show(
                    ui,
                    &r,
                    map,
                    self.layers
                        .iter()
                        .filter(|l| {
                            l.visible
                                && (self.mode == Mode::Physical
                                    || (l.opacity > 0 && l.ink.is_none_or(|c| c.a() > 0)))
                        })
                        .flat_map(|l| l.centers.iter().copied()),
                    color(p.warning),
                    color(p.background),
                );
            }
        }
        self.toolbar(&mut context.frame(ui), id, rect, status, notes, ink);
    }
}
mod toolbar;

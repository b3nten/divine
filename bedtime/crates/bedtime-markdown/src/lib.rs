//! Markdown: the document rendered (`MarkdownPanel`), and the Markdown editor
//! (`MarkdownEditorPanel`) with Live, Source and Reading modes.
//!
//! Code blocks are coloured by the document's syntax analysis (shared with
//! its editors), so the preview waits briefly for it after each edit instead
//! of flashing uncoloured code. Links open in the browser, relative files in
//! the app, and `#anchors` scroll to their heading. Images beside the file
//! show in place, at their own size or the text's width.
//!
//! `MarkdownPanel` is the standalone preview (restore, Open With). The editor
//! is `MarkdownEditorPanel`: Live edits the rendered document (via `live`),
//! Source is the code editor (`draw_editor`), and Reading shares the preview.
//!
//! Parsing and drawing are `bedtime_ui::markdown` (`MarkdownView`); this
//! crate shows a document's text with it and follows its links.
use bedtime_code::{
    EditorPanel, draw_editor,
    editor::editor_id,
    syntax::{AnalysisStatus, DocumentSyntax, SyntaxViewer},
};
use bedtime_document::{TextBuffer, TextOpenState};
use bedtime_ui::{
    IconPack, IconRegistryAppExt, IconTier, UiContext, egui,
    markdown::{MarkdownView, percent_decode},
    theme::SyntaxRole,
};
#[cfg(feature = "persistence")]
use bedtime_workbench::persistence::ReflectPersist;
use bedtime_workbench::{
    BedtimeWorldExt, DocumentReference, Format, FormatId, FormatsAppExt, Notification, Panel,
    PathOptions, Reveal, TEXT, ViewersAppExt, viewer_document,
};
use bevy::prelude::*;
use std::{path::PathBuf, time::Duration};

pub use bedtime_ui::markdown::{Block, Callout, Code, Item, Markdown, Run, Style, parse, slug};

mod commands;
mod icons;
mod live;
mod settings;
#[cfg(test)]
mod tests;

/// Markdown files. bedtime-code knows them as a language too (formats are
/// shared by id).
pub const MARKDOWN: FormatId = FormatId("markdown");

pub struct MarkdownPlugin;

impl Plugin for MarkdownPlugin {
    fn build(&self, app: &mut App) {
        app.register_icon_pack(
            IconTier::Library,
            IconPack::embedded("bedtime-markdown", icons::PACK),
        )
        .register_type::<MarkdownPanel>()
        .register_type::<MarkdownEditorPanel>()
        .register_type::<MarkdownMode>()
        .register_format(
            Format::new(MARKDOWN)
                .extensions(["md", "markdown", "mdown", "mkd", "mkdn"])
                .conforms_to([TEXT]),
        )
        .register_viewer::<TextBuffer, MarkdownPanel>("Markdown Preview")
        .formats([MARKDOWN])
        .register_viewer::<TextBuffer, MarkdownEditorPanel>("Markdown Editor")
        .formats([MARKDOWN])
        // The plain editor stays the default here; an app (bEd) can say
        // otherwise with `set_default_viewer::<MarkdownEditorPanel>`.
        .set_default_viewer::<EditorPanel>(MARKDOWN);
        settings::install(app);
        live::install(app);
    }
}

/// How long a new revision waits for its code's colours.
const WAIT_FOR_COLOURS: f64 = 0.3;

/// How a Markdown editor shows its document.
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarkdownMode {
    /// Rendered, editable (the default).
    #[default]
    Live,
    /// The raw Markdown in the code editor.
    Source,
    /// Rendered, read-only.
    Reading,
}

impl MarkdownMode {
    const ALL: [Self; 3] = [Self::Live, Self::Source, Self::Reading];

    fn label(self) -> &'static str {
        match self {
            Self::Live => "Live",
            Self::Source => "Source",
            Self::Reading => "Reading",
        }
    }
}

#[bedtime_ui::panel]
#[derive(Reflect, Default)]
#[reflect(Component, Default)]
#[cfg_attr(feature = "persistence", reflect(Persist))]
#[require(SyntaxViewer)]
pub struct MarkdownPanel {
    #[reflect(ignore)]
    state: PreviewState,
}

#[bedtime_ui::panel]
#[derive(Reflect, Default)]
#[reflect(Component, Default)]
#[cfg_attr(feature = "persistence", reflect(Persist))]
#[require(EditorPanel)]
pub struct MarkdownEditorPanel {
    /// Live (default), Source or Reading.
    #[reflect(default)]
    pub mode: MarkdownMode,
    /// View-local state of Live mode (find, selection, formatting, ...).
    #[reflect(ignore)]
    pub(crate) live: live::LiveState,
    /// View-local state of Reading mode's shared preview.
    #[reflect(ignore)]
    preview: PreviewState,
    /// The mode last drawn, to isolate the editor's focus/input on switches.
    #[reflect(ignore)]
    last_mode: Option<MarkdownMode>,
}

#[derive(Default)]
struct PreviewState {
    shown: Option<Shown>,
    /// When the document changed past `shown`.
    waiting_since: Option<f64>,
    /// A heading to scroll to, by anchor.
    scroll_to: Option<String>,
    /// Enter Reading near the editing caret once the matching revision arrives.
    location: Option<usize>,
}

struct Shown {
    revision: u64,
    view: MarkdownView,
    coloured: bool,
}

impl Panel for MarkdownPanel {
    const LABEL: &'static str = "Markdown Preview";

    fn draw(ui: &mut egui::Ui, world: &mut World, context: &UiContext<'_>, panel: Entity) {
        let Some(mut state) = world
            .get_mut::<MarkdownPanel>(panel)
            .map(|mut preview| std::mem::take(&mut preview.state))
        else {
            return;
        };
        let clicked = draw_preview(ui, world, context, panel, &mut state);
        if let Some(mut preview) = world.get_mut::<MarkdownPanel>(panel) {
            preview.state = state;
        }
        if let Some(link) = clicked {
            follow(world, panel, &link);
        }
    }
}

fn large_document(text: &TextBuffer) -> bool {
    text.len() > 2 * 1024 * 1024 || text.line_count() > 25_000
}

impl Panel for MarkdownEditorPanel {
    const LABEL: &'static str = "Markdown Editor";

    fn draw(ui: &mut egui::Ui, world: &mut World, context: &UiContext<'_>, panel: Entity) {
        let Some(before_mode) = world
            .get::<MarkdownEditorPanel>(panel)
            .map(|editor| editor.mode)
        else {
            return;
        };
        let last_mode = world
            .get::<MarkdownEditorPanel>(panel)
            .and_then(|editor| editor.last_mode);
        let composing = world
            .get::<EditorPanel>(panel)
            .is_some_and(|editor| editor.view.is_composing());

        // Live mode maps the whole document. Keep large/generated Markdown
        // editable with the viewport-only source editor rather than attempting
        // to lay out millions of characters on the UI thread.
        let large = world
            .get::<DocumentReference>(panel)
            .is_some_and(|reference| {
                let wb = world.bedtime();
                wb.cast_document::<TextBuffer>(reference.document())
                    .and_then(|h| wb.read_document(h))
                    .is_ok_and(large_document)
            });
        if large && !composing {
            if before_mode != MarkdownMode::Source {
                world.get_mut::<MarkdownEditorPanel>(panel).unwrap().mode = MarkdownMode::Source;
                world.get_mut::<EditorPanel>(panel).unwrap().resume_source();
            }
            ui.add(
                bedtime_ui::Text::new("Large Markdown document · editing in Source mode").muted(),
            );
            draw_editor(ui, world, context, panel);
            return;
        }
        let toolbar = world.resource::<settings::Appearance>().toolbar;
        let mut tools = ui.available_rect_before_wrap();
        // In Source the breadcrumb strip already owns the bottom edge.
        if before_mode == MarkdownMode::Source
            && world
                .get_resource::<bedtime_code::EditorDefaults>()
                .is_some_and(|defaults| defaults.breadcrumbs)
        {
            tools.max.y -= bedtime_ui::theme::control_height(context.metrics);
        }
        let mut mode = {
            let mut editor = world.get_mut::<MarkdownEditorPanel>(panel).unwrap();
            live::toolbar(
                &mut context.frame(ui),
                tools,
                panel,
                &mut editor,
                toolbar,
                composing,
            );
            editor.mode
        };

        // In Reading, a requested position switches to Live, whose draw
        // consumes the `Reveal`; one with no position is dropped.
        if mode == MarkdownMode::Reading {
            match world
                .get::<Reveal<TextOpenState>>(panel)
                .map(|reveal| has_position(&reveal.0))
            {
                Some(true) => {
                    if let Some(mut editor) = world.get_mut::<MarkdownEditorPanel>(panel) {
                        editor.mode = MarkdownMode::Live;
                    }
                    mode = MarkdownMode::Live;
                }
                Some(false) => {
                    world.entity_mut(panel).remove::<Reveal<TextOpenState>>();
                }
                None => {}
            }
        }

        if last_mode != Some(mode) {
            match mode {
                MarkdownMode::Source => {
                    if let Some(mut editor) = world.get_mut::<EditorPanel>(panel) {
                        editor.resume_source();
                    }
                }
                MarkdownMode::Reading => {
                    let location = world.get_mut::<EditorPanel>(panel).map(|mut editor| {
                        editor.suspend_input();
                        editor.view.selection().head()
                    });
                    world
                        .get_mut::<MarkdownEditorPanel>(panel)
                        .unwrap()
                        .preview
                        .location = location;
                }
                MarkdownMode::Live => {
                    if last_mode.is_some() {
                        world
                            .get_mut::<MarkdownEditorPanel>(panel)
                            .unwrap()
                            .live
                            .reveal = true;
                    }
                }
            }
            world
                .get_mut::<MarkdownEditorPanel>(panel)
                .unwrap()
                .last_mode = Some(mode);
        }

        match mode {
            MarkdownMode::Live => {
                if let Some(link) = live::draw(ui, world, context, panel) {
                    follow(world, panel, &link);
                }
            }
            MarkdownMode::Source => {
                draw_editor(ui, world, context, panel);
            }
            MarkdownMode::Reading => {
                // The code editor isn't drawn: make sure its egui focus doesn't
                // hold the keyboard while reading.
                if let Some(document) = world
                    .get::<DocumentReference>(panel)
                    .map(|reference| reference.document())
                {
                    let id = editor_id(panel, document);
                    if ui.memory(|memory| memory.has_focus(id)) {
                        ui.memory_mut(|memory| memory.surrender_focus(id));
                    }
                }
                let Some(mut state) = world
                    .get_mut::<MarkdownEditorPanel>(panel)
                    .map(|mut editor| std::mem::take(&mut editor.preview))
                else {
                    return;
                };
                let clicked = draw_preview(ui, world, context, panel, &mut state);
                if let Some(mut editor) = world.get_mut::<MarkdownEditorPanel>(panel) {
                    editor.preview = state;
                }
                if let Some(link) = clicked {
                    follow(world, panel, &link);
                }
            }
        }
    }
}

/// Whether a requested open state has an actual position to show.
fn has_position(state: &TextOpenState) -> bool {
    state.cursor.is_some() || state.anchor.is_some() || state.selection.is_some()
}

/// Draw the rendered Markdown of `panel`, following its edits, with `state`
/// (the preview's view-local cache). Returns the link clicked, if any.
fn draw_preview(
    ui: &mut egui::Ui,
    world: &mut World,
    context: &UiContext<'_>,
    panel: Entity,
    state: &mut PreviewState,
) -> Option<String> {
    let document = viewer_document::<TextBuffer>(ui, world, panel)?;
    let entity = world
        .get::<DocumentReference>(panel)
        .map(|r| r.document().entity())?;
    let now = ui.input(|i| i.time);
    let syntax = world.get::<DocumentSyntax>(entity);
    // Colours for `revision` are on their way.
    let colouring = |revision: u64| {
        syntax.is_some_and(|syntax| {
            syntax.at(revision).is_none() && *syntax.session.status() == AnalysisStatus::Pending
        })
    };
    let pending = colouring(document.revision);
    let observation = syntax
        .and_then(|syntax| syntax.at(document.revision))
        .cloned();
    let base = world
        .bedtime()
        .holder_file(panel)
        .and_then(|file| file.parent().map(PathBuf::from));
    let stale = state
        .shown
        .as_ref()
        .is_none_or(|shown| shown.revision != document.revision);
    if stale {
        let since = *state.waiting_since.get_or_insert(now);
        if state.shown.is_none() || !pending || now - since >= WAIT_FOR_COLOURS {
            let text = document.model.range_text(0..document.model.len());
            let mut view = if world.get::<MarkdownEditorPanel>(panel).is_some() {
                MarkdownView::new_mapped(&text)
            } else {
                MarkdownView::new(&text)
            };
            view.images = true;
            state.shown = Some(Shown {
                revision: document.revision,
                view,
                coloured: false,
            });
            state.waiting_since = None;
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
    }
    if let Some(shown) = &mut state.shown
        && !shown.coloured
    {
        if let Some(observation) = observation.filter(|_| shown.revision == document.revision) {
            let spans: Vec<_> = observation
                .highlights
                .iter()
                .filter_map(|h| Some((h.range.clone(), SyntaxRole::of_capture(&h.capture)?)))
                .collect();
            shown.view.colour(&spans);
            shown.coloured = true;
        } else if pending {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
    }
    let mut clicked = None;
    if let Some(shown) = &mut state.shown {
        if shown.revision == document.revision
            && let Some(at) = state.location.take()
            && let Some(map) = shown.view.source_map()
        {
            state.scroll_to = map
                .segments
                .iter()
                .rev()
                .filter(|segment| segment.range.start <= at)
                .find_map(
                    |segment| match &shown.view.markdown().blocks[segment.block?] {
                        Block::Heading { anchor, .. } => Some(anchor.clone()),
                        _ => None,
                    },
                );
        }
        if let Some(anchor) = state.scroll_to.take() {
            shown.view.scroll_to = Some(anchor);
        }
        shown.view.base = base;
        clicked = shown.view.show(ui, context);
    }
    clicked
}

/// Open a clicked link: an anchor here, a web page outside, a file in the app.
fn follow(world: &mut World, panel: Entity, link: &str) {
    if let Some(anchor) = link.strip_prefix('#') {
        let anchor = anchor.to_lowercase();
        if let Some(mut editor) = world.get_mut::<MarkdownEditorPanel>(panel) {
            match editor.mode {
                MarkdownMode::Live => editor.live.anchor = Some(anchor),
                MarkdownMode::Reading => editor.preview.scroll_to = Some(anchor),
                MarkdownMode::Source => {}
            }
        } else if let Some(mut preview) = world.get_mut::<MarkdownPanel>(panel) {
            preview.state.scroll_to = Some(anchor);
        }
        return;
    }
    let external = link.contains("://") || link.starts_with("mailto:");
    let result = if external {
        world.bedtime_mut().open_externally_from(link, panel)
    } else {
        let file = link.split('#').next().unwrap_or(link);
        let file = percent_decode(file);
        match world.bedtime().holder_file(panel) {
            Some(viewer) => {
                let base = viewer.parent().unwrap_or(std::path::Path::new(""));
                let path = base.join(&file);
                world
                    .bedtime_mut()
                    .open_path(
                        &path,
                        PathOptions {
                            place: Some(bedtime_workbench::Placement::From(panel)),
                            ..default()
                        },
                    )
                    .map(|_| ())
                    .map_err(|error| format!("{}: {error}", path.display()))
            }
            None => Err(format!("{file} is relative to a file this isn't")),
        }
    };
    if let Err(error) = result {
        world.bedtime_mut().notify(Notification::warning(error));
    }
}

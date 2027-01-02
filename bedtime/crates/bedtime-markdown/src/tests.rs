//! Headless workbench + egui integration tests for the Markdown editor and
//! preview: opening by format/viewer, actual panel draws, live typing and
//! formatting, mode switches, shared documents/history and revisions.
use super::*;
use bedtime_code::{
    CodePlugin, EditorPanel,
    syntax::{AnalysisSession, AnalysisStatus, DocumentSyntax},
};
use bedtime_document::{BufferEdit, MemorySource, TextOpenState, TextPosition};
use bedtime_ui::{Metrics, MotionPolicy, Theme, egui};
use bedtime_workbench::{
    DocumentHandle, DocumentId, DocumentStatus, EditOptions, Formats, FormatsAppExt, OpenOptions,
    PanelInstance, PanelPresentation, PathOptions, Target, ViewerId, WorkbenchCorePlugins,
};
use std::{
    num::NonZeroUsize,
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// A widget from the last frame's accessibility tree (what automation sees).
#[derive(Clone, Debug)]
struct Widget {
    text: String,
    role: egui::accesskit::Role,
    bounds: Option<egui::Rect>,
    selected: bool,
}

/// A headless workbench app with a real egui pass per frame. Panels draw
/// through their registered `Panel::draw`, with a `UiContext` and fonts styled
/// like a surface.
struct Headless {
    app: App,
    ctx: egui::Context,
    theme: Theme,
    metrics: Metrics,
    time: f64,
    widgets: Vec<Widget>,
}

impl Headless {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((WorkbenchCorePlugins, CodePlugin, MarkdownPlugin));
        let world = app.world_mut();
        let layout = world.bedtime_mut().layouts_mut().create("Test").unwrap();
        world.bedtime_mut().layouts_mut().activate(layout).unwrap();

        let ctx = egui::Context::default();
        ctx.set_fonts(bedtime_ui::fonts::definitions());
        ctx.options_mut(|options| {
            options.max_passes = NonZeroUsize::new(1).unwrap();
        });
        ctx.enable_accesskit();
        let theme = Theme::dark();
        let metrics = Metrics::default();
        ctx.set_global_style(theme.style(&metrics, &ctx.global_style()));
        Self {
            app,
            ctx,
            theme,
            metrics,
            time: 0.0,
            widgets: Vec::new(),
        }
    }

    /// Open a memory document in `viewer` and wait for its load and initial
    /// syntax analysis to settle.
    fn open_source(
        &mut self,
        source: MemorySource<TextBuffer>,
        viewer: ViewerId,
        target: Target,
    ) -> (Entity, DocumentHandle<TextBuffer>) {
        let panel = self
            .app
            .world_mut()
            .bedtime_mut()
            .open_document(
                source,
                OpenOptions {
                    viewer: Some(viewer),
                    target,
                    ..default()
                },
            )
            .unwrap();
        let document = self
            .app
            .world()
            .get::<DocumentReference>(panel)
            .unwrap()
            .document();
        let handle = self
            .app
            .world()
            .bedtime()
            .cast_document::<TextBuffer>(document)
            .unwrap();
        self.wait_ready(document);
        (panel, handle)
    }

    fn open(
        &mut self,
        name: &str,
        text: &str,
        viewer: ViewerId,
    ) -> (Entity, DocumentHandle<TextBuffer>) {
        self.open_source(
            MemorySource::new(name, TextBuffer::from(text)),
            viewer,
            Target::default(),
        )
    }

    fn wait_ready(&mut self, document: DocumentId) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            let info = self
                .app
                .world()
                .bedtime()
                .inspect_document(document)
                .unwrap();
            if info.status == DocumentStatus::Ready {
                break;
            }
            assert!(Instant::now() < deadline, "document never loaded");
            std::thread::sleep(Duration::from_millis(2));
        }
        // Let the syntax worker finish the first revision so preview
        // revisions are deterministic.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            let entity = document.entity();
            let world = self.app.world();
            let settled = world
                .get::<DocumentSyntax>(entity)
                .is_some_and(|syntax| *syntax.session.status() != AnalysisStatus::Pending);
            if settled {
                break;
            }
            assert!(Instant::now() < deadline, "syntax never settled");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn advance(&mut self, seconds: f64) {
        self.time += seconds;
    }

    /// Draw `panel` as the focused panel with `events` in one egui pass.
    fn pass(&mut self, panel: Entity, events: Vec<egui::Event>) {
        let Self {
            app,
            ctx,
            theme,
            metrics,
            time,
            widgets,
        } = self;
        *time += 1.0 / 60.0;
        let world = app.world_mut();
        for mut presentation in world.query::<&mut PanelPresentation>().iter_mut(world) {
            presentation.focused = false;
            presentation.visible = false;
        }
        if let Some(mut presentation) = world.get_mut::<PanelPresentation>(panel) {
            presentation.focused = true;
            presentation.visible = true;
        }
        let draw = world
            .get::<PanelInstance>(panel)
            .and_then(|instance| instance.draw)
            .expect("a panel with a draw function");
        let context = UiContext::headless(theme, metrics, MotionPolicy::default());
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            time: Some(*time),
            predicted_dt: 1.0 / 60.0,
            focused: true,
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            draw(ui, app.world_mut(), &context, panel);
        });
        output.textures_delta.clear();
        if let Some(update) = &output.platform_output.accesskit_update {
            *widgets = update
                .nodes
                .iter()
                .map(|(_, node)| {
                    let text = node
                        .label()
                        .filter(|label| !label.is_empty())
                        .or_else(|| node.value())
                        .unwrap_or("")
                        .to_owned();
                    let bounds = node.bounds().map(|bounds| {
                        egui::Rect::from_min_max(
                            egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                            egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                        )
                    });
                    Widget {
                        text,
                        role: node.role(),
                        bounds,
                        selected: node.is_selected().unwrap_or(false)
                            || node
                                .toggled()
                                .is_some_and(|toggled| toggled == egui::accesskit::Toggled::True),
                    }
                })
                .collect();
        }
    }

    fn draw(&mut self, panel: Entity) {
        self.pass(panel, Vec::new());
    }

    fn type_text(&mut self, panel: Entity, text: &str) {
        self.pass(panel, vec![egui::Event::Text(text.to_owned())]);
    }

    fn key(&mut self, panel: Entity, key: egui::Key, modifiers: egui::Modifiers) {
        self.pass(
            panel,
            vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers,
            }],
        );
    }

    fn undo(&mut self, panel: Entity) {
        self.key(panel, egui::Key::Z, egui::Modifiers::COMMAND);
    }

    fn redo(&mut self, panel: Entity) {
        self.key(
            panel,
            egui::Key::Z,
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        );
    }

    fn select_all(&mut self, panel: Entity) {
        self.key(panel, egui::Key::A, egui::Modifiers::COMMAND);
    }

    fn widget(&self, text: &str, role: Option<egui::accesskit::Role>) -> &Widget {
        self.widgets
            .iter()
            .find(|widget| widget.text == text && role.is_none_or(|role| widget.role == role))
            .unwrap_or_else(|| {
                let labels: Vec<_> = self
                    .widgets
                    .iter()
                    .filter(|widget| !widget.text.is_empty())
                    .map(|widget| format!("{:?} {:?}", widget.role, widget.text))
                    .collect();
                panic!("no widget {text:?} ({role:?}); widgets: {labels:?}")
            })
    }

    fn has_text(&self, needle: &str) -> bool {
        self.widgets
            .iter()
            .any(|widget| widget.text.contains(needle))
    }

    fn click_widget(&mut self, panel: Entity, text: &str, role: egui::accesskit::Role) {
        // Floating tools only accept clicks once the panel has been hovered.
        // Let the anchored area settle after a change of mode or width.
        self.pass(
            panel,
            vec![egui::Event::PointerMoved(egui::pos2(450., 350.))],
        );
        self.advance(0.25);
        self.draw(panel);
        self.draw(panel);
        let rect = self
            .widget(text, Some(role))
            .bounds
            .unwrap_or_else(|| panic!("{text:?} has no bounds"));
        self.click_at(panel, rect.center());
    }

    fn click_at(&mut self, panel: Entity, pos: egui::Pos2) {
        self.pass(panel, vec![egui::Event::PointerMoved(pos)]);
        self.pass(
            panel,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
        );
        self.pass(
            panel,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        // A toolbar click queues a live command; the next draw applies it.
        self.draw(panel);
    }

    fn click_button(&mut self, panel: Entity, label: &str) {
        self.click_widget(panel, label, egui::accesskit::Role::Button);
    }

    fn click_mode(&mut self, panel: Entity, label: &str) {
        self.click_widget(panel, label, egui::accesskit::Role::RadioButton);
    }

    fn content(&self, handle: DocumentHandle<TextBuffer>) -> String {
        let text = self.app.world().bedtime().read_document(handle).unwrap();
        text.range_text(0..text.len())
    }

    fn revision(&self, handle: DocumentHandle<TextBuffer>) -> u64 {
        self.app
            .world()
            .bedtime()
            .inspect_document(handle.id())
            .unwrap()
            .revision
    }

    fn selection(&self, panel: Entity) -> Range<usize> {
        self.app
            .world()
            .get::<EditorPanel>(panel)
            .unwrap()
            .view
            .selection()
            .range()
    }
}

/// A temporary folder removed when dropped.
struct TempFolder(PathBuf);
impl TempFolder {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("bedtime-markdown-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn plugin_registers_viewers_and_keeps_classic_editor_as_plugin_default() {
    let mut h = Headless::new();
    // bedtime-markdown alone leaves the plain Text Editor as MARKDOWN's
    // default; bEd overrides this in its own plugin.
    assert_eq!(
        h.app.world().resource::<Formats>().default_viewer(MARKDOWN),
        Some(ViewerId::of::<EditorPanel>())
    );
    assert_eq!(
        h.app
            .world()
            .resource::<Formats>()
            .detect(Path::new("README.md"), b"# hi"),
        MARKDOWN
    );
    assert_eq!(
        h.app
            .world()
            .resource::<Formats>()
            .detect(Path::new("NOTES.MARKDOWN"), b"# hi"),
        MARKDOWN
    );

    h.app.set_default_viewer::<MarkdownEditorPanel>(MARKDOWN);
    assert_eq!(
        h.app.world().resource::<Formats>().default_viewer(MARKDOWN),
        Some(ViewerId::of::<MarkdownEditorPanel>())
    );
    let viewers = h.app.world().bedtime().viewers_for(Path::new("README.md"));
    assert_eq!(
        viewers.first().map(|(_, label)| *label),
        Some("Markdown Editor")
    );
    let labels: Vec<_> = viewers.iter().map(|(_, label)| *label).collect();
    assert!(labels.contains(&"Markdown Preview"));
    assert!(labels.contains(&"Text Editor"));

    // Every viewer is registered for text documents too ("Open With").
    let (panel, handle) = h.open(
        "README.md",
        "# Title\n",
        ViewerId::of::<MarkdownEditorPanel>(),
    );
    let labels: Vec<_> = h
        .app
        .world()
        .bedtime()
        .viewers_for_document(handle.id())
        .into_iter()
        .map(|(_, label)| label)
        .collect();
    assert!(labels.contains(&"Markdown Editor"));
    assert!(labels.contains(&"Markdown Preview"));
    assert!(labels.contains(&"Text Editor"));
    assert!(h.app.world().get::<MarkdownEditorPanel>(panel).is_some());
}

#[test]
fn opening_a_markdown_file_uses_the_app_default_and_explicit_viewers_remain_available() {
    let folder = TempFolder::new("open-path");
    let path = folder.0.join("README.md");
    std::fs::write(&path, "# Title\n\nBody text.\n").unwrap();

    let mut h = Headless::new();
    h.app.set_default_viewer::<MarkdownEditorPanel>(MARKDOWN);

    let editor = h
        .app
        .world_mut()
        .bedtime_mut()
        .open_path(&path, PathOptions::default())
        .unwrap();
    let document = h
        .app
        .world()
        .get::<DocumentReference>(editor)
        .unwrap()
        .document();
    h.wait_ready(document);
    assert!(h.app.world().get::<MarkdownEditorPanel>(editor).is_some());
    assert_eq!(
        h.app
            .world()
            .get::<MarkdownEditorPanel>(editor)
            .unwrap()
            .mode,
        MarkdownMode::Live
    );
    // The editor requires the shared text editor state.
    assert!(h.app.world().get::<EditorPanel>(editor).is_some());

    // Open With: the classic Text Editor and Markdown Preview still open the
    // same file.
    let preview = h
        .app
        .world_mut()
        .bedtime_mut()
        .open_path(
            &path,
            PathOptions {
                viewer: Some(ViewerId::of::<MarkdownPanel>()),
                ..default()
            },
        )
        .unwrap();
    assert!(h.app.world().get::<MarkdownPanel>(preview).is_some());
    let text = h
        .app
        .world_mut()
        .bedtime_mut()
        .open_path(
            &path,
            PathOptions {
                viewer: Some(ViewerId::of::<EditorPanel>()),
                ..default()
            },
        )
        .unwrap();
    assert!(h.app.world().get::<EditorPanel>(text).is_some());
    assert!(h.app.world().get::<MarkdownEditorPanel>(text).is_none());
}

#[test]
fn markdown_editor_opens_in_live_mode_and_draws_rendered_markdown() {
    let mut h = Headless::new();
    let (panel, handle) = h.open(
        "notes.md",
        "# Heading\n\nSome *emphasis* and **strong**.\n",
        ViewerId::of::<MarkdownEditorPanel>(),
    );
    assert_eq!(
        h.app
            .world()
            .get::<MarkdownEditorPanel>(panel)
            .unwrap()
            .mode,
        MarkdownMode::Live
    );
    assert!(h.app.world().get::<EditorPanel>(panel).is_some());

    h.draw(panel);
    h.draw(panel);

    let live = h.widget("Live", Some(egui::accesskit::Role::RadioButton));
    assert!(live.selected, "Live is the selected mode");
    assert!(!h.has_text("min read") && !h.has_text(" words"));
    assert!(
        live.bounds.unwrap().top() > 600.,
        "Controls float at the foot of the document"
    );
    assert!(
        !h.widget("Source", Some(egui::accesskit::Role::RadioButton))
            .selected
    );
    assert!(
        !h.widget("Reading", Some(egui::accesskit::Role::RadioButton))
            .selected
    );
    h.widget("Bold", Some(egui::accesskit::Role::Button));
    assert!(
        h.has_text("Some emphasis and strong."),
        "rendered Markdown shows: {:?}",
        h.widgets
            .iter()
            .filter(|widget| !widget.text.is_empty())
            .map(|widget| widget.text.clone())
            .collect::<Vec<_>>()
    );
    assert!(h.has_text("Heading"));
    assert_eq!(
        h.content(handle),
        "# Heading\n\nSome *emphasis* and **strong**.\n"
    );
    assert_eq!(h.revision(handle), 0);
}

#[test]
fn live_typing_formatting_and_undo_edit_the_shared_document() {
    let mut h = Headless::new();
    let (panel, handle) = h.open(
        "notes.md",
        "hello world",
        ViewerId::of::<MarkdownEditorPanel>(),
    );
    h.draw(panel);
    h.draw(panel);

    h.type_text(panel, "Note: ");
    assert_eq!(h.content(handle), "Note: hello world");
    let after_typing = h.revision(handle);
    assert!(after_typing > 0);
    assert_eq!(h.selection(panel), 6..6);

    h.undo(panel);
    assert_eq!(h.content(handle), "hello world");
    assert!(
        h.revision(handle) > after_typing,
        "undo advances the revision"
    );
    h.redo(panel);
    assert_eq!(h.content(handle), "Note: hello world");

    // Formatting from the Live toolbar acts on the shared editor selection.
    h.select_all(panel);
    assert_eq!(h.selection(panel), 0..17);
    h.click_button(panel, "Bold");
    assert_eq!(h.content(handle), "**Note: hello world**");
    assert_eq!(h.selection(panel), 2..19);
    let bold_revision = h.revision(handle);
    assert!(bold_revision > after_typing);

    // Toggling Bold again unwraps the same selection.
    h.click_button(panel, "Bold");
    assert_eq!(h.content(handle), "Note: hello world");
    assert_eq!(h.selection(panel), 0..17);

    // Undo restores the formatting edit, not the typing before it.
    h.undo(panel);
    assert_eq!(h.content(handle), "**Note: hello world**");
    assert!(h.revision(handle) > bold_revision);
}

#[test]
fn modes_switch_with_shared_selection_and_reading_is_read_only() {
    let mut h = Headless::new();
    let (panel, handle) = h.open(
        "notes.md",
        "alpha beta",
        ViewerId::of::<MarkdownEditorPanel>(),
    );
    h.draw(panel);
    h.draw(panel);

    // Select in Live, then switch to Source: the selection is shared.
    h.select_all(panel);
    assert_eq!(h.selection(panel), 0..10);
    h.click_mode(panel, "Source");
    assert_eq!(
        h.app
            .world()
            .get::<MarkdownEditorPanel>(panel)
            .unwrap()
            .mode,
        MarkdownMode::Source
    );
    assert_eq!(h.selection(panel), 0..10);
    h.type_text(panel, "gamma");
    assert_eq!(h.content(handle), "gamma");
    assert_eq!(h.selection(panel), 5..5);

    // Undo in Source restores the text; redo puts it back.
    h.undo(panel);
    assert_eq!(h.content(handle), "alpha beta");
    h.redo(panel);
    assert_eq!(h.content(handle), "gamma");

    // Back to Live: the rendered document follows the shared buffer.
    h.click_mode(panel, "Live");
    assert_eq!(
        h.app
            .world()
            .get::<MarkdownEditorPanel>(panel)
            .unwrap()
            .mode,
        MarkdownMode::Live
    );
    h.draw(panel);
    assert!(h.has_text("gamma"), "live mode renders the source edit");

    // Reading shows the rendered document read-only: typing does nothing.
    h.click_mode(panel, "Reading");
    assert_eq!(
        h.app
            .world()
            .get::<MarkdownEditorPanel>(panel)
            .unwrap()
            .mode,
        MarkdownMode::Reading
    );
    h.draw(panel);
    assert!(h.has_text("gamma"));
    let before = h.revision(handle);
    h.type_text(panel, "nope");
    h.key(panel, egui::Key::Backspace, egui::Modifiers::default());
    h.draw(panel);
    assert_eq!(h.content(handle), "gamma");
    assert_eq!(h.revision(handle), before);
}

#[test]
fn reveals_switch_reading_to_live_and_source_positions_are_applied() {
    let mut h = Headless::new();
    let (panel, handle) = h.open(
        "notes.md",
        "one\ntwo\nthree",
        ViewerId::of::<MarkdownEditorPanel>(),
    );
    h.draw(panel);
    h.draw(panel);

    // Reading with a selection: switches to Live and selects it.
    h.app
        .world_mut()
        .get_mut::<MarkdownEditorPanel>(panel)
        .unwrap()
        .mode = MarkdownMode::Reading;
    h.draw(panel);
    h.app
        .world_mut()
        .entity_mut(panel)
        .insert(Reveal(TextOpenState {
            selection: Some(2..5),
            ..Default::default()
        }));
    h.draw(panel);
    assert_eq!(
        h.app
            .world()
            .get::<MarkdownEditorPanel>(panel)
            .unwrap()
            .mode,
        MarkdownMode::Live
    );
    assert!(h.app.world().get::<Reveal<TextOpenState>>(panel).is_none());
    assert_eq!(h.selection(panel), 2..5);

    // Reading with a positionless Reveal drops it and stays Reading.
    h.app
        .world_mut()
        .get_mut::<MarkdownEditorPanel>(panel)
        .unwrap()
        .mode = MarkdownMode::Reading;
    h.draw(panel);
    h.app
        .world_mut()
        .entity_mut(panel)
        .insert(Reveal(TextOpenState::default()));
    h.draw(panel);
    assert_eq!(
        h.app
            .world()
            .get::<MarkdownEditorPanel>(panel)
            .unwrap()
            .mode,
        MarkdownMode::Reading
    );
    assert!(h.app.world().get::<Reveal<TextOpenState>>(panel).is_none());

    // Source opens at a line/column and reports the byte offset.
    h.app
        .world_mut()
        .get_mut::<MarkdownEditorPanel>(panel)
        .unwrap()
        .mode = MarkdownMode::Source;
    h.draw(panel);
    h.app
        .world_mut()
        .entity_mut(panel)
        .insert(Reveal(TextOpenState {
            cursor: Some(TextPosition::LineColumn { line: 1, column: 1 }),
            ..Default::default()
        }));
    h.draw(panel);
    assert!(h.app.world().get::<Reveal<TextOpenState>>(panel).is_none());
    assert_eq!(
        h.selection(panel),
        5..5,
        "after 'one\\n' plus one character"
    );
    assert_eq!(h.content(handle), "one\ntwo\nthree");
}

#[test]
fn preview_follows_shared_revisions_and_rejects_stale_edits() {
    let mut h = Headless::new();
    let source = MemorySource::new("shared.md", TextBuffer::from("first"));
    let (editor, handle) = h.open_source(
        source.clone(),
        ViewerId::of::<MarkdownEditorPanel>(),
        Target::default(),
    );
    let (preview, _) = h.open_source(source, ViewerId::of::<MarkdownPanel>(), Target::New);

    h.draw(editor);
    h.draw(editor);
    h.draw(preview);
    assert!(h.has_text("first"));
    assert_eq!(
        h.app
            .world()
            .get::<MarkdownPanel>(preview)
            .unwrap()
            .state
            .shown
            .as_ref()
            .unwrap()
            .revision,
        0
    );

    // A Live edit advances the shared document; the preview's cached view is
    // stale until its next draw, then shows the new revision.
    h.type_text(editor, "second ");
    assert_eq!(h.content(handle), "second first");
    let revision = h.revision(handle);
    assert_eq!(revision, 1);
    assert_eq!(
        h.app
            .world()
            .get::<MarkdownPanel>(preview)
            .unwrap()
            .state
            .shown
            .as_ref()
            .unwrap()
            .revision,
        0,
        "preview state updates when it draws"
    );
    h.draw(preview);
    assert_eq!(
        h.app
            .world()
            .get::<MarkdownPanel>(preview)
            .unwrap()
            .state
            .shown
            .as_ref()
            .unwrap()
            .revision,
        revision
    );
    assert!(h.has_text("second first"));

    // An edit made against an old revision is refused and changes nothing.
    let stale = h.app.world_mut().bedtime_mut().edit_document(
        handle,
        0,
        BufferEdit::new(0..0, "stale "),
        EditOptions::new("Stale"),
    );
    assert!(matches!(
        stale,
        Err(bedtime_workbench::DocumentError::StaleRevision { .. })
    ));
    assert_eq!(h.content(handle), "second first");
    assert_eq!(h.revision(handle), revision);

    // An external edit at the current revision advances it and the preview
    // picks it up on its next draw.
    h.app
        .world_mut()
        .bedtime_mut()
        .edit_document(
            handle,
            revision,
            BufferEdit::new(0..0, "external "),
            EditOptions::new("External"),
        )
        .unwrap();
    assert_eq!(h.content(handle), "external second first");
    assert_eq!(h.revision(handle), revision + 1);
    h.draw(preview);
    assert_eq!(
        h.app
            .world()
            .get::<MarkdownPanel>(preview)
            .unwrap()
            .state
            .shown
            .as_ref()
            .unwrap()
            .revision,
        revision + 1
    );
    assert!(h.has_text("external second first"));
}

#[test]
fn preview_waits_for_pending_colours_before_rebuilding() {
    let mut h = Headless::new();
    let (preview, handle) = h.open("waiting.md", "first", ViewerId::of::<MarkdownPanel>());
    h.draw(preview);
    assert_eq!(
        h.app
            .world()
            .get::<MarkdownPanel>(preview)
            .unwrap()
            .state
            .shown
            .as_ref()
            .unwrap()
            .revision,
        0
    );

    // An edit while the document's analysis is still pending keeps the old
    // rendered revision until the colour wait elapses.
    let (mut session, _worker) = AnalysisSession::with_worker();
    session.request(Arc::new(String::from("first")), 0, "rust", None);
    let document = h
        .app
        .world()
        .get::<DocumentReference>(preview)
        .unwrap()
        .document();
    h.app
        .world_mut()
        .entity_mut(document.entity())
        .insert(DocumentSyntax { session });
    h.app
        .world_mut()
        .bedtime_mut()
        .edit_document(
            handle,
            0,
            BufferEdit::new(0..0, "new "),
            EditOptions::new("Edit"),
        )
        .unwrap();
    assert_eq!(h.revision(handle), 1);

    h.draw(preview);
    let panel = h.app.world().get::<MarkdownPanel>(preview).unwrap();
    assert_eq!(panel.state.shown.as_ref().unwrap().revision, 0);
    assert!(panel.state.waiting_since.is_some());

    h.advance(WAIT_FOR_COLOURS + 0.01);
    h.draw(preview);
    let panel = h.app.world().get::<MarkdownPanel>(preview).unwrap();
    assert_eq!(panel.state.shown.as_ref().unwrap().revision, 1);
    assert!(panel.state.waiting_since.is_none());
    assert!(h.has_text("new first"));
}

#[test]
fn clicking_rendered_text_enters_live_editing_at_the_source_offset() {
    let mut h = Headless::new();
    let (panel, handle) = h.open(
        "click.md",
        "first\n\nsecond paragraph\n",
        ViewerId::of::<MarkdownEditorPanel>(),
    );
    h.draw(panel);
    h.draw(panel);

    let second = h
        .widget("second paragraph", Some(egui::accesskit::Role::Label))
        .bounds
        .expect("rendered text bounds");
    h.click_at(panel, egui::pos2(second.left() + 1.0, second.center().y));
    h.type_text(panel, "X");
    assert_eq!(h.content(handle), "first\n\nXsecond paragraph\n");
    assert_eq!(h.selection(panel), 8..8);

    h.undo(panel);
    assert_eq!(h.content(handle), "first\n\nsecond paragraph\n");
}

#[test]
fn two_markdown_editors_share_document_text_and_undo_history() {
    let mut h = Headless::new();
    let source = MemorySource::new("shared.md", TextBuffer::from("alpha"));
    let (one, handle) = h.open_source(
        source.clone(),
        ViewerId::of::<MarkdownEditorPanel>(),
        Target::default(),
    );
    let (two, _) = h.open_source(source, ViewerId::of::<MarkdownEditorPanel>(), Target::New);

    h.draw(one);
    h.draw(one);
    h.type_text(one, "one ");
    assert_eq!(h.content(handle), "one alpha");
    assert_eq!(h.revision(handle), 1);

    h.draw(two);
    h.draw(two);
    h.type_text(two, "two ");
    assert_eq!(h.content(handle), "two one alpha");
    assert_eq!(h.revision(handle), 2);

    // The second view's undo reverts its edit; the first view's undo then
    // reverts the edit made in the other view.
    h.undo(two);
    assert_eq!(h.content(handle), "one alpha");
    h.draw(one);
    assert!(h.has_text("one alpha"));
    h.undo(one);
    assert_eq!(h.content(handle), "alpha");
    assert_eq!(h.revision(handle), 4);
}

#[test]
fn table_tab_selects_the_next_cell_and_typing_only_replaces_its_contents() {
    let mut h = Headless::new();
    let original = "| Name | Value |\r\n| :--- | ----: |\r\n| héllo | yes |\r\n";
    let (panel, handle) = h.open("notes.md", original, ViewerId::of::<MarkdownEditorPanel>());
    h.draw(panel);
    h.draw(panel);
    let bounds = h.widget("héllo", None).bounds.unwrap();
    h.click_at(panel, bounds.center());
    assert_eq!(h.revision(handle), 0);
    h.key(panel, egui::Key::Tab, egui::Modifiers::NONE);
    assert_eq!(&original[h.selection(panel)], "yes");
    assert_eq!(h.revision(handle), 0);
    h.type_text(panel, "no");
    assert_eq!(h.content(handle), original.replace("yes", "no"));
    h.undo(panel);
    assert_eq!(h.content(handle), original);
}

#[test]
fn rendered_tasks_toggle_without_reformatting_the_list() {
    let mut h = Headless::new();
    let original = "# Notes\r\n\r\n* [ ] first  \r\n* [X] second\r\n";
    let (panel, handle) = h.open("notes.md", original, ViewerId::of::<MarkdownEditorPanel>());
    h.draw(panel);
    h.draw(panel);
    let first = h.widget("first", None).bounds.unwrap();
    let size = egui::TextStyle::Body.resolve(&h.ctx.global_style()).size;
    h.click_at(
        panel,
        egui::pos2(first.left() - 0.9 * size, first.center().y),
    );
    assert_eq!(h.content(handle), original.replacen("[ ]", "[x]", 1));
    h.undo(panel);
    assert_eq!(h.content(handle), original);
}

#[test]
fn live_paste_keeps_the_selection_as_the_link_label() {
    let mut h = Headless::new();
    let (panel, handle) = h.open("notes.md", "naïve", ViewerId::of::<MarkdownEditorPanel>());
    h.draw(panel);
    h.select_all(panel);
    h.pass(
        panel,
        vec![egui::Event::Paste("https://example.org/".into())],
    );
    assert_eq!(h.content(handle), "[naïve](https://example.org/)");
    h.undo(panel);
    assert_eq!(h.content(handle), "naïve");
}

#[test]
fn unicode_typing_formatting_and_undo_preserve_utf8_boundaries() {
    let mut h = Headless::new();
    let original = "héllo 🌍 wörld";
    let (panel, handle) = h.open(
        "unicode.md",
        original,
        ViewerId::of::<MarkdownEditorPanel>(),
    );
    h.draw(panel);
    h.draw(panel);

    let typed = "é🙂 ";
    h.type_text(panel, typed);
    assert_eq!(h.content(handle), format!("{typed}{original}"));
    let selection = h.selection(panel);
    assert_eq!(selection, typed.len()..typed.len());
    let full = format!("{typed}{original}");
    assert!(full.is_char_boundary(selection.end));
    h.undo(panel);
    assert_eq!(h.content(handle), original);

    h.select_all(panel);
    assert_eq!(h.selection(panel), 0..original.len());
    h.click_button(panel, "Bold");
    let bold = format!("**{original}**");
    assert_eq!(h.content(handle), bold);
    let selection = h.selection(panel);
    assert_eq!(selection, 2..2 + original.len());
    assert!(bold.is_char_boundary(selection.start));
    assert!(bold.is_char_boundary(selection.end));

    h.click_button(panel, "Italic");
    let nested = format!("***{original}***");
    assert_eq!(h.content(handle), nested);
    let selection = h.selection(panel);
    assert_eq!(selection, 3..3 + original.len());
    assert!(nested.is_char_boundary(selection.start));
    assert!(nested.is_char_boundary(selection.end));

    h.undo(panel);
    assert_eq!(h.content(handle), bold);
    h.undo(panel);
    assert_eq!(h.content(handle), original);
}

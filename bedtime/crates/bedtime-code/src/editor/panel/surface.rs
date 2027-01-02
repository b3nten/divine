//! A different layout for a text editor, without a second editing engine.
//! The layout owns hit testing and painting. The panel still owns navigation,
//! selection, search, composition, the document journal and typing groups.
use super::*;

impl EditorPanel {
    /// Return from a different layout to the source editor at the same caret.
    pub fn resume_source(&mut self) {
        self.view.reveal_selection = true;
    }

    /// Don't dispatch source-editor actions while another layout is visible.
    pub fn suspend_input(&mut self) {
        self.view.focused = false;
        self.focused = false;
    }
}

pub(super) type Layout<'a> =
    dyn FnMut(&mut egui::Ui, &mut TextSurface<'_>) -> Result<(), EditorError> + 'a;

/// Like `draw_editor`, with a custom, single-selection presentation.
pub fn draw_text_surface(
    ui: &mut egui::Ui,
    world: &mut World,
    context: &UiContext<'_>,
    panel: Entity,
    mut layout: impl FnMut(&mut egui::Ui, &mut TextSurface<'_>) -> Result<(), EditorError>,
) {
    if let Err(error) = draw_inner(ui, world, context, panel, Some(&mut layout)) {
        world
            .bedtime_mut()
            .notify(Notification::warning(error.to_string()));
    }
}

pub struct TextSurface<'a> {
    pub id: egui::Id,
    pub reveal: Option<Navigation>,
    view: &'a mut EditorView,
    session: &'a mut dyn TextSession,
    snapshot: TextSnapshot,
}

pub(super) fn show(
    ui: &mut egui::Ui,
    id: egui::Id,
    session: &mut dyn TextSession,
    view: &mut EditorView,
    layout: &mut Layout<'_>,
) -> Result<(), EditorError> {
    // Source-specific commands and invisible carets must never edit text
    // outside the visible selection. Layout handles its own visual rows.
    view.focused = false;
    view.clear_others();
    view.queued.clear();
    view.folding = Default::default();
    let settings = view.settings.clone();
    view.settings.auto_close = false;
    view.settings.smart_indent = false;
    view.settings.wrap = false;
    let result = (|| {
        let (snapshot, reveal) = view.prepare(ui, id, session)?;
        let mut surface = TextSurface {
            id,
            reveal,
            snapshot,
            session,
            view,
        };
        ui.ctx().register_text_input(id);
        if surface.focused(ui) {
            surface.view.lock_focus(ui, id);
        } else {
            surface.session.end_undo_group();
            if surface.view.is_composing() {
                surface.view.cancel_composition(surface.session, id);
            }
        }
        let result = layout(ui, &mut surface);
        surface.view.observed_revision = Some(surface.snapshot.revision);
        result
    })();
    view.settings = settings;
    result
}

impl TextSurface<'_> {
    pub fn focused(&self, ui: &egui::Ui) -> bool {
        ui.memory(|m| m.has_focus(self.id)) && ui.input(|i| i.focused) && ui.is_enabled()
    }
    pub fn writable(&self) -> bool {
        !self.view.settings.read_only
    }
    pub fn snapshot(&self) -> &TextSnapshot {
        &self.snapshot
    }
    pub fn selection(&self) -> TextSelection {
        self.view.selection
    }
    pub fn preedit(&self) -> Option<&str> {
        self.view.composition.as_ref().map(|c| c.text.as_str())
    }
    pub fn select(&mut self, anchor: usize, head: usize) -> Result<(), EditorError> {
        let selection = TextSelection::new(&self.snapshot.text, anchor, head)?;
        if self.view.is_composing() {
            self.view.cancel_composition(self.session, self.id);
        }
        self.session.end_undo_group();
        self.view.selection = selection;
        self.view.preferred_column = None;
        self.view.upstream = false;
        Ok(())
    }
    /// Apply one structural edit as its own undo step. Selection offsets
    /// refer to the resulting document, not the old one.
    pub fn replace(
        &mut self,
        edit: TextEdit,
        anchor: usize,
        head: usize,
    ) -> Result<(), EditorError> {
        if !self.writable() || self.view.is_composing() {
            return Ok(());
        }
        self.session.end_undo_group();
        let result = self.session.edit(self.snapshot.revision, edit);
        self.session.end_undo_group();
        result?;
        self.snapshot = self.session.snapshot()?;
        self.select(anchor, head)
    }
    /// Forward unhandled input to the editor (including clipboard, grapheme
    /// movement/deletion, typing, IME, undo and redo).
    pub fn event(&mut self, ui: &egui::Ui, event: &egui::Event) -> Result<bool, EditorError> {
        let line = ui.text_style_height(&egui::TextStyle::Body);
        let page = (ui.available_height() / line).max(1.) as usize;
        self.view.handle_event(
            ui,
            self.id,
            self.session,
            &mut self.snapshot,
            event,
            ui.input(|i| i.time),
            page,
        )
    }
}

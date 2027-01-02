//! Live Markdown: edit the original bytes under a rendered document.
//! Only the block containing the caret (and blocks intersecting a selection)
//! needs a source layout. Never turn the rendered tree back into Markdown.
mod active;
mod details;
mod document;
mod grid;
mod images;
mod toolbar;

use crate::{
    Block, MarkdownEditorPanel,
    commands::{self, Change, Command},
};
use bedtime_code::{
    editor::{EditorError, TextEdit, TextSnapshot, TextSurface, draw_text_surface, word_at},
    syntax::{DocumentSyntax, Observation},
};
use bedtime_ui::{CaretAnimation, UiContext, egui, markdown::MarkdownView, theme::SyntaxRole};
use bedtime_workbench::{BedtimeWorldExt, Clipboard, DocumentReference};
use bevy::prelude::*;
use std::{ops::Range, path::PathBuf};

pub(super) fn install(app: &mut App) {
    toolbar::install(app);
}
pub(super) use toolbar::toolbar;

#[derive(Default)]
pub(crate) struct LiveState {
    pub(super) reveal: bool,
    pub(super) anchor: Option<String>,
    detail_for: Option<(u64, usize)>,
    detail: Option<details::Detail>,
    detail_edit: Option<(u64, Change)>,
    pending: Option<Command>,
    events: Vec<egui::Event>,
    paste: bool,
    writable: bool,
    keyboard: bool,
    in_table: bool,
    document: Option<bedtime_workbench::DocumentId>,
    page: Option<Page>,
    editing: bool,
    drag: Option<usize>,
    caret: CaretAnimation,
    lines: Option<active::LineMap>,
    preferred_x: Option<f32>,
    folded: std::collections::HashSet<String>,
}

struct Page {
    revision: u64,
    source: String,
    view: MarkdownView,
    parts: Vec<Part>,
    coloured: bool,
    colours: Vec<(Range<usize>, SyntaxRole)>,
    measure: (f32, f32),
}

struct Part {
    // Excludes the final line terminator: the next part owns the position
    // after it. Even an empty line has a clickable, zero-length range.
    range: Range<usize>,
    block: Option<usize>,
    height: Option<f32>,
}

impl Page {
    fn new(snapshot: &TextSnapshot) -> Self {
        let source = snapshot.text.range_text(0..snapshot.text.len());
        let mut view = MarkdownView::new_mapped(&source);
        view.images = true;
        let mut parts = Vec::new();
        for segment in &view.source_map().unwrap().segments {
            let range = segment.range.clone();
            let content = &source[range.clone()];
            let end = range.start
                + content
                    .strip_suffix("\r\n")
                    .or_else(|| content.strip_suffix(['\n', '\r']))
                    .unwrap_or(content)
                    .len();
            parts.push(Part {
                range: range.start..end,
                block: segment.block,
                height: None,
            });
        }
        if source.is_empty() || source.ends_with(['\n', '\r']) {
            parts.push(Part {
                range: source.len()..source.len(),
                block: None,
                height: None,
            });
        }
        Self {
            revision: snapshot.revision,
            source,
            view,
            parts,
            coloured: false,
            colours: vec![],
            measure: (0., 0.),
        }
    }
    // Typing usually leaves most of a document alone. Keep measurements for
    // unchanged blocks on either side, without relying on shifted byte offsets.
    fn reuse_heights(&mut self, old: &Self) {
        self.measure = old.measure;
        let unchanged = |a: &Part, b: &Part| {
            let kind = |page: &Self, part: &Part| {
                part.block
                    .map(|index| std::mem::discriminant(&page.view.markdown().blocks[index]))
            };
            kind(self, a) == kind(old, b)
                && self.source[a.range.clone()] == old.source[b.range.clone()]
        };
        let prefix = self
            .parts
            .iter()
            .zip(&old.parts)
            .take_while(|(a, b)| unchanged(a, b))
            .count();
        let suffix = self.parts[prefix..]
            .iter()
            .rev()
            .zip(old.parts[prefix..].iter().rev())
            .take_while(|(a, b)| unchanged(a, b))
            .count();
        for (new, old) in self.parts.iter_mut().zip(&old.parts).take(prefix) {
            new.height = old.height;
        }
        for (new, old) in self
            .parts
            .iter_mut()
            .rev()
            .zip(old.parts.iter().rev())
            .take(suffix)
        {
            new.height = old.height;
        }
    }
    fn block(&self, at: usize) -> Option<&Block> {
        let i = self
            .parts
            .partition_point(|part| part.range.start <= at)
            .checked_sub(1)?;
        self.view.markdown().blocks.get(self.parts[i].block?)
    }
    fn colour(&mut self, analysis: &Observation) {
        if !self.coloured {
            self.colours = analysis
                .highlights
                .iter()
                .filter_map(|h| Some((h.range.clone(), SyntaxRole::of_capture(&h.capture)?)))
                .collect();
            self.view.colour(&self.colours);
            self.coloured = true;
        }
    }
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    world: &mut World,
    context: &UiContext<'_>,
    panel: Entity,
) -> Option<String> {
    let doc = world.get::<DocumentReference>(panel)?.document();
    let rev = world.bedtime().inspect_document(doc).ok()?.revision;
    let analysis = world
        .get::<DocumentSyntax>(doc.entity())
        .and_then(|d| d.at(rev))
        .cloned();
    let base = world
        .bedtime()
        .holder_file(panel)
        .and_then(|file| file.parent().map(PathBuf::from));
    let mut state = std::mem::take(&mut world.get_mut::<MarkdownEditorPanel>(panel)?.live);
    if state.document != Some(doc) {
        state = LiveState {
            document: Some(doc),
            ..default()
        };
    }
    if std::mem::take(&mut state.paste)
        && let Some(text) = world
            .get_resource_mut::<Clipboard>()
            .and_then(|mut c| c.read_text().ok())
    {
        state.events.push(egui::Event::Paste(text));
    }
    let appearance = *world.resource::<crate::settings::Appearance>();
    let mut link = None;
    draw_text_surface(ui, world, context, panel, |ui, surface| {
        state.keyboard = surface.focused(ui) && surface.preedit().is_none();
        state.writable = surface.writable() && surface.preedit().is_none();
        state.reveal |= surface
            .reveal
            .as_ref()
            .is_some_and(|nav| nav.selection.is_some());
        let mut page = state.page.take();
        if page
            .as_ref()
            .is_some_and(|p| p.revision != surface.snapshot().revision)
        {
            state.drag = None;
        }
        state.input(ui, surface, page.as_ref())?;
        let snapshot = surface.snapshot();
        if crate::large_document(&snapshot.text) {
            // A large paste crossed the threshold after the panel chose its mode.
            ui.ctx().request_repaint();
            return Ok(());
        }
        if page
            .as_ref()
            .is_none_or(|p| p.revision != snapshot.revision)
        {
            let mut fresh = Page::new(snapshot);
            if let Some(old) = &page {
                fresh.reuse_heights(old);
            }
            page = Some(fresh);
            ui.ctx().request_repaint();
        }
        let mut page = page.unwrap();
        if rev == page.revision
            && let Some(analysis) = &analysis
        {
            page.colour(analysis);
        }
        page.view.base = base.clone();
        if let Some(anchor) = state.anchor.take() && let Some(part) = page.parts.iter().find(|p| {
            matches!(p.block.map(|i|&page.view.markdown().blocks[i]), Some(Block::Heading{anchor:a,..}) if a == &anchor)
        }) {
            surface.select(part.range.start, part.range.start)?;
            state.reveal = true;
        }
        state.in_table = matches!(
            page.block(surface.selection().head()),
            Some(Block::Table { .. })
        );
        state.editing |=
            state.reveal || page.source.is_empty() || !surface.selection().range().is_empty();
        let head = surface.selection().head();
        let detail_for = state.editing.then_some((page.revision, head));
        if state.detail_for != detail_for {
            state.detail_for = detail_for;
            state.detail = detail_for.and_then(|(_, head)| page.detail(head));
            ui.ctx().request_repaint();
        }
        for style in [egui::TextStyle::Body, egui::TextStyle::Monospace] {
            if let Some(font) = ui.style_mut().text_styles.get_mut(&style) {
                font.size *= appearance.scale;
            }
        }
        link = state.document(ui, context, surface, &mut page, appearance.measure)?;
        state.page = Some(page);
        Ok(())
    });
    world.get_mut::<MarkdownEditorPanel>(panel)?.live = state;
    link
}

fn apply(surface: &mut TextSurface<'_>, change: Change) -> Result<(), EditorError> {
    let Change {
        range,
        text,
        anchor,
        head,
    } = change;
    if surface.snapshot().text.range_text(range.clone()) == text {
        return surface.select(anchor, head);
    }
    surface.replace(
        TextEdit {
            range,
            replacement: text,
        },
        anchor,
        head,
    )
}

impl LiveState {
    fn input(
        &mut self,
        ui: &mut egui::Ui,
        surface: &mut TextSurface<'_>,
        page: Option<&Page>,
    ) -> Result<(), EditorError> {
        if let Some((revision, change)) = self.detail_edit.take()
            && self.writable
            && revision == surface.snapshot().revision
        {
            apply(surface, change)?;
            self.reveal = true;
            ui.memory_mut(|m| m.request_focus(surface.id));
        }
        if let Some(command) = self.pending.take()
            && self.writable
        {
            self.command(surface, page, command)?;
            self.reveal = true;
            ui.memory_mut(|m| m.request_focus(surface.id));
        }
        for event in std::mem::take(&mut self.events) {
            self.reveal |= self.event(ui, surface, page, &event)?;
            ui.memory_mut(|m| m.request_focus(surface.id));
        }
        if !surface.focused(ui) {
            return Ok(());
        }
        let events = ui.input(|i| i.events.clone());
        let mut handled = vec![false; events.len()];
        for (index, event) in events.iter().enumerate() {
            if self.event(ui, surface, page, event)? {
                handled[index] = true;
                self.reveal = true;
            }
        }
        ui.input_mut(|i| {
            let mut consumed = handled.into_iter();
            i.events.retain(|_| !consumed.next().unwrap_or(false));
        });
        Ok(())
    }
    fn command(
        &self,
        surface: &mut TextSurface<'_>,
        page: Option<&Page>,
        command: Command,
    ) -> Result<bool, EditorError> {
        let snapshot = surface.snapshot();
        let text;
        let source = if let Some(page) = page.filter(|p| p.revision == snapshot.revision) {
            &page.source
        } else {
            text = snapshot.text.range_text(0..snapshot.text.len());
            &text
        };
        let selection = surface.selection();
        if let Some(change) = commands::apply(source, selection.anchor(), selection.head(), command)
        {
            apply(surface, change)?;
            return Ok(true);
        }
        Ok(false)
    }
    fn event(
        &mut self,
        ui: &egui::Ui,
        surface: &mut TextSurface<'_>,
        page: Option<&Page>,
        event: &egui::Event,
    ) -> Result<bool, EditorError> {
        let sel = surface.selection();
        let head = sel.head();
        let page = page.filter(|p| p.revision == surface.snapshot().revision);
        if surface.preedit().is_none() {
            if let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } = event
                && !modifiers.command
                && !modifiers.alt
                && !modifiers.ctrl
            {
                use egui::Key;
                if matches!(key, Key::ArrowUp | Key::ArrowDown) {
                    if let Some(map) = &self.lines
                        && map.revision == surface.snapshot().revision
                        && (map.range.start..=map.range.end).contains(&head)
                        && let Some(next) =
                            map.vertical(head, *key == Key::ArrowDown, &mut self.preferred_x)
                    {
                        surface.select(if modifiers.shift { sel.anchor() } else { next }, next)?;
                        return Ok(true);
                    }
                } else {
                    self.preferred_x = None;
                }
                let table = matches!(page.and_then(|p| p.block(head)), Some(Block::Table { .. }));
                let command = match key {
                    Key::Enter if modifiers.shift => Some(Command::HardBreak),
                    Key::Enter => Some(Command::Enter),
                    Key::Backspace if sel.range().is_empty() => Some(Command::Backspace),
                    Key::Tab if table && modifiers.shift => Some(Command::PreviousCell),
                    Key::Tab if table => Some(Command::NextCell),
                    Key::Tab if modifiers.shift => Some(Command::Outdent),
                    Key::Tab => Some(Command::Indent),
                    _ => None,
                };
                if surface.writable()
                    && let Some(command) = command
                    && self.command(surface, page, command)?
                {
                    return Ok(true);
                }
            }
            if let egui::Event::Paste(url) = event
                && surface.writable()
                && !sel.range().is_empty()
                && let Some(page) = page
                && !matches!(page.block(head), Some(Block::Code(_)))
                && (url.starts_with("https://") || url.starts_with("http://"))
                && !url.contains(['<', '>'])
                && !url.contains(char::is_whitespace)
                && let label = &page.source[sel.range()]
                && !label.contains(['\n', '\r', '[', ']'])
                && !label.contains("://")
            {
                let text = if url.contains(['(', ')']) {
                    format!("[{label}](<{url}>)")
                } else {
                    format!("[{label}]({url})")
                };
                let head = sel.range().start + text.len();
                surface.replace(
                    TextEdit {
                        range: sel.range(),
                        replacement: text,
                    },
                    head,
                    head,
                )?;
                return Ok(true);
            }
        }
        surface.event(ui, event)
    }
}

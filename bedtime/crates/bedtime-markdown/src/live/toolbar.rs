//! The mode switcher and Live formatting controls share one floating bar.
//! Keep the complete command menu available even in a narrow split.
use super::LiveState;
use crate::commands::Command;
use crate::{MarkdownEditorPanel, MarkdownMode, icons};
use bedtime_ui::{
    Button, ContextMenuExt as _, Control, Floating, IconKey, MenuButton, MenuItem, Separator,
    Space, Submenu, Tip, UiFrame, egui, icons as ui_icons,
};
use bedtime_workbench::{
    Action, ActionAppExt, ActionHandler, ActionInvocation, ActionResult, Handler, KeyChord,
    Modifiers,
};
use bevy::input::keyboard::KeyCode;
use bevy::prelude::*;

pub(crate) fn toolbar(
    frame: &mut UiFrame<'_>,
    rect: egui::Rect,
    panel: Entity,
    editor: &mut MarkdownEditorPanel,
    formatting: bool,
    composing: bool,
) {
    if rect.height() <= 16. || rect.width() <= 16. {
        return;
    }
    // Floating insets the area by 8pt and the frame by another 4pt per side.
    let slots = ((rect.width() - 24.) / (Control::height(frame.ui) + 2.)).floor() as usize;
    Floating::new(("markdown.tools", panel), rect, egui::Align2::CENTER_BOTTOM).show(
        frame,
        |frame| {
            let mode = &mut editor.mode;
            if slots < 4 {
                let icon = match mode {
                    MarkdownMode::Live => icons::PENCIL,
                    MarkdownMode::Source => ui_icons::CODE,
                    MarkdownMode::Reading => icons::BOOK,
                };
                MenuButton::new(Button::icon_only(icon, "Markdown mode").ghost())
                    .show(frame.ui, |ui| {
                        for option in MarkdownMode::ALL {
                            if ui
                                .add_enabled(!composing, MenuItem::new(option.label()))
                                .clicked()
                            {
                                *mode = option;
                            }
                        }
                    })
                    .tip(mode.label());
            } else {
                for (option, icon) in [
                    (MarkdownMode::Live, icons::PENCIL),
                    (MarkdownMode::Source, ui_icons::CODE),
                    (MarkdownMode::Reading, icons::BOOK),
                ] {
                    let selected = *mode == option;
                    let response = frame.floating_toggle(icon, option.label(), selected);
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::RadioButton,
                            !composing,
                            selected,
                            option.label(),
                        )
                    });
                    if response.clicked() && !composing {
                        *mode = option;
                    }
                }
            }
            if *mode == MarkdownMode::Live && formatting && slots >= 2 {
                let live = &mut editor.live;
                let slots = slots - if slots < 4 { 1 } else { 3 };
                if slots > 1 {
                    frame.ui.separator();
                }
                // Budget one slot for the divider and one for the overflow menu.
                let mut quick = slots.saturating_sub(2);
                if live.detail.is_some() && quick > 0 {
                    live.detail_menu(frame.ui);
                    quick -= 1;
                }
                if !live.writable {
                    frame.ui.disable();
                }
                for (icon, label, command) in [
                    (icons::BOLD, "Bold", Command::Bold),
                    (icons::ITALIC, "Italic", Command::Italic),
                    (icons::STRIKE, "Strikethrough", Command::Strike),
                    (icons::INLINE, "Inline code", Command::InlineCode),
                    (icons::LINK, "Link", Command::Link),
                ]
                .into_iter()
                .take(quick)
                {
                    if frame.floating_button(icon, label).clicked() {
                        live.pending = Some(command);
                    }
                }
                if quick >= 8 + usize::from(live.in_table) {
                    menu(frame, live, icons::HEADING, "Heading", heading_items);
                    menu(frame, live, icons::LIST, "List", list_items);
                    menu(frame, live, ui_icons::PLUS, "Insert", insert_items);
                    if live.in_table {
                        menu(frame, live, icons::TABLE, "Table", table_items);
                    }
                }
                menu(frame, live, icons::MORE, "Format", format_items);
            }
        },
    );
}

fn menu(
    frame: &mut UiFrame<'_>,
    live: &mut LiveState,
    icon: IconKey,
    label: &str,
    items: fn(&mut egui::Ui, &mut LiveState),
) {
    frame.ui.push_id(label, |ui| {
        MenuButton::new(Button::icon_only(icon, label).ghost())
            .min_width(180.)
            .show(ui, |ui| items(ui, live))
            .tip(label);
    });
}
fn heading_items(ui: &mut egui::Ui, live: &mut LiveState) {
    let writable = live.writable;
    command_item_enabled(ui, live, "Paragraph", Command::Heading(0), writable);
    ui.add(Separator::new().space(Space::Xs));
    for level in 1..=6 {
        let label = format!("Heading {level}");
        command_item_enabled(ui, live, &label, Command::Heading(level), writable);
    }
}

fn list_items(ui: &mut egui::Ui, live: &mut LiveState) {
    let writable = live.writable;
    command_item_enabled(ui, live, "Bullet List", Command::Bullet, writable);
    command_item_enabled(ui, live, "Numbered List", Command::Ordered, writable);
    command_item_enabled(ui, live, "Task List", Command::Task, writable);
    ui.add(Separator::new().space(Space::Xs));
    command_item_enabled(ui, live, "Toggle Task", Command::ToggleTask, writable);
}

fn insert_items(ui: &mut egui::Ui, live: &mut LiveState) {
    let writable = live.writable;
    let in_table = live.in_table;
    command_item_enabled(ui, live, "Image", Command::Image, writable);
    command_item_enabled(ui, live, "Code Block", Command::Fence, writable);
    command_item_enabled(ui, live, "Quote", Command::Quote, writable);
    command_item_enabled(ui, live, "Horizontal Rule", Command::Rule, writable);
    ui.add(Separator::new().space(Space::Xs));
    let table = if in_table { "Format Table" } else { "Table" };
    command_item_enabled(ui, live, table, Command::Table, writable);
}

fn table_items(ui: &mut egui::Ui, live: &mut LiveState) {
    let writable = live.writable;
    let in_table = live.in_table;
    let enabled = writable && in_table;
    command_item_enabled(ui, live, "Previous Cell", Command::PreviousCell, enabled);
    command_item_enabled(ui, live, "Next Cell", Command::NextCell, enabled);
    ui.add(Separator::new().space(Space::Xs));
    command_item_enabled(ui, live, "Add Row Below", Command::AddRow, enabled);
    command_item_enabled(ui, live, "Delete Row", Command::RemoveRow, enabled);
    command_item_enabled(ui, live, "Add Column Right", Command::AddColumn, enabled);
    command_item_enabled(ui, live, "Delete Column", Command::RemoveColumn, enabled);
    ui.add(Separator::new().space(Space::Xs));
    command_item_enabled(ui, live, "Align Left", Command::AlignLeft, enabled);
    command_item_enabled(ui, live, "Align Center", Command::AlignCenter, enabled);
    command_item_enabled(ui, live, "Align Right", Command::AlignRight, enabled);
    ui.add(Separator::new().space(Space::Xs));
    command_item_enabled(ui, live, "Format Table", Command::Table, writable);
}

fn format_items(ui: &mut egui::Ui, live: &mut LiveState) {
    let writable = live.writable;
    let in_table = live.in_table;
    command_item_enabled(ui, live, "Bold", Command::Bold, writable);
    command_item_enabled(ui, live, "Italic", Command::Italic, writable);
    command_item_enabled(ui, live, "Strikethrough", Command::Strike, writable);
    command_item_enabled(ui, live, "Inline Code", Command::InlineCode, writable);
    command_item_enabled(ui, live, "Link", Command::Link, writable);
    ui.add(Separator::new().space(Space::Xs));
    Submenu::new("Heading").show(ui, |ui| heading_items(ui, live));
    Submenu::new("List").show(ui, |ui| list_items(ui, live));
    Submenu::new("Insert").show(ui, |ui| insert_items(ui, live));
    if in_table {
        Submenu::new("Table").show(ui, |ui| table_items(ui, live));
    }
    ui.add(Separator::new().space(Space::Xs));
    command_item_enabled(ui, live, "Indent", Command::Indent, writable);
    command_item_enabled(ui, live, "Outdent", Command::Outdent, writable);
}

fn command_item_enabled(
    ui: &mut egui::Ui,
    live: &mut LiveState,
    label: &str,
    command: Command,
    enabled: bool,
) {
    if ui.add_enabled(enabled, MenuItem::new(label)).clicked() {
        live.pending = Some(command);
    }
}

/// The right-click menu: clipboard commands, then the formatting commands.
pub(super) fn context_menu(response: &egui::Response, live: &mut LiveState) {
    response.context_menu_styled(|ui| {
        ui.set_min_width(210.0);
        let writable = live.writable;
        let primary = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        let cut = ui.add_enabled(
            writable,
            MenuItem::new("Cut").shortcut(format!("{primary}+X")),
        );
        if cut.clicked() {
            live.events.push(egui::Event::Cut);
        }
        let copy = ui.add(MenuItem::new("Copy").shortcut(format!("{primary}+C")));
        if copy.clicked() {
            live.events.push(egui::Event::Copy);
        }
        let paste = ui.add_enabled(
            writable,
            MenuItem::new("Paste").shortcut(format!("{primary}+V")),
        );
        if paste.clicked() {
            live.paste = true;
        }
        ui.add(Separator::new().space(Space::Xs));
        format_items(ui, live);
    });
}

trait MarkdownAction: Action {
    const COMMAND: Command;
}

macro_rules! markdown_actions {
    ($($name:ident => $command:expr, $key:literal, $label:literal, $keys:expr;)*) => {
        $(
            struct $name;
            impl Action for $name {
                const KEY: &'static str = $key;
                const LABEL: &'static str = $label;
                const DEFAULT_KEYS: &'static [KeyChord] = $keys;
            }
            impl MarkdownAction for $name {
                const COMMAND: Command = $command;
            }
        )*

        fn register_actions(app: &mut App) {
            $(app.register_action::<$name>();)*
        }

        fn insert_action_handlers(entity: &mut EntityCommands) {
            $(
                entity.insert(ActionHandler::<$name>::new(
                    Handler::new(queue::<$name>).available_when(available),
                ));
            )*
        }
    };
}

markdown_actions! {
    Bold => Command::Bold, "markdown.bold", "Bold",
        &[KeyChord::primary(KeyCode::KeyB)];
    Italic => Command::Italic, "markdown.italic", "Italic",
        &[KeyChord::primary(KeyCode::KeyI)];
    Strike => Command::Strike, "markdown.strike", "Strikethrough",
        &[KeyChord::new(
            Modifiers::PRIMARY.union(Modifiers::SHIFT),
            KeyCode::KeyX,
        )];
    InlineCode => Command::InlineCode, "markdown.inline_code", "Inline Code", &[];
    Paragraph => Command::Heading(0), "markdown.paragraph", "Paragraph", &[];
    Heading1 => Command::Heading(1), "markdown.heading_1", "Heading 1", &[];
    Heading2 => Command::Heading(2), "markdown.heading_2", "Heading 2", &[];
    Heading3 => Command::Heading(3), "markdown.heading_3", "Heading 3", &[];
    Heading4 => Command::Heading(4), "markdown.heading_4", "Heading 4", &[];
    Heading5 => Command::Heading(5), "markdown.heading_5", "Heading 5", &[];
    Heading6 => Command::Heading(6), "markdown.heading_6", "Heading 6", &[];
    Bullet => Command::Bullet, "markdown.bullet_list", "Bullet List", &[];
    Ordered => Command::Ordered, "markdown.ordered_list", "Numbered List", &[];
    Task => Command::Task, "markdown.task_list", "Task List", &[];
    Quote => Command::Quote, "markdown.quote", "Quote", &[];
    Fence => Command::Fence, "markdown.code_block", "Code Block", &[];
    Link => Command::Link, "markdown.link", "Link",
        &[KeyChord::primary(KeyCode::KeyK)];
    Image => Command::Image, "markdown.image", "Image", &[];
    Rule => Command::Rule, "markdown.rule", "Horizontal Rule", &[];
    Table => Command::Table, "markdown.table", "Table", &[];
    ToggleTask => Command::ToggleTask, "markdown.toggle_task", "Toggle Task", &[];
    Indent => Command::Indent, "markdown.indent", "Indent", &[];
    Outdent => Command::Outdent, "markdown.outdent", "Outdent", &[];
}

#[derive(Resource, Default)]
struct MarkdownToolbarInstalled;

/// Register the formatting actions and attach their handlers to new
/// Markdown editor panels.
pub(super) fn install(app: &mut App) {
    if app.world().contains_resource::<MarkdownToolbarInstalled>() {
        return;
    }
    app.init_resource::<MarkdownToolbarInstalled>();
    register_actions(app);
    app.add_observer(handle_actions);
}

fn handle_actions(add: On<Add<MarkdownEditorPanel>>, mut commands: Commands) {
    let mut entity = commands.entity(add.entity);
    insert_action_handlers(&mut entity);
}

fn available(world: &World, panel: Option<Entity>) -> bool {
    let Some(panel) = panel else {
        return false;
    };
    let Some(editor) = world.get::<MarkdownEditorPanel>(panel) else {
        return false;
    };
    let live = &editor.live;
    editor.mode == MarkdownMode::Live && live.keyboard && live.writable
}

fn queue<A: MarkdownAction>(world: &mut World, invocation: ActionInvocation) -> ActionResult {
    let panel = invocation.entity.ok_or("No Markdown editor is focused")?;
    let mut editor = world
        .get_mut::<MarkdownEditorPanel>(panel)
        .ok_or("No Markdown editor is focused")?;
    editor.live.pending = Some(A::COMMAND);
    Ok(())
}

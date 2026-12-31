//! Projections over Bevy UI. Text storage stays in Bevy's owned String.
use crate::{DynamicBuilder, ScriptMessage, ScriptMessages, graphics::Color};
use bevy::{
    picking::hover::Hovered as NativeHovered,
    prelude::{
        AlignItems, BackgroundColor as NativeBackground, Display, FlexDirection, FontSize,
        JustifyContent, MessageWriter, Node as NativeNode, On, PositionType, Query, Res,
        Text as NativeText, TextColor as NativeTextColor, TextFont as NativeFont, UiRect, Val,
        With,
    },
    ui::Pressed as NativePressed,
    ui_widgets::{Activate, Button as NativeButton},
};
use rust_cs::{CSharpPod, Error, PodBool, SharedValues, StringId};
use std::sync::{Arc, OnceLock};

#[repr(C)]
#[derive(Copy, Clone, CSharpPod)]
struct UiLength {
    pub value: f32,
    pub unit: u32,
}
impl From<Val> for UiLength {
    fn from(val: Val) -> Self {
        let (value, unit) = match val {
            Val::Auto => (0., 0),
            Val::Px(v) => (v, 1),
            Val::Percent(v) => (v, 2),
            _ => (0., u32::MAX),
        };
        Self { value, unit }
    }
}
impl UiLength {
    fn apply(self, val: &mut Val) {
        if !self.value.is_finite() {
            return;
        }
        *val = match self.unit {
            0 => Val::Auto,
            1 => Val::Px(self.value),
            2 => Val::Percent(self.value),
            _ => return,
        };
    }
}

#[repr(C)]
#[derive(Copy, Clone, CSharpPod)]
struct Node {
    pub width: UiLength,
    pub height: UiLength,
    pub left: UiLength,
    pub top: UiLength,
    pub gap: f32,
    pub padding: f32,
    pub column: PodBool,
    pub centered: PodBool,
    pub absolute: PodBool,
    pub hidden: PodBool,
}

fn pixels(value: Val) -> f32 {
    if let Val::Px(v) = value { v } else { 0. }
}
impl Node {
    fn read(node: &NativeNode) -> Self {
        Self {
            width: node.width.into(),
            height: node.height.into(),
            left: node.left.into(),
            top: node.top.into(),
            gap: pixels(node.row_gap),
            padding: pixels(node.padding.left),
            column: (node.flex_direction == FlexDirection::Column).into(),
            centered: (node.align_items == AlignItems::Center
                && node.justify_content == JustifyContent::Center)
                .into(),
            absolute: (node.position_type == PositionType::Absolute).into(),
            hidden: (node.display == Display::None).into(),
        }
    }
    fn apply(self, node: &mut NativeNode) {
        // Only overwrite simplified layout settings when the view changed.
        let old = Self::read(node);
        self.width.apply(&mut node.width);
        self.height.apply(&mut node.height);
        self.left.apply(&mut node.left);
        self.top.apply(&mut node.top);
        if self.gap != old.gap && self.gap.is_finite() {
            node.row_gap = Val::Px(self.gap);
            node.column_gap = node.row_gap;
        }
        if self.padding != old.padding && self.padding.is_finite() {
            node.padding = UiRect::all(Val::Px(self.padding));
        }
        if self.column != old.column {
            node.flex_direction = if self.column.get() {
                FlexDirection::Column
            } else {
                FlexDirection::Row
            };
        }
        if self.centered != old.centered {
            node.align_items = if self.centered.get() {
                AlignItems::Center
            } else {
                AlignItems::default()
            };
            node.justify_content = if self.centered.get() {
                JustifyContent::Center
            } else {
                JustifyContent::default()
            };
        }
        if self.absolute != old.absolute {
            node.position_type = if self.absolute.get() {
                PositionType::Absolute
            } else {
                PositionType::Relative
            };
        }
        if self.hidden != old.hidden {
            node.display = if self.hidden.get() {
                Display::None
            } else {
                Display::Flex
            };
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Text {
    pub value: StringId,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct TextFont {
    pub size: f32,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct TextColor {
    pub color: Color,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct BackgroundColor {
    pub color: Color,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Button {
    pub present: PodBool,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Hovered {
    pub value: PodBool,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Pressed {
    pub present: PodBool,
}

fn on_activate(
    event: On<Activate>,
    buttons: Query<(), With<NativeButton>>,
    registry: Res<ScriptMessages>,
    mut messages: MessageWriter<ScriptMessage>,
) {
    if buttons.contains(event.entity) {
        let message = registry
            .message("ButtonClick", event.entity.to_bits().to_le_bytes())
            .expect("ButtonClick is a generated single-entity message");
        messages.write(message);
    }
}

impl DynamicBuilder {
    /// Register native Bevy UI components and a ButtonClick message.
    /// Use DefaultPlugins with the ui feature for picking, widgets and rendering.
    pub fn register_ui(&mut self) -> Result<(), Error> {
        self.register_component_adapter_with_constructor::<NativeNode, Node>(
            Node::read,
            |node, view| view.apply(node),
            |view| {
                let mut node = NativeNode::default();
                view.apply(&mut node);
                node
            },
        )?;
        let store = Arc::new(OnceLock::<SharedValues>::new());
        let read = store.clone();
        let write = store.clone();
        let create = store.clone();
        self.register_component_adapter_with_constructor::<NativeText, Text>(
            move |text| Text {
                value: read
                    .get()
                    .unwrap()
                    .intern(&text.0)
                    .expect("shared string IDs exhausted"),
            },
            move |text, view| {
                if let Ok(value) = write.get().unwrap().resolve(view.value)
                    && text.0 != *value
                {
                    text.0 = value.to_string();
                }
            },
            move |view| {
                NativeText::new(
                    create
                        .get()
                        .unwrap()
                        .resolve(view.value)
                        .unwrap_or_default()
                        .to_string(),
                )
            },
        )?;
        self.register_component_adapter_with_constructor::<NativeFont, TextFont>(
            |font| TextFont {
                size: if let FontSize::Px(v) = font.font_size {
                    v
                } else {
                    0.
                },
            },
            |font, view| {
                if view.size.is_finite() && view.size > 0. {
                    font.font_size = FontSize::Px(view.size);
                }
            },
            |view| {
                if view.size.is_finite() && view.size > 0. {
                    NativeFont {
                        font_size: FontSize::Px(view.size),
                        ..Default::default()
                    }
                } else {
                    NativeFont::default()
                }
            },
        )?;
        self.register_component_adapter_with_constructor::<NativeTextColor, TextColor>(
            |v| TextColor { color: v.0.into() },
            |color, v| color.0 = v.color.into(),
            |v| NativeTextColor(v.color.into()),
        )?;
        self.register_component_adapter_with_constructor::<NativeBackground, BackgroundColor>(
            |v| BackgroundColor { color: v.0.into() },
            |color, v| color.0 = v.color.into(),
            |v| NativeBackground(v.color.into()),
        )?;
        self.register_marker::<NativeButton, Button>(|_| Button {
            present: true.into(),
        })?;
        self.register_marker::<NativeHovered, Hovered>(|v| Hovered { value: v.0.into() })?;
        self.register_readonly_component_adapter::<NativePressed, Pressed>(|_| Pressed {
            present: true.into(),
        })?;
        self.host.add_binding_source(include_str!("Ui.cs"));
        self.installers.push(Box::new(move |app, values| {
            assert!(store.set(values.clone()).is_ok());
            app.add_observer(on_activate);
        }));
        Ok(())
    }
}

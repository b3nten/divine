//! Track handles at safe points, after the managed borrows and commands end.
//! Immutable registry snapshots tie every ID and projection to this world.
use super::{ScriptComponents, ScriptMessages};
use crate::{ScriptMessage, native::Adapter};
use bevy_ecs::{component::ComponentId, message::MessageCursor, prelude::*, world::WorldId};
use rust_cs::SharedValues;
use std::collections::HashSet;

struct Column {
    id: ComponentId,
    adapter: Option<Adapter>,
    offsets: Vec<(usize, bool)>,
}

pub(super) struct Tracker {
    world: WorldId,
    values: SharedValues,
    columns: Vec<Column>,
    messages: ScriptMessages,
}

impl Tracker {
    pub fn new(
        values: SharedValues,
        components: &ScriptComponents,
        resources: &ScriptComponents,
        messages: ScriptMessages,
    ) -> Self {
        let mut columns = Vec::new();
        for registry in [components, resources] {
            for (name, schema) in &registry.schemas {
                let offsets: Vec<_> = schema
                    .fields
                    .values()
                    .filter(|field| matches!(field.tag, b'k' | b't'))
                    .map(|field| (field.offset, field.tag == b'k'))
                    .collect();
                if !offsets.is_empty() {
                    columns.push(Column {
                        id: registry.ids[name],
                        adapter: registry.adapters.get(name).cloned(),
                        offsets,
                    });
                }
            }
        }
        if columns
            .iter()
            .any(|c| c.offsets.iter().any(|(_, edge)| *edge))
        {
            values.track_changes();
        }
        Self {
            world: components.world,
            values,
            columns,
            messages,
        }
    }

    pub fn sync(&self, world: &mut World, sweep: bool) {
        assert_eq!(self.world, world.id());
        let dirty = self.values.take_changes();
        if dirty.is_empty() && !sweep {
            return;
        }
        let mut roots = HashSet::new();
        let mut changed = Vec::new();
        for column in &self.columns {
            if !sweep && !column.offsets.iter().any(|(_, edge)| *edge) {
                continue;
            }
            let mut projection = column.adapter.as_ref().map(Adapter::buffer);
            // Archetypes include disabled entities and Bevy's resource entities.
            for archetype in world.archetypes().iter().filter(|a| a.contains(column.id)) {
                for (entity, _) in archetype.entities_with_location() {
                    let data = world.get_by_id(entity, column.id).unwrap();
                    let ptr = match &mut projection {
                        // SAFETY: the registered adapter reads this exact native column.
                        Some(view) => unsafe { view.stage(data.as_ptr(), 1).cast_const() },
                        None => data.as_ptr(),
                    };
                    let mut touched = false;
                    for &(offset, collection) in &column.offsets {
                        // SAFETY: validated token fields are initialized, aligned u64s.
                        // Never read intervening padding or dereference the token.
                        let raw = unsafe { ptr.add(offset).cast::<u64>().read() };
                        if sweep && raw != 0 {
                            roots.insert(raw);
                        }
                        touched |= collection && dirty.contains(&raw);
                    }
                    if touched {
                        changed.push((entity, column.id));
                    }
                }
            }
        }
        for (entity, id) in changed {
            if let Some(mut value) = world.get_mut_by_id(entity, id) {
                value.set_changed();
            }
        }
        if !sweep {
            return;
        }
        if let Some(queue) = world.get_resource::<Messages<ScriptMessage>>() {
            for message in MessageCursor::default().read(queue) {
                let Some(schema) = self.messages.0.get(message.name()) else {
                    continue;
                };
                if schema.descriptor != message.descriptor() {
                    continue;
                }
                for field in schema
                    .fields
                    .values()
                    .filter(|f| matches!(f.tag, b't' | b'k'))
                {
                    let bytes = &message.bytes()[field.offset..field.offset + 8];
                    roots.insert(u64::from_le_bytes(bytes.try_into().unwrap()));
                }
            }
        }
        self.values.sweep(roots);
    }
}

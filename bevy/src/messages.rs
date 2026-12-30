//! Bevy owns retention and independent reader positions. Only the unread
//! records for a declared reader cross the bridge, in publication order.
use crate::manifest::{Command, Schema};
use bevy_ecs::{message::MessageCursor, prelude::*};
use rust_cs::{Error, Plugin};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// A buffered C# message. Native systems can read these with Bevy's MessageReader.
#[derive(Message, Clone, Debug)]
pub struct ScriptMessage {
    name: String,
    descriptor: String,
    bytes: Vec<u8>,
}

impl ScriptMessage {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn descriptor(&self) -> &str {
        &self.descriptor
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// Validated message layouts for the current script.
#[derive(Clone, Resource)]
pub struct ScriptMessages(pub(crate) Arc<BTreeMap<String, Schema>>);

impl ScriptMessages {
    /// Create a message for World::write_message or a native MessageWriter.
    /// Supply packed numeric fields in declaration order and native byte order.
    pub fn message(&self, name: &str, bytes: impl Into<Vec<u8>>) -> Result<ScriptMessage, Error> {
        let schema = self
            .0
            .get(name)
            .ok_or_else(|| Error::new(format!("unknown message {name}")))?;
        let bytes = bytes.into();
        if bytes.len() != schema.layout.size() {
            return Err(Error::new(format!("wrong message size for {name}")));
        }
        schema.validate_flags(&bytes)?;
        Ok(ScriptMessage {
            name: name.into(),
            descriptor: schema.descriptor.clone(),
            bytes,
        })
    }
}

pub(crate) struct MessageBindings {
    readers: BTreeMap<String, MessageCursor<ScriptMessage>>,
    writers: BTreeSet<String>,
    registry: ScriptMessages,
}

impl MessageBindings {
    pub fn new(mut access: BTreeMap<String, bool>, registry: ScriptMessages) -> Self {
        let readers = access
            .extract_if(.., |_, writer| !*writer)
            .map(|(name, _)| (name, MessageCursor::default()))
            .collect();
        Self {
            readers,
            writers: access.into_keys().collect(),
            registry,
        }
    }

    pub fn prepare(&self, world: &World, script: &mut Plugin, system: &str) -> Result<(), Error> {
        if self.readers.is_empty() {
            return Ok(());
        }
        let queue = world
            .get_resource::<Messages<ScriptMessage>>()
            .ok_or_else(|| Error::new("missing Bevy script message buffer"))?;
        for (name, cursor) in &self.readers {
            let descriptor = &self.registry.0[name].descriptor;
            let mut records = Vec::new();
            for message in cursor.clone().read(queue) {
                if message.descriptor == *descriptor {
                    records.extend_from_slice(&message.bytes);
                }
            }
            script.set_ecs_messages(system, descriptor, &records)?;
        }
        Ok(())
    }

    // Commit consumption and publication only after every table succeeds.
    // Other commands remain deferred until the schedule boundary.
    pub fn finish(
        &mut self,
        world: &mut World,
        commands: Vec<Command>,
        pending: &mut Vec<Command>,
    ) -> Result<(), Error> {
        let mut writes = Vec::new();
        let mut reads = Vec::new();
        for command in commands {
            match command {
                Command::WriteMessage(name, bytes) => {
                    if !self.writers.contains(&name) {
                        return Err(Error::new(format!("undeclared message writer {name}")));
                    }
                    writes.push(self.registry.message(&name, bytes)?);
                }
                Command::ReadMessages(name) => {
                    if !self.readers.contains_key(&name) {
                        return Err(Error::new(format!("undeclared message reader {name}")));
                    }
                    reads.push(name);
                }
                other => pending.push(other),
            }
        }
        if !reads.is_empty() || !writes.is_empty() {
            let mut queue = world
                .get_resource_mut::<Messages<ScriptMessage>>()
                .ok_or_else(|| Error::new("missing Bevy script message buffer"))?;
            for name in reads {
                self.readers.get_mut(&name).unwrap().clear(&queue);
            }
            queue.write_batch(writes);
        }
        Ok(())
    }
}

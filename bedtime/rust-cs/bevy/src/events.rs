//! Global Bevy events. Triggering is deferred while a script borrows ECS data.
//! Once Bevy dispatches the event, C# observers run synchronously.
use crate::{
    ScriptComponents, ScriptMessages, ScriptReport,
    dynamic::Runtime,
    manifest::{self, Command, Schema},
    messages::MessageBindings,
};
use bevy_app::App;
use bevy_ecs::prelude::*;
use rust_cs::Error;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

/// A checked C# event, observable from native Bevy systems via On<ScriptEvent>.
#[derive(Event, Debug)]
pub struct ScriptEvent {
    name: String,
    descriptor: String,
    bytes: Vec<u8>,
    depth: u8,
}

impl ScriptEvent {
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

/// Layouts registered by the script’s `[Event]` declarations.
#[derive(Clone, Resource)]
pub struct ScriptEvents(pub(crate) Arc<BTreeMap<String, Schema>>);

impl ScriptEvents {
    /// Build an event for World::trigger or Commands::trigger. Supply the
    /// complete record at its checked offsets in native byte order.
    pub fn event(&self, name: &str, bytes: impl Into<Vec<u8>>) -> Result<ScriptEvent, Error> {
        let schema = self
            .0
            .get(name)
            .ok_or_else(|| Error::new(format!("unknown event {name}")))?;
        let bytes = bytes.into();
        if bytes.len() != schema.layout.size() {
            return Err(Error::new(format!("wrong event size for {name}")));
        }
        schema.validate_flags(&bytes)?;
        Ok(ScriptEvent {
            name: name.into(),
            descriptor: schema.descriptor.clone(),
            bytes,
            depth: 0,
        })
    }
}

#[derive(Clone)]
pub(crate) struct EventDispatch {
    pub components: Arc<ScriptComponents>,
    pub resources: Arc<crate::ScriptResources>,
    pub events: ScriptEvents,
}

impl EventDispatch {
    pub fn register(
        &self,
        app: &mut App,
        observers: Vec<manifest::Observer>,
        messages: ScriptMessages,
        runtime: Arc<Mutex<Runtime>>,
    ) {
        if observers.is_empty() {
            return;
        }
        let dispatch = self.clone();
        app.add_observer(
            move |event: On<ScriptEvent>,
                  mut commands: Commands,
                  mut report: ResMut<ScriptReport>| {
                if dispatch
                    .events
                    .0
                    .get(event.name())
                    .is_none_or(|s| s.descriptor != event.descriptor())
                {
                    report
                        .errors
                        .push(format!("unregistered event layout for {}", event.name()));
                    return;
                }
                let mut runtime = runtime.lock().unwrap();
                for observer in observers.iter().filter(|o| o.event == event.name()) {
                    let result = runtime
                        .script
                        .call_ecs_observer(&observer.name, event.descriptor(), event.bytes())
                        .and_then(|out| manifest::commands(&out, &dispatch.components.schemas));
                    let actions = match result {
                        Ok(actions) => actions,
                        Err(err) => {
                            report.errors.push(format!("{}: {err}", observer.name));
                            continue;
                        }
                    };
                    report.logs.extend_from_slice(runtime.script.logs());
                    if actions.is_empty() {
                        continue;
                    }
                    let next = dispatch.clone();
                    let depth = event.depth + 1;
                    let mut bindings =
                        MessageBindings::new(observer.writers.clone(), messages.clone());
                    commands.queue(move |world: &mut World| {
                        let mut pending = Vec::new();
                        match bindings.finish(world, actions, &mut pending) {
                            Ok(()) => next.apply(world, pending, depth),
                            Err(err) => world
                                .resource_mut::<ScriptReport>()
                                .errors
                                .push(err.to_string()),
                        }
                    });
                }
            },
        );
    }

    pub fn apply(&self, world: &mut World, commands: Vec<Command>, depth: u8) {
        assert_eq!(
            world.id(),
            self.components.world,
            "commands bound to a different world"
        );
        for command in commands {
            let result = match command {
                Command::SetState(name, member) => self.resources.set_state(world, &name, &member),
                Command::Trigger(name, bytes) => {
                    if depth >= 32 {
                        Err(Error::new(format!(
                            "event chain exceeds 32 triggers at {name}"
                        )))
                    } else {
                        self.events.event(&name, bytes).map(|mut event| {
                            event.depth = depth;
                            world.trigger(event);
                        })
                    }
                }
                other => self.components.apply(world, other),
            };
            if let Err(err) = result {
                world
                    .resource_mut::<ScriptReport>()
                    .errors
                    .push(err.to_string());
            }
        }
    }
}

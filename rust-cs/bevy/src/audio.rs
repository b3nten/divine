//! Bevy queues the source, creates the sink when ready and owns playback.
use crate::{DynamicBuilder, ScriptAssets};
use bevy_asset::AssetServer;
use bevy_audio::{
    AudioPlayer as NativePlayer, AudioSink as NativeSink, AudioSinkPlayback, AudioSource,
    PlaybackMode, PlaybackSettings as NativeSettings, Volume,
};
use rust_cs::{AssetId, CSharpPod, Error, PodBool};

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct AudioPlayer {
    pub source: AssetId,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct PlaybackSettings {
    pub volume: f32,
    pub speed: f32,
    pub looping: PodBool,
    pub despawn: PodBool,
    pub paused: PodBool,
    pub muted: PodBool,
}

impl PlaybackSettings {
    fn read(settings: &NativeSettings) -> Self {
        Self {
            volume: settings.volume.to_linear(),
            speed: settings.speed,
            looping: matches!(settings.mode, PlaybackMode::Loop).into(),
            despawn: matches!(settings.mode, PlaybackMode::Despawn).into(),
            paused: settings.paused.into(),
            muted: settings.muted.into(),
        }
    }

    fn apply(self, settings: &mut NativeSettings) {
        if self.looping.get() {
            settings.mode = PlaybackMode::Loop;
        } else if self.despawn.get() {
            settings.mode = PlaybackMode::Despawn;
        } else if !matches!(settings.mode, PlaybackMode::Remove) {
            settings.mode = PlaybackMode::Once;
        }
        if self.volume.is_finite() && self.volume >= 0. {
            settings.volume = Volume::Linear(self.volume);
        }
        if self.speed.is_finite() && self.speed > 0. {
            settings.speed = self.speed;
        }
        settings.paused = self.paused.get();
        settings.muted = self.muted.get();
    }
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct AudioSink {
    pub volume: f32,
    pub speed: f32,
    pub paused: PodBool,
    pub muted: PodBool,
    pub finished: PodBool,
    pub stop: PodBool,
}

impl AudioSink {
    fn read(sink: &NativeSink) -> Self {
        Self {
            volume: sink.volume().to_linear(),
            speed: sink.speed(),
            paused: sink.is_paused().into(),
            muted: sink.is_muted().into(),
            finished: sink.empty().into(),
            stop: false.into(),
        }
    }

    fn apply(self, sink: &mut NativeSink) {
        if self.stop.get() {
            sink.stop();
            return;
        }
        if self.volume.is_finite() && self.volume >= 0. && self.volume != sink.volume().to_linear()
        {
            sink.set_volume(Volume::Linear(self.volume));
        }
        if self.speed.is_finite() && self.speed > 0. && self.speed != sink.speed() {
            sink.set_speed(self.speed);
        }
        if self.muted.get() != sink.is_muted() {
            sink.toggle_mute();
        }
        if self.paused.get() != sink.is_paused() {
            sink.toggle_playback();
        }
    }
}

impl DynamicBuilder {
    /// Bind Bevy's non-spatial audio components and the Audio.Play / Audio.Player helpers.
    /// Install Bevy's AudioPlugin before loading the script.
    pub fn register_audio(
        &mut self,
        server: &AssetServer,
    ) -> Result<ScriptAssets<AudioSource>, Error> {
        let sounds = self.register_asset_loader::<AudioSource>(server, "sound")?;
        let check = sounds.clone();
        self.host
            .register_function("is_sound", move |id: AssetId| check.resolve(id).is_some())?;
        let read = sounds.clone();
        let write = sounds.clone();
        let create = sounds.clone();
        self.register_component_adapter_with_constructor::<NativePlayer, AudioPlayer>(
            move |player| AudioPlayer {
                source: read.key_for(&player.0).unwrap_or_default(),
            },
            move |player, view| {
                if let Some(source) = write.resolve(view.source) {
                    player.0 = source;
                }
            },
            move |view| NativePlayer::new(create.resolve(view.source).unwrap_or_default()),
        )?;
        self.register_component_adapter_with_constructor::<NativeSettings, PlaybackSettings>(
            PlaybackSettings::read,
            |settings, view| view.apply(settings),
            |view| {
                let mut settings = NativeSettings::default();
                view.apply(&mut settings);
                settings
            },
        )?;
        self.register_component_adapter::<NativeSink, AudioSink>(AudioSink::read, |sink, view| {
            view.apply(sink)
        })?;
        self.host.add_binding_source(include_str!("Audio.cs"));
        Ok(sounds)
    }
}

namespace RustCS
{
    using RustCS.Ecs;

    public readonly struct Sound : IAsset
    {
        public static AssetHandle Load(string path) => Host.LoadSound(path);
    }

    public static class Audio
    {
        /// Build a dedicated playback entity. One-shots despawn on completion.
        public static Prefab Player(AssetHandle sound, float volume = 1, bool loop = false,
            float speed = 1, bool paused = false)
        {
            if (!Host.IsSound(sound))
                throw new global::System.ArgumentException("Unknown sound handle.", nameof(sound));
            if (!float.IsFinite(volume) || volume < 0)
                throw new global::System.ArgumentOutOfRangeException(nameof(volume));
            if (!float.IsFinite(speed) || speed <= 0)
                throw new global::System.ArgumentOutOfRangeException(nameof(speed));
            return new Prefab(new AudioPlayer { Source = sound }, new PlaybackSettings {
                Volume = volume, Speed = speed, Looping = loop, Despawn = !loop, Paused = paused
            });
        }

        public static void Play(AssetHandle sound, float volume = 1, bool loop = false, float speed = 1) =>
            Commands.Spawn(Player(sound, volume, loop, speed));

        public static void Play(string path, float volume = 1, bool loop = false, float speed = 1) =>
            Play(Host.LoadSound(path), volume, loop, speed);
    }
}

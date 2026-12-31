namespace RustCS
{
    using System;

    /// Place on the same entity as ModelInstance. Requests are applied before Bevy samples clips.
    public partial struct Animator
    {
        public Animator()
        {
            this = default;
            Speed = 1;
            CurrentIndex = -1;
        }

        public Animator(string clip, bool loop = true) : this() => Play(clip, loop);
        public Animator(int index, bool loop = true) : this() => Play(index, loop);

        public readonly bool Playing => Ready && CurrentIndex >= 0 && !Finished && !Paused;
        public void Play(string clip, bool loop = true) => CrossFade(clip, 0, loop);
        public void Play(int index, bool loop = true) => CrossFade(index, 0, loop);

        public void CrossFade(string clip, float seconds, bool loop = true)
        {
            ArgumentException.ThrowIfNullOrEmpty(clip);
            Select(seconds, loop);
            Clip = clip;
            ClipNumber = 0;
        }

        public void CrossFade(int index, float seconds, bool loop = true)
        {
            if (index < 0 || index == int.MaxValue) throw new ArgumentOutOfRangeException(nameof(index));
            Select(seconds, loop);
            Clip = default;
            ClipNumber = index + 1;
        }

        private void Select(float seconds, bool loop)
        {
            if (!float.IsFinite(seconds) || seconds < 0 || seconds > TimeSpan.MaxValue.TotalSeconds)
                throw new ArgumentOutOfRangeException(nameof(seconds));
            FadeSeconds = seconds;
            Looping = loop;
            Paused = Finished = Failed = Seeking = false;
            Requested = true;
        }

        public void Pause() => Paused = true;
        public void Resume() => Paused = false;
        public void Restart() => Select(0, Looping);

        public void Stop()
        {
            Select(0, false);
            Clip = default;
            ClipNumber = 0;
        }

        public void Seek(float seconds)
        {
            if (!float.IsFinite(seconds) || seconds < 0)
                throw new ArgumentOutOfRangeException(nameof(seconds));
            SeekSeconds = seconds;
            Seeking = true;
        }
    }
}

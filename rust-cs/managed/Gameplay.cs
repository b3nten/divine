// Shared by the runtime bridge and editor projects. Timer data stays inline in Bevy.
namespace RustCS.Ecs
{
    using System;

    [AttributeUsage(AttributeTargets.Enum, Inherited = false)]
    public sealed class StateAttribute : Attribute { }

    [AttributeUsage(AttributeTargets.Method, AllowMultiple = true, Inherited = false)]
    public sealed class RunIfAttribute : Attribute
    {
        public object State { get; }
        public RunIfAttribute(object state) => State = state;
    }

    /// Default timers are inactive. Tick once per simulation step.
    public struct Timer
    {
        public float DurationSeconds;
        public float ElapsedSeconds;
        public int Completions;
        public bool Repeat;
        public bool Paused;

        public Timer(float seconds, bool repeat = false)
        {
            if (!float.IsFinite(seconds) || seconds <= 0)
                throw new ArgumentOutOfRangeException(nameof(seconds));
            DurationSeconds = seconds;
            Repeat = repeat;
        }

        public static Timer Once(float seconds) => new(seconds);
        public static Timer Repeating(float seconds) => new(seconds, true);
        public readonly bool Finished => !Repeat && DurationSeconds > 0 && ElapsedSeconds >= DurationSeconds;
        public readonly bool JustFinished => Completions > 0;
        public readonly float RemainingSeconds => Math.Max(0, DurationSeconds - ElapsedSeconds);
        public readonly float Progress => DurationSeconds > 0 ? Math.Clamp(ElapsedSeconds / DurationSeconds, 0, 1) : 0;

        public void Reset()
        {
            ElapsedSeconds = 0;
            Completions = 0;
        }

        public bool Tick(float deltaSeconds)
        {
            if (!float.IsFinite(deltaSeconds) || deltaSeconds < 0)
                throw new ArgumentOutOfRangeException(nameof(deltaSeconds));
            Completions = 0;
            if (Paused || deltaSeconds == 0 || DurationSeconds == 0) return false;
            if (!float.IsFinite(DurationSeconds) || DurationSeconds < 0 ||
                !float.IsFinite(ElapsedSeconds) || ElapsedSeconds < 0)
                throw new InvalidOperationException("Invalid timer duration or elapsed time.");
            if (Finished) return false;
            double total = (double)ElapsedSeconds + deltaSeconds;
            // Snap tiny roundoff at a period boundary, e.g. 0.5s / 0.1f.
            double periods = total / DurationSeconds;
            double nearest = Math.Round(periods);
            bool boundary = nearest >= 1 && Math.Abs(periods - nearest) <= 1e-6;
            if (!boundary && periods < 1)
            {
                ElapsedSeconds = (float)total;
                return false;
            }
            Completions = 1;
            if (Repeat)
            {
                double count = boundary ? nearest : Math.Floor(periods);
                Completions = (int)Math.Min(int.MaxValue, count);
                ElapsedSeconds = boundary ? 0 : (float)(total % DurationSeconds);
            }
            else ElapsedSeconds = DurationSeconds;
            return true;
        }
    }

    /// Starts ready. A successful TryUse starts the delay.
    public struct Cooldown
    {
        public float DurationSeconds;
        public float RemainingSeconds;
        public bool Paused;

        public Cooldown(float seconds)
        {
            if (!float.IsFinite(seconds) || seconds < 0)
                throw new ArgumentOutOfRangeException(nameof(seconds));
            DurationSeconds = seconds;
        }

        public readonly bool Ready => RemainingSeconds <= 0;
        public void Reset() => RemainingSeconds = 0;
        public bool TryUse()
        {
            if (!Ready || Paused) return false;
            RemainingSeconds = DurationSeconds;
            return true;
        }
        public bool Tick(float deltaSeconds)
        {
            if (!float.IsFinite(deltaSeconds) || deltaSeconds < 0)
                throw new ArgumentOutOfRangeException(nameof(deltaSeconds));
            if (Paused || Ready) return false;
            RemainingSeconds -= deltaSeconds;
            if (RemainingSeconds <= DurationSeconds * 1e-6f) RemainingSeconds = 0;
            return Ready;
        }
    }
}

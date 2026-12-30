
// Editor-only surface of the ECS bridge. Real registrations use managed/Ecs.cs.
internal static class RustCsEcsEntry { public static void Main() { } }
namespace RustCS.Ecs
{
    [global::System.AttributeUsage(global::System.AttributeTargets.Struct)]
    public sealed class ComponentAttribute : global::System.Attribute { }
    public enum Schedule { Startup, Update }
    [global::System.AttributeUsage(global::System.AttributeTargets.Method)]
    public sealed class SystemAttribute : global::System.Attribute
    {
        public Schedule Schedule { get; }
        public SystemAttribute(Schedule schedule) => Schedule = schedule;
    }
    public readonly struct Read<T> { }
    public readonly struct Write<T> { }
    public readonly struct Time
    {
        public float DeltaSeconds { get; }
        public Time(float deltaSeconds) => DeltaSeconds = deltaSeconds;
    }
    public static class Commands
    {
        public static void Spawn(params object[] components) => throw new global::System.NotSupportedException();
    }
    public readonly ref struct Query<W, R>
    {
        public BatchEnumerable<W, R> Batches() => throw new global::System.NotSupportedException();
    }
    public readonly ref struct Batch<W, R>
    {
        public int Length => throw new global::System.NotSupportedException();
        public global::System.Span<T> Write<T>() where T : struct => throw new global::System.NotSupportedException();
        public global::System.ReadOnlySpan<T> Read<T>() where T : struct => throw new global::System.NotSupportedException();
    }
    public readonly ref struct BatchEnumerable<W, R>
    {
        public Enumerator GetEnumerator() => throw new global::System.NotSupportedException();
        public ref struct Enumerator
        {
            public Batch<W, R> Current => throw new global::System.NotSupportedException();
            public bool MoveNext() => throw new global::System.NotSupportedException();
        }
    }
}

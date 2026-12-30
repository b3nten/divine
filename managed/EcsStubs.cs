
// Editor-only surface of the ECS bridge. Real registrations use managed/Ecs.cs.
internal static class RustCsEcsEntry { public static void Main() { } }
namespace RustCS.Ecs
{
    [global::System.AttributeUsage(global::System.AttributeTargets.Struct)]
    public sealed class ComponentAttribute : global::System.Attribute { }
    [global::System.AttributeUsage(global::System.AttributeTargets.Struct)]
    public sealed class NativeComponentAttribute : global::System.Attribute { }
    [global::System.AttributeUsage(global::System.AttributeTargets.Struct)]
    public sealed class NativeResourceAttribute : global::System.Attribute { }
    [global::System.AttributeUsage(global::System.AttributeTargets.Struct)]
    public sealed class ResourceAttribute : global::System.Attribute { }
    [global::System.AttributeUsage(global::System.AttributeTargets.Struct)]
    public sealed class EventAttribute : global::System.Attribute { }
    [global::System.AttributeUsage(global::System.AttributeTargets.Method)]
    public sealed class ObserverAttribute : global::System.Attribute { }
    public readonly struct On<T> where T : unmanaged
    {
        public T Value => throw new global::System.NotSupportedException();
    }
    [global::System.AttributeUsage(global::System.AttributeTargets.Struct)]
    public sealed class MessageAttribute : global::System.Attribute { }
    public readonly ref struct MessageReader<T> where T : unmanaged
    {
        public global::System.ReadOnlySpan<T> Read() => throw new global::System.NotSupportedException();
    }
    public readonly ref struct MessageWriter<T> where T : unmanaged
    {
        public void Write(T value) => throw new global::System.NotSupportedException();
    }
    public readonly ref struct Res<T> where T : unmanaged
    {
        public ref readonly T Value => throw new global::System.NotSupportedException();
    }
    public readonly ref struct ResMut<T> where T : unmanaged
    {
        public ref T Value => throw new global::System.NotSupportedException();
    }
    [global::System.AttributeUsage(global::System.AttributeTargets.Method, AllowMultiple = true)]
    public sealed class BeforeAttribute : global::System.Attribute
    {
        public string Target { get; }
        public BeforeAttribute(string target) => Target = target;
    }

    [global::System.AttributeUsage(global::System.AttributeTargets.Method, AllowMultiple = true)]
    public sealed class AfterAttribute : global::System.Attribute
    {
        public string Target { get; }
        public AfterAttribute(string target) => Target = target;
    }

    public enum Schedule { Startup, Update, PreUpdate, FixedUpdate, PostUpdate }
    [global::System.AttributeUsage(global::System.AttributeTargets.Method)]
    public sealed class SystemAttribute : global::System.Attribute
    {
        public Schedule Schedule { get; }
        public SystemAttribute(Schedule schedule) => Schedule = schedule;
    }
    public readonly struct Read<T> { }
    public readonly struct Write<T> { }
    public readonly struct Optional<T> { }
    public readonly struct With<T> { }
    public readonly struct Without<T> { }

    public readonly struct Time
    {
        public float DeltaSeconds { get; }
        public Time(float deltaSeconds) => DeltaSeconds = deltaSeconds;
    }
    public sealed class Prefab
    {
        public Prefab(params object[] components) { }
        public Prefab With<T>(T component) where T : unmanaged => throw new global::System.NotSupportedException();
        public Prefab WithChildren(params Prefab[] children) => throw new global::System.NotSupportedException();
    }
    public static class Commands
    {
        public static void Trigger<T>(T value) where T : unmanaged => throw new global::System.NotSupportedException();
        public static void SetState<T>(T value) where T : unmanaged, global::System.Enum => throw new global::System.NotSupportedException();
        public static void InsertResource<T>(T value) where T : unmanaged => throw new global::System.NotSupportedException();
        public static void Spawn(params object[] components) => throw new global::System.NotSupportedException();
        public static void SpawnChild(Entity parent, params object[] components) => throw new global::System.NotSupportedException();
        public static void SetParent(Entity child, Entity parent) => throw new global::System.NotSupportedException();
        public static void RemoveParent(Entity child) => throw new global::System.NotSupportedException();
        public static void Despawn(Entity entity) => throw new global::System.NotSupportedException();
        public static void Insert(Entity entity, params object[] components) => throw new global::System.NotSupportedException();
        public static void Remove<T>(Entity entity) => throw new global::System.NotSupportedException();
    }
    public readonly ref struct Query<A>
    {
        public BatchEnumerable Batches() => throw new global::System.NotSupportedException();
    }

    public readonly ref struct Query<W, R>
    {
        public BatchEnumerable<W, R> Batches() => throw new global::System.NotSupportedException();
    }

    public readonly ref struct Query<A, B, C>
    {
        public BatchEnumerable Batches() => throw new global::System.NotSupportedException();
    }

    public readonly ref struct Query<A, B, C, D>
    {
        public BatchEnumerable Batches() => throw new global::System.NotSupportedException();
    }

    public readonly ref struct Query<A, B, C, D, E>
    {
        public BatchEnumerable Batches() => throw new global::System.NotSupportedException();
    }

    public readonly ref struct Query<A, B, C, D, E, F>
    {
        public BatchEnumerable Batches() => throw new global::System.NotSupportedException();
    }

    public readonly ref struct Query<A, B, C, D, E, F, G>
    {
        public BatchEnumerable Batches() => throw new global::System.NotSupportedException();
    }

    public readonly ref struct Query<A, B, C, D, E, F, G, H>
    {
        public BatchEnumerable Batches() => throw new global::System.NotSupportedException();
    }

    public readonly ref struct Batch
    {
        public bool Has<T>() where T : struct => throw new global::System.NotSupportedException();
        public int Length => throw new global::System.NotSupportedException();
        public Entity Entity(int index) => throw new global::System.NotSupportedException();
        public global::System.Span<T> Write<T>() where T : struct => throw new global::System.NotSupportedException();
        public global::System.ReadOnlySpan<T> Read<T>() where T : struct => throw new global::System.NotSupportedException();
    }
    public readonly ref struct BatchEnumerable
    {
        public Enumerator GetEnumerator() => throw new global::System.NotSupportedException();
        public ref struct Enumerator
        {
            public Batch Current => throw new global::System.NotSupportedException();
            public bool MoveNext() => throw new global::System.NotSupportedException();
        }
    }
    public readonly ref struct Batch<W, R>
    {
        public bool Has<T>() where T : struct => throw new global::System.NotSupportedException();
        public int Length => throw new global::System.NotSupportedException();
        public Entity Entity(int index) => throw new global::System.NotSupportedException();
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

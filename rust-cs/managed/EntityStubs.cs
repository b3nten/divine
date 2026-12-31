
namespace RustCS.Ecs
{
    public readonly struct Entity : global::System.IEquatable<Entity>
    {
        public bool IsEmpty => throw new global::System.NotSupportedException();
        public bool Equals(Entity other) => throw new global::System.NotSupportedException();
        public override bool Equals(object? obj) => throw new global::System.NotSupportedException();
        public override int GetHashCode() => throw new global::System.NotSupportedException();
        public static bool operator ==(Entity left, Entity right) => throw new global::System.NotSupportedException();
        public static bool operator !=(Entity left, Entity right) => throw new global::System.NotSupportedException();
    }
}

namespace RustCS.Ecs
{
    /// Inline optional value. Assign default to clear both fields.
    public readonly struct Option<T> where T : unmanaged
    {
        public readonly bool HasValue;
        public readonly T Value;
        public Option(T value) { HasValue = true; Value = value; }
        public static implicit operator Option<T>(T value) => new(value);
        public T GetValueOrDefault(T fallback = default) => HasValue ? Value : fallback;
    }

    /// A host-owned asset key. The default value represents no asset.
    public readonly struct AssetHandle : global::System.IEquatable<AssetHandle>
    {
        internal readonly ulong Id;
        internal AssetHandle(ulong id) => Id = id;
        public bool IsEmpty => Id == 0;
        public bool Equals(AssetHandle other) => Id == other.Id;
        public override bool Equals(object? other) => other is AssetHandle asset && Equals(asset);
        public override int GetHashCode() => Id.GetHashCode();
        public static bool operator ==(AssetHandle a, AssetHandle b) => a.Equals(b);
        public static bool operator !=(AssetHandle a, AssetHandle b) => !a.Equals(b);
    }

    /// An interned UTF-8 string. The default token represents empty text.
    public readonly struct SharedString : global::System.IEquatable<SharedString>
    {
        internal readonly ulong Id;
        internal SharedString(ulong id) => Id = id;
        public bool IsEmpty => Id == 0;
#if RUST_CS_BRIDGE
        public static implicit operator SharedString(string text)
        {
            global::System.ArgumentNullException.ThrowIfNull(text);
            if (text.Length == 0) return default;
            using var reply = Bridge.Shared(1, writer => writer.Write(ScriptHost.Utf8.GetBytes(text)));
            return new SharedString(reply.ReadUInt64());
        }
        public override string ToString()
        {
            if (Id == 0) return string.Empty;
            ulong id = Id;
            using var reply = Bridge.Shared(2, writer => writer.Write(id));
            return ScriptHost.ReadString(reply);
        }
#else
        public static implicit operator SharedString(string text) => throw new global::System.NotSupportedException();
        public override string ToString() => throw new global::System.NotSupportedException();
#endif
        public string Value => ToString();
        public bool Equals(SharedString other) => Id == other.Id;
        public override bool Equals(object? other) => other is SharedString text && Equals(text);
        public override int GetHashCode() => Id.GetHashCode();
        public static bool operator ==(SharedString a, SharedString b) => a.Equals(b);
        public static bool operator !=(SharedString a, SharedString b) => !a.Equals(b);
    }
}

#if RUST_CS_BRIDGE
namespace RustCS
{
    using System;
    using System.IO;

    public static unsafe partial class Bridge
    {
        internal static BinaryReader Shared(byte op, Action<BinaryWriter> encode)
        {
            using var stream = new MemoryStream();
            using (var writer = new BinaryWriter(stream, ScriptHost.Utf8, leaveOpen: true))
            {
                writer.Write(-1); // reserved invalid function-name length
                writer.Write(op);
                encode(writer);
            }
            var bytes = (byte[])Exchange(stream, "shared values", null)!;
            return new BinaryReader(new MemoryStream(bytes, writable: false), ScriptHost.Utf8);
        }
    }
}
#endif

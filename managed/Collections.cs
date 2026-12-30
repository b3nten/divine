namespace RustCS.Ecs
{
    using System;
    using System.IO;
    using System.Runtime.InteropServices;

    /// Opaque token used to exchange a collection through a host call.
    public readonly struct CollectionId
    {
        internal readonly ulong Id;
        internal CollectionId(ulong id) => Id = id;
        public bool IsEmpty => Id == 0;
    }

    internal enum CollectionOp : byte
    {
        Create = 10, Count, Append, Get, Set, RemoveAt, Put, Find, Remove, Clear, Release, Snapshot, PutRange, Entries
    }

    internal static class CollectionWire<C>
    {
#if RUST_CS_BRIDGE
        private static readonly string Shape = Bridge.CollectionShape(typeof(C));
#endif
        internal static BinaryReader Call(CollectionId id, CollectionOp op, Action<BinaryWriter>? payload = null)
        {
#if RUST_CS_BRIDGE
            return Bridge.Shared((byte)op, writer =>
            {
                writer.Write(id.Id);
                ScriptHost.WriteString(writer, Shape);
                if (op == CollectionOp.Create) Bridge.WriteReferences(typeof(C), writer);
                payload?.Invoke(writer);
            });
#else
            throw new NotSupportedException();
#endif
        }

        internal static CollectionId Create()
        {
            using var reply = Call(default, CollectionOp.Create);
            return new CollectionId(reply.ReadUInt64());
        }

        internal static int Count(CollectionId id)
        {
            using var reply = Call(id, CollectionOp.Count);
            return reply.ReadInt32();
        }

        internal static T[] Snapshot<T>(CollectionId id) where T : unmanaged
        {
            using var reply = Call(id, CollectionOp.Snapshot);
            reply.ReadByte();
            long length = reply.BaseStream.Length - 1;
            int size = System.Runtime.CompilerServices.Unsafe.SizeOf<T>();
            if (length % size != 0) throw new InvalidDataException();
            var values = new T[length / size];
#if RUST_CS_BRIDGE
            Bridge.Element<T>.Read(reply, values);
#endif
            return values;
        }

        internal static void Write<T>(BinaryWriter writer, T value) where T : unmanaged
        {
#if RUST_CS_BRIDGE
            Bridge.Element<T>.Write(writer, value);
#endif
        }

        internal static T Read<T>(BinaryReader reader) where T : unmanaged
        {
            T value = default;
#if RUST_CS_BRIDGE
            Bridge.Element<T>.Read(reader, MemoryMarshal.CreateSpan(ref value, 1));
#endif
            return value;
        }
    }

    /// A copyable reference to a Rust-owned vector. Release invalidates all aliases.
    public readonly struct Vec<T> where T : unmanaged
    {
        public readonly CollectionId Id;
        public Vec() => Id = CollectionWire<Vec<T>>.Create();
        public Vec(CollectionId id) => Id = id;
        public int Count => CollectionWire<Vec<T>>.Count(Id);
        public void Clear() => CollectionWire<Vec<T>>.Call(Id, CollectionOp.Clear).Dispose();
        public void Release() => CollectionWire<Vec<T>>.Call(Id, CollectionOp.Release).Dispose();
        public T[] ToArray() => CollectionWire<Vec<T>>.Snapshot<T>(Id);
        public void Push(T value) => CollectionWire<Vec<T>>.Call(Id, CollectionOp.Append,
            w => CollectionWire<Vec<T>>.Write(w, value)).Dispose();
        public void Add(T value) => Push(value);
        public void AddRange(params T[] values) => CollectionWire<Vec<T>>.Call(Id, CollectionOp.Append, w =>
        {
            foreach (var value in values) CollectionWire<Vec<T>>.Write(w, value);
        }).Dispose();
        public void RemoveAt(int index) => CollectionWire<Vec<T>>.Call(Id, CollectionOp.RemoveAt,
            w => w.Write(index)).Dispose();
        public T this[int index]
        {
            get
            {
                using var reply = CollectionWire<Vec<T>>.Call(Id, CollectionOp.Get, w => w.Write(index));
                return CollectionWire<Vec<T>>.Read<T>(reply);
            }
            set => CollectionWire<Vec<T>>.Call(Id, CollectionOp.Set, w =>
            {
                w.Write(index);
                CollectionWire<Vec<T>>.Write(w, value);
            }).Dispose();
        }
    }

    /// A copyable reference to a Rust-owned map. Release invalidates all aliases.
    public readonly struct HashMap<K,V> where K : unmanaged where V : unmanaged
    {
        public readonly CollectionId Id;
        public HashMap() => Id = CollectionWire<HashMap<K,V>>.Create();
        public HashMap(CollectionId id) => Id = id;
        public int Count => CollectionWire<HashMap<K,V>>.Count(Id);
        public void Clear() => CollectionWire<HashMap<K,V>>.Call(Id, CollectionOp.Clear).Dispose();
        public void Release() => CollectionWire<HashMap<K,V>>.Call(Id, CollectionOp.Release).Dispose();
        public K[] Keys => CollectionWire<HashMap<K,V>>.Snapshot<K>(Id);
        public void PutRange(params (K Key, V Value)[] pairs) =>
            CollectionWire<HashMap<K,V>>.Call(Id, CollectionOp.PutRange, w =>
            {
                foreach (var (key, value) in pairs)
                {
                    CollectionWire<HashMap<K,V>>.Write(w, key);
                    CollectionWire<HashMap<K,V>>.Write(w, value);
                }
            }).Dispose();
        public (K Key, V Value)[] ToArray()
        {
            using var reply = CollectionWire<HashMap<K,V>>.Call(Id, CollectionOp.Entries);
            reply.ReadByte();
            long length = reply.BaseStream.Length - 1;
            int stride = checked(System.Runtime.CompilerServices.Unsafe.SizeOf<K>() +
                                 System.Runtime.CompilerServices.Unsafe.SizeOf<V>());
            if (length % stride != 0) throw new InvalidDataException();
            var entries = new (K,V)[length / stride];
            for (int i = 0; i < entries.Length; i++)
                entries[i] = (CollectionWire<HashMap<K,V>>.Read<K>(reply), CollectionWire<HashMap<K,V>>.Read<V>(reply));
            return entries;
        }
        public bool ContainsKey(K key) => TryGetValue(key, out _);
        public bool Remove(K key)
        {
            using var reply = CollectionWire<HashMap<K,V>>.Call(Id, CollectionOp.Remove,
                w => CollectionWire<HashMap<K,V>>.Write(w, key));
            return reply.ReadBoolean();
        }
        public bool TryGetValue(K key, out V value)
        {
            using var reply = CollectionWire<HashMap<K,V>>.Call(Id, CollectionOp.Find,
                w => CollectionWire<HashMap<K,V>>.Write(w, key));
            bool found = reply.ReadBoolean();
            value = found ? CollectionWire<HashMap<K,V>>.Read<V>(reply) : default;
            return found;
        }
        public V this[K key]
        {
            get => TryGetValue(key, out V value) ? value : throw new System.Collections.Generic.KeyNotFoundException();
            set => CollectionWire<HashMap<K,V>>.Call(Id, CollectionOp.Put, w =>
            {
                CollectionWire<HashMap<K,V>>.Write(w, key);
                CollectionWire<HashMap<K,V>>.Write(w, value);
            }).Dispose();
        }
    }
}

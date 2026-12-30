using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text;
using RustCS.Ecs;

namespace RustCS.Ecs
{
    [AttributeUsage(AttributeTargets.Struct | AttributeTargets.Class, Inherited = false, AllowMultiple = false)]
    public sealed class ComponentAttribute : Attribute
    {
    }

    public enum Schedule
    {
        Startup,
        Update,
    }

    [AttributeUsage(AttributeTargets.Method, Inherited = false, AllowMultiple = false)]
    public sealed class SystemAttribute : Attribute
    {
        public Schedule Schedule { get; }
        public SystemAttribute(Schedule schedule) => Schedule = schedule;
    }

    // Marker wrappers for Query<Write<W>, Read<R>>.
    public readonly struct Read<T>
    {
    }

    public readonly struct Write<T>
    {
    }

    public readonly struct Time
    {
        public float DeltaSeconds { get; }
        public Time(float deltaSeconds) => DeltaSeconds = deltaSeconds;
    }

    public static class Commands
    {
        public static void Spawn(params object[] components) => RustCS.Bridge.EcsSpawn(components);
    }

    public static class Bootstrap
    {
        public static void Register(Assembly assembly) => RustCS.Bridge.RegisterEcs(assembly);
    }

    // One borrowed table row range for a single update system invocation.
    public readonly ref struct Query<W, R>
    {
        private readonly Batch<W, R> batch;

        internal Query(Span<byte> writable, ReadOnlySpan<byte> readable, int count, Type writableType, Type readableType)
            => batch = new Batch<W, R>(writable, readable, count, writableType, readableType);

        public BatchEnumerable<W, R> Batches() => new(batch);
    }

    public readonly ref struct Batch<W, R>
    {
        private readonly Span<byte> writable;
        private readonly ReadOnlySpan<byte> readable;
        private readonly Type writableType;
        private readonly Type readableType;
        private readonly int count;

        internal Batch(Span<byte> writable, ReadOnlySpan<byte> readable, int count, Type writableType, Type readableType)
        {
            this.writable = writable;
            this.readable = readable;
            this.count = count;
            this.writableType = writableType;
            this.readableType = readableType;
        }

        public int Length => count;

        public Span<T> Write<T>() where T : struct
        {
            if (typeof(T) != writableType)
                throw new InvalidOperationException($"Batch writable column is '{writableType}', not '{typeof(T)}'.");
            return MemoryMarshal.Cast<byte, T>(writable);
        }

        public ReadOnlySpan<T> Read<T>() where T : struct
        {
            if (typeof(T) != readableType)
                throw new InvalidOperationException($"Batch readable column is '{readableType}', not '{typeof(T)}'.");
            return MemoryMarshal.Cast<byte, T>(readable);
        }
    }

    public readonly ref struct BatchEnumerable<W, R>
    {
        private readonly Batch<W, R> batch;

        internal BatchEnumerable(Batch<W, R> batch) => this.batch = batch;

        public Enumerator GetEnumerator() => new(batch);

        public ref struct Enumerator
        {
            private readonly Batch<W, R> batch;
            private bool moved;

            internal Enumerator(Batch<W, R> batch)
            {
                this.batch = batch;
                moved = false;
            }

            public Batch<W, R> Current => batch;

            public bool MoveNext()
            {
                if (moved || batch.Length == 0) return false;
                moved = true;
                return true;
            }
        }
    }
}

namespace RustCS
{
    public static unsafe partial class Bridge
    {
        private sealed record EcsComponent(Type Type, string Name, string Descriptor, int Size, Action<Stream, object> Write);

        private sealed class EcsState
        {
            public byte[] Manifest = Array.Empty<byte>();
            public List<Action> Startups = new();
            public Dictionary<Type, EcsComponent> Components = new();
        }

        private sealed class EcsUpdate
        {
            public string Key = "";
            public MethodInfo Method = null!;
            public EcsComponent Writable = null!;
            public EcsComponent Readable = null!;
            public bool TimeFirst;
        }

        private sealed class SpawnCollector
        {
            public readonly Dictionary<Type, EcsComponent> Components;
            public readonly List<byte[]> Entities = new();
            public SpawnCollector(Dictionary<Type, EcsComponent> components) => Components = components;
        }

        private delegate void QueryFirstSystem<W, R>(Query<Write<W>, Read<R>> query, Time time)
            where W : unmanaged where R : unmanaged;
        private delegate void TimeFirstSystem<W, R>(Time time, Query<Write<W>, Read<R>> query)
            where W : unmanaged where R : unmanaged;

        [ThreadStatic] private static SpawnCollector? spawnCollector;

        internal static void RegisterEcs(Assembly assembly)
        {
            ArgumentNullException.ThrowIfNull(assembly);
            var plugin = starting ?? throw new InvalidOperationException("Register ECS components and systems during startup only.");
            if (plugin.Ecs != null) throw new InvalidOperationException("ECS discovery has already run for this script.");
            var types = assembly.GetTypes().OrderBy(t => t.FullName, StringComparer.Ordinal).ToArray();
            var byName = new Dictionary<string, EcsComponent>(StringComparer.Ordinal);
            var byType = new Dictionary<Type, EcsComponent>();
            foreach (var type in types)
            {
                if (type.GetCustomAttribute<ComponentAttribute>(inherit: false) == null) continue;
                var component = CreateEcsComponent(type);
                if (!byName.TryAdd(component.Name, component))
                    throw new ArgumentException($"Duplicate component name '{component.Name}'.");
                byType.Add(type, component);
            }
            var updates = new List<EcsUpdate>();
            var startups = new List<(string Key, Action Callback)>();
            var systemKeys = new HashSet<string>(StringComparer.Ordinal);
            foreach (var type in types)
            {
                var methods = type.GetMethods(BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static |
                        BindingFlags.Instance | BindingFlags.DeclaredOnly)
                    .OrderBy(m => m.Name, StringComparer.Ordinal).ToArray();
                foreach (var method in methods)
                {
                    var attribute = method.GetCustomAttribute<SystemAttribute>(inherit: false);
                    if (attribute == null) continue;
                    string key = $"{type.FullName ?? type.Name}.{method.Name}";
                    if (!systemKeys.Add(key)) throw new ArgumentException($"Duplicate system name '{key}'.");
                    if (type.IsGenericType || type.ContainsGenericParameters || type.IsByRefLike)
                        throw new ArgumentException($"System '{key}' declaring type '{type}' must be a non-generic, non-ref-like type.");
                    if (method.IsGenericMethod || method.ContainsGenericParameters)
                        throw new ArgumentException($"System '{key}' must not be generic.");
                    if (!method.IsStatic || method.ReturnType != typeof(void))
                        throw new ArgumentException($"System '{key}' must be a static void method.");
                    if (method.IsDefined(typeof(AsyncStateMachineAttribute), inherit: false))
                        throw new ArgumentException($"System '{key}' must be synchronous.");
                    var parameters = method.GetParameters();
                    switch (attribute.Schedule)
                    {
                        case Schedule.Startup:
                            if (parameters.Length != 0)
                                throw new ArgumentException($"Startup system '{key}' must take no parameters.");
                            startups.Add((key, (Action)method.CreateDelegate(typeof(Action))));
                            break;
                        case Schedule.Update:
                            updates.Add(ParseUpdateSystem(key, method, parameters, byType));
                            break;
                        default:
                            throw new ArgumentException($"System '{key}' has unsupported schedule '{attribute.Schedule}'.");
                    }
                }
            }
            updates.Sort((a, b) => string.CompareOrdinal(a.Key, b.Key));
            startups.Sort((a, b) => string.CompareOrdinal(a.Key, b.Key));
            var manifest = new StringBuilder();
            foreach (var component in byName.Values.OrderBy(c => c.Name, StringComparer.Ordinal))
                manifest.Append("C\t").Append(component.Descriptor).Append('\n');
            foreach (var update in updates)
                manifest.Append("U\t").Append(update.Key).Append('\t')
                    .Append(update.Writable.Name).Append('\t').Append(update.Readable.Name).Append('\n');
            var register = typeof(Bridge).GetMethod(nameof(RegisterEcsBatch), BindingFlags.NonPublic | BindingFlags.Static)
                ?? throw new InvalidOperationException("Missing ECS batch registration method.");
            foreach (var update in updates)
            {
                if (plugin.Exports.ContainsKey(update.Key) || plugin.BatchExports.ContainsKey(update.Key))
                    throw new InvalidOperationException($"Export '{update.Key}' is already registered; export names must be unique.");
                register.MakeGenericMethod(update.Writable.Type, update.Readable.Type)
                    .Invoke(null, new object[] { plugin, update });
            }
            plugin.Ecs = new EcsState
            {
                Manifest = ScriptHost.Utf8.GetBytes(manifest.ToString()),
                Startups = startups.Select(s => s.Callback).ToList(),
                Components = byType,
            };
        }

        private static EcsUpdate ParseUpdateSystem(string key, MethodInfo method, ParameterInfo[] parameters,
            Dictionary<Type, EcsComponent> components)
        {
            if (parameters.Length != 2)
                throw new ArgumentException($"Update system '{key}' must take (Query<Write<W>, Read<R>>, Time).");
            Type? queryType = null;
            bool sawTime = false, timeFirst = false;
            for (int i = 0; i < parameters.Length; i++)
            {
                var parameter = parameters[i];
                var type = parameter.ParameterType;
                if (type.IsByRef)
                    throw new ArgumentException($"Update system '{key}' parameter '{parameter.Name}' must not be passed by reference.");
                if (type == typeof(Time))
                {
                    if (sawTime) throw new ArgumentException($"Update system '{key}' must take exactly one Time parameter.");
                    sawTime = true;
                    timeFirst = i == 0;
                }
                else if (type.IsGenericType && type.GetGenericTypeDefinition() == typeof(Query<,>))
                {
                    if (queryType != null)
                        throw new ArgumentException($"Update system '{key}' must take exactly one Query parameter.");
                    queryType = type;
                }
                else
                {
                    throw new ArgumentException($"Update system '{key}' parameter '{parameter.Name}' has unsupported type '{type}'.");
                }
            }
            if (queryType == null || !sawTime)
                throw new ArgumentException($"Update system '{key}' must take (Query<Write<W>, Read<R>>, Time).");
            var args = queryType.GetGenericArguments();
            if (!args[0].IsGenericType || args[0].GetGenericTypeDefinition() != typeof(Write<>)
                || !args[1].IsGenericType || args[1].GetGenericTypeDefinition() != typeof(Read<>))
                throw new ArgumentException($"Update system '{key}' query must be Query<Write<W>, Read<R>>.");
            var writableType = args[0].GetGenericArguments()[0];
            var readableType = args[1].GetGenericArguments()[0];
            if (writableType.ContainsGenericParameters || readableType.ContainsGenericParameters)
                throw new ArgumentException($"Update system '{key}' components must not be generic.");
            if (!components.TryGetValue(writableType, out var writable))
                throw new ArgumentException($"Update system '{key}' writable type '{writableType}' is not a [Component].");
            if (!components.TryGetValue(readableType, out var readable))
                throw new ArgumentException($"Update system '{key}' readable type '{readableType}' is not a [Component].");
            if (writableType == readableType)
                throw new ArgumentException($"Update system '{key}' must use distinct writable and readable components.");
            return new EcsUpdate { Key = key, Method = method, Writable = writable, Readable = readable, TimeFirst = timeFirst };
        }

        private static EcsComponent CreateEcsComponent(Type type)
        {
            if (!type.IsValueType || type.IsEnum || type.IsPrimitive || type.IsByRefLike || type.IsPointer
                || type.IsGenericType || type.ContainsGenericParameters
                || type.DeclaringType is { ContainsGenericParameters: true })
                throw new ArgumentException($"Component type '{type}' must be a non-generic, non-enum, non-ref-like value type.");
            if (!IsCanonicalName(type.Name))
                throw new ArgumentException($"Component type name '{type.Name}' is not canonical UpperCamelCase.");
            var layout = type.StructLayoutAttribute;
            if (layout is not { Value: LayoutKind.Sequential, Pack: 0, Size: 0 })
                throw new ArgumentException($"Component type '{type}' must use default sequential layout.");
            var fields = type.GetFields(BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance | BindingFlags.Static);
            if (fields.Length == 0)
                throw new ArgumentException($"Component type '{type}' must have at least one field.");
            var ordered = new List<(int Offset, FieldInfo Field, byte Tag, int Size)>(fields.Length);
            foreach (var field in fields)
            {
                if (field.IsStatic || !field.IsPublic)
                    throw new ArgumentException($"Component '{type.Name}' field '{field.Name}' must be a public instance field.");
                if (field.IsDefined(typeof(FieldOffsetAttribute), inherit: false))
                    throw new ArgumentException($"Component '{type.Name}' field '{field.Name}' must not use [FieldOffset].");
                if (!IsCanonicalName(field.Name))
                    throw new ArgumentException($"Component '{type.Name}' field name '{field.Name}' is not canonical UpperCamelCase.");
                if (!PodField(field.FieldType, out byte tag, out int fieldSize))
                    throw new ArgumentException($"Component '{type.Name}' field '{field.Name}' has unsupported type '{field.FieldType}'.");
                int offset;
                try { offset = Marshal.OffsetOf(type, field.Name).ToInt32(); }
                catch (Exception error)
                {
                    throw new ArgumentException($"Component '{type.Name}' field '{field.Name}' has invalid layout: {error.Message}");
                }
                if (offset < 0)
                    throw new ArgumentException($"Component '{type.Name}' field '{field.Name}' has negative offset {offset}.");
                ordered.Add((offset, field, tag, fieldSize));
            }
            ordered.Sort((a, b) => a.Offset.CompareTo(b.Offset));
            var schema = new StringBuilder(type.Name).Append('{');
            var offsets = new StringBuilder();
            int expected = 0;
            for (int i = 0; i < ordered.Count; i++)
            {
                var (offset, field, tag, fieldSize) = ordered[i];
                if (offset != expected)
                    throw new ArgumentException($"Component '{type.Name}' field '{field.Name}' offset {offset} is not contiguous (expected {expected}); padding and overlap are not allowed.");
                if (i != 0) { schema.Append(','); offsets.Append(','); }
                schema.Append(field.Name).Append(':').Append((char)tag);
                offsets.Append(offset);
                expected = checked(expected + fieldSize);
            }
            schema.Append('}');
            int managedSize = ManagedSize(type);
            int marshaledSize = Marshal.SizeOf(type);
            if (managedSize != expected || marshaledSize != expected)
                throw new ArgumentException($"Component '{type.Name}' size mismatch: fields cover {expected} byte(s), CLR sizeof {managedSize}, marshaled size {marshaledSize}.");
            string descriptor = $"{schema}/{expected}/{offsets}";
            return new EcsComponent(type, type.Name, descriptor, expected, CreateComponentWriter(type));
        }

        private static int ManagedSize(Type type) =>
            (int)typeof(Bridge).GetMethod(nameof(ManagedSizeOf), BindingFlags.NonPublic | BindingFlags.Static)!
                .MakeGenericMethod(type).Invoke(null, null)!;

        private static int ManagedSizeOf<T>() where T : unmanaged => sizeof(T);

        private static Action<Stream, object> CreateComponentWriter(Type type) =>
            (Action<Stream, object>)typeof(Bridge).GetMethod(nameof(ComponentWriter), BindingFlags.NonPublic | BindingFlags.Static)!
                .MakeGenericMethod(type).Invoke(null, null)!;

        private static Action<Stream, object> ComponentWriter<T>() where T : unmanaged => (stream, value) =>
        {
            T typed = (T)value;
            stream.Write(MemoryMarshal.AsBytes(MemoryMarshal.CreateReadOnlySpan(ref typed, 1)));
        };

        private static void RegisterEcsBatch<W, R>(Plugin plugin, EcsUpdate update)
            where W : unmanaged where R : unmanaged
        {
            BatchInvoker invoke;
            if (update.TimeFirst)
            {
                var system = (TimeFirstSystem<W, R>)update.Method.CreateDelegate(typeof(TimeFirstSystem<W, R>));
                invoke = (writable, readable, count, dt) =>
                    system(new Time(dt), CreateQuery<W, R>(writable, readable, count));
            }
            else
            {
                var system = (QueryFirstSystem<W, R>)update.Method.CreateDelegate(typeof(QueryFirstSystem<W, R>));
                invoke = (writable, readable, count, dt) =>
                    system(CreateQuery<W, R>(writable, readable, count), new Time(dt));
            }
            plugin.BatchExports.Add(update.Key,
                new BatchExport(invoke, update.Writable.Descriptor, update.Readable.Descriptor,
                    update.Writable.Size, update.Readable.Size));
        }

        private static Query<Write<W>, Read<R>> CreateQuery<W, R>(void* writable, void* readable, int count)
            where W : unmanaged where R : unmanaged
        {
            var writableSpan = new Span<W>(writable, count);
            var readableSpan = new ReadOnlySpan<R>(readable, count);
            return new Query<Write<W>, Read<R>>(
                MemoryMarshal.AsBytes(writableSpan), MemoryMarshal.AsBytes(readableSpan),
                count, typeof(W), typeof(R));
        }

        private static void EmitEcsManifest(Plugin plugin)
        {
            byte[] manifest = plugin.Ecs?.Manifest ?? Array.Empty<byte>();
            EmitBytes(2, manifest, manifest.Length);
        }

        private static void EmitEcsStartup(Plugin plugin)
        {
            if (plugin.EcsStartupRan) throw new InvalidOperationException("ECS startup systems have already run.");
            plugin.EcsStartupRan = true;
            var ecs = plugin.Ecs;
            var collector = new SpawnCollector(ecs?.Components ?? new Dictionary<Type, EcsComponent>());
            spawnCollector = collector;
            try
            {
                if (ecs != null)
                    foreach (var startup in ecs.Startups) startup();
            }
            finally { spawnCollector = null; }
            using var stream = new MemoryStream();
            using (var writer = new BinaryWriter(stream, ScriptHost.Utf8, leaveOpen: true))
            {
                writer.Write(collector.Entities.Count);
                foreach (byte[] entity in collector.Entities) writer.Write(entity);
            }
            EmitBytes(2, stream.GetBuffer(), (int)stream.Length);
        }

        internal static void EcsSpawn(object[] components)
        {
            var collector = spawnCollector ?? throw new InvalidOperationException("Commands.Spawn is only allowed during startup.");
            if (components == null) throw new ArgumentNullException(nameof(components));
            if (components.Length == 0)
                throw new ArgumentException("Spawn requires at least one component.", nameof(components));
            using var entity = new MemoryStream();
            using (var writer = new BinaryWriter(entity, ScriptHost.Utf8, leaveOpen: true))
            {
                writer.Write(components.Length);
                var seen = new HashSet<Type>();
                foreach (object? item in components)
                {
                    if (item == null)
                        throw new ArgumentException("Spawned components must not be null.", nameof(components));
                    var type = item.GetType();
                    if (!collector.Components.TryGetValue(type, out var component))
                        throw new ArgumentException($"Type '{type}' is not a registered [Component].", nameof(components));
                    if (!seen.Add(type))
                        throw new ArgumentException($"Duplicate component '{component.Name}' in one entity.", nameof(components));
                    ScriptHost.WriteString(writer, component.Name);
                    writer.Write(component.Size);
                    component.Write(entity, item);
                }
            }
            collector.Entities.Add(entity.ToArray());
        }
    }
}

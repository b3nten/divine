using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Reflection.Emit;
using System.Runtime.CompilerServices;
using System.Runtime.ExceptionServices;
using System.Runtime.InteropServices;
using System.Text;
using RustCS.Ecs;

namespace RustCS.Ecs
{
    [AttributeUsage(AttributeTargets.Struct | AttributeTargets.Class, Inherited = false, AllowMultiple = false)]
    public sealed class ComponentAttribute : Attribute
    {
    }

    [AttributeUsage(AttributeTargets.Struct, Inherited = false, AllowMultiple = false)]
    public sealed class NativeComponentAttribute : Attribute
    {
    }

    [AttributeUsage(AttributeTargets.Struct, Inherited = false)]
    public sealed class NativeResourceAttribute : Attribute { }

    [AttributeUsage(AttributeTargets.Struct, Inherited = false)]
    public sealed class ResourceAttribute : Attribute { }

    [AttributeUsage(AttributeTargets.Struct, Inherited = false)]
    public sealed class EventAttribute : Attribute { }

    [AttributeUsage(AttributeTargets.Method, Inherited = false)]
    public sealed class ObserverAttribute : Attribute { }

    public readonly struct On<T> where T : unmanaged
    {
        public T Value { get; }
        internal On(byte[] data) => Value = MemoryMarshal.Read<T>(data);
    }

    [AttributeUsage(AttributeTargets.Struct, Inherited = false)]
    public sealed class MessageAttribute : Attribute { }

    public readonly ref struct MessageReader<T> where T : unmanaged
    {
        public ReadOnlySpan<T> Read() => RustCS.Bridge.ReadMessages<T>();
    }

    public readonly ref struct MessageWriter<T> where T : unmanaged
    {
        public void Write(T value) => RustCS.Bridge.WriteMessage(value);
    }

    public readonly ref struct Res<T> where T : unmanaged
    {
        private readonly ReadOnlySpan<T> data;
        internal unsafe Res(void** resources, int index) => data = new(resources[index], 1);
        public ref readonly T Value => ref data[0];
    }

    public readonly ref struct ResMut<T> where T : unmanaged
    {
        private readonly Span<T> data;
        internal unsafe ResMut(void** resources, int index) => data = new(resources[index], 1);
        public ref T Value => ref data[0];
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

    public enum Schedule
    {
        Startup,
        Update,
        PreUpdate,
        FixedUpdate,
        PostUpdate,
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

    public readonly struct Optional<T> { }
    public readonly struct With<T> { }
    public readonly struct Without<T> { }

    public readonly struct Time
    {
        public float DeltaSeconds { get; }
        public Time(float deltaSeconds) => DeltaSeconds = deltaSeconds;
    }

    public readonly struct Entity : IEquatable<Entity>
    {
        private readonly ulong id;

        internal Entity(ulong id) => this.id = id;

        internal ulong Id => id;
        public bool IsEmpty => id == 0;

        public bool Equals(Entity other) => id == other.id;
        public override bool Equals(object? obj) => obj is Entity other && id == other.id;
        public override int GetHashCode() => id.GetHashCode();
        public static bool operator ==(Entity left, Entity right) => left.id == right.id;
        public static bool operator !=(Entity left, Entity right) => left.id != right.id;
        public override string ToString() => id.ToString();
    }

    /// A reusable component tree. With and WithChildren return new definitions.
    public sealed class Prefab
    {
        internal readonly object[] Components;
        internal readonly Prefab[] Children;

        public Prefab(params object[] components) : this(components.ToArray(), Array.Empty<Prefab>()) { }

        private Prefab(object[] components, Prefab[] children)
        {
            Components = components;
            Children = children;
        }

        public Prefab With<T>(T component) where T : unmanaged
        {
            var next = Components.ToList();
            int index = next.FindIndex(value => value is T);
            if (index < 0) next.Add(component);
            else next[index] = component;
            return new Prefab(next.ToArray(), Children);
        }

        public Prefab WithChildren(params Prefab[] children)
        {
            if (children.Any(child => child == null)) throw new ArgumentNullException(nameof(children));
            return new Prefab(Components, Children.Concat(children).ToArray());
        }
    }

    public static class Commands
    {
        public static void Trigger<T>(T value) where T : unmanaged => RustCS.Bridge.TriggerEvent(value);
        public static void SetState<T>(T value) where T : unmanaged, Enum => RustCS.Bridge.EcsSetState(value);
        public static void InsertResource<T>(T value) where T : unmanaged => RustCS.Bridge.EcsInsertResource(value);
        public static void Spawn(params object[] components) => RustCS.Bridge.EcsSpawn(components);
        public static void SpawnChild(Entity parent, params object[] components) => RustCS.Bridge.EcsSpawnChild(parent, components);
        public static void SetParent(Entity child, Entity parent) => RustCS.Bridge.EcsParent(child, parent);
        public static void RemoveParent(Entity child) => RustCS.Bridge.EcsParent(child, null);
        public static void Despawn(Entity entity) => RustCS.Bridge.EcsDespawn(entity);
        public static void Insert(Entity entity, params object[] components) => RustCS.Bridge.EcsInsert(entity, components);
        public static void Remove<T>(Entity entity) => RustCS.Bridge.EcsRemove<T>(entity);
    }

    public static class Bootstrap
    {
        public static void Register(Assembly assembly) => RustCS.Bridge.RegisterEcs(assembly);
    }

    public readonly ref struct Query<A>
    {
        private readonly Batch batch;
        internal Query(Batch batch) => this.batch = batch;
        public BatchEnumerable Batches() => new(batch);
    }

    public readonly ref struct Query<W, R>
    {
        private readonly Batch batch;
        internal Query(Batch batch) => this.batch = batch;
        public BatchEnumerable<W, R> Batches() => new(batch);
    }

    public readonly ref struct Query<A, B, C>
    {
        private readonly Batch batch;
        internal Query(Batch batch) => this.batch = batch;
        public BatchEnumerable Batches() => new(batch);
    }

    public readonly ref struct Query<A, B, C, D>
    {
        private readonly Batch batch;
        internal Query(Batch batch) => this.batch = batch;
        public BatchEnumerable Batches() => new(batch);
    }

    public readonly ref struct Query<A, B, C, D, E>
    {
        private readonly Batch batch;
        internal Query(Batch batch) => this.batch = batch;
        public BatchEnumerable Batches() => new(batch);
    }

    public readonly ref struct Query<A, B, C, D, E, F>
    {
        private readonly Batch batch;
        internal Query(Batch batch) => this.batch = batch;
        public BatchEnumerable Batches() => new(batch);
    }

    public readonly ref struct Query<A, B, C, D, E, F, G>
    {
        private readonly Batch batch;
        internal Query(Batch batch) => this.batch = batch;
        public BatchEnumerable Batches() => new(batch);
    }

    public readonly ref struct Query<A, B, C, D, E, F, G, H>
    {
        private readonly Batch batch;
        internal Query(Batch batch) => this.batch = batch;
        public BatchEnumerable Batches() => new(batch);
    }

    internal sealed record QueryColumn(Type Type, char Mode, int Size);

    public readonly unsafe ref struct Batch
    {
        private readonly ReadOnlySpan<QueryColumn> terms;
        private readonly ReadOnlySpan<nint> columns;
        private readonly ReadOnlySpan<ulong> entities;
        public int Length { get; }

        internal Batch(QueryColumn[] terms, void** columns, int count, ulong* entities)
        {
            this.terms = terms;
            this.columns = new ReadOnlySpan<nint>(columns, terms.Length);
            this.entities = entities == null ? default : new ReadOnlySpan<ulong>(entities, count);
            Length = count;
        }

        public Entity Entity(int index)
        {
            if ((uint)index >= (uint)Length)
                throw new ArgumentOutOfRangeException(nameof(index), index, $"Entity index is out of range for {Length} row(s).");
            if (entities.IsEmpty)
                throw new InvalidOperationException("Entity IDs are only available during an ECS update.");
            ulong id = entities[index];
            if (id == 0)
                throw new InvalidOperationException("Entity handle is invalid.");
            return new Entity(id);
        }

        private int Index<T>()
        {
            for (int i = 0; i < terms.Length; i++)
                if (terms[i].Type == typeof(T)) return i;
            throw new InvalidOperationException($"Undeclared query component '{typeof(T)}'.");
        }

        public bool Has<T>() where T : struct
        {
            int i = Index<T>();
            return terms[i].Mode == '+' || columns[i] != 0;
        }

        public Span<T> Write<T>() where T : struct
        {
            int i = Index<T>();
            if (terms[i].Mode is not ('W' or 'w'))
                throw new InvalidOperationException($"'{typeof(T)}' is not a writable column.");
            return columns[i] == 0 ? default : new Span<T>((void*)columns[i], Length);
        }

        public ReadOnlySpan<T> Read<T>() where T : struct
        {
            int i = Index<T>();
            if (terms[i].Mode is not ('R' or 'r'))
                throw new InvalidOperationException($"'{typeof(T)}' is not a readable column.");
            return columns[i] == 0 ? default : new ReadOnlySpan<T>((void*)columns[i], Length);
        }
    }

    public readonly ref struct BatchEnumerable
    {
        private readonly Batch batch;

        internal BatchEnumerable(Batch batch) => this.batch = batch;

        public Enumerator GetEnumerator() => new(batch);

        public ref struct Enumerator
        {
            private readonly Batch batch;
            private bool moved;

            internal Enumerator(Batch batch)
            {
                this.batch = batch;
                moved = false;
            }

            public Batch Current => batch;

            public bool MoveNext()
            {
                if (moved || batch.Length == 0) return false;
                moved = true;
                return true;
            }
        }
    }

    // Preserve explicit Batch<W, R> and BatchEnumerable<W, R> annotations.
    public readonly ref struct Batch<W, R>
    {
        private readonly Batch batch;
        internal Batch(Batch batch) => this.batch = batch;
        public int Length => batch.Length;
        public Entity Entity(int index) => batch.Entity(index);
        public bool Has<T>() where T : struct => batch.Has<T>();
        public Span<T> Write<T>() where T : struct => batch.Write<T>();
        public ReadOnlySpan<T> Read<T>() where T : struct => batch.Read<T>();
    }

    public readonly ref struct BatchEnumerable<W, R>
    {
        private readonly Batch<W, R> batch;

        internal BatchEnumerable(Batch batch) => this.batch = new(batch);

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
        private sealed record EcsComponent(Type Type, string Name, string Descriptor, int Size, Action<Stream, object> Write, bool Native, RecordLayout? Layout = null);

        private sealed class EcsState
        {
            public readonly Dictionary<Type, EcsComponent> Events = new();
            public readonly Dictionary<string, EcsObserver> Observers = new(StringComparer.Ordinal);
            public Input? Input;
            public readonly Dictionary<(string System, string Descriptor), MessageAccess> Readers = new();
            public byte[] Manifest = Array.Empty<byte>();
            public List<Action> Startups = new();
            public Dictionary<Type, EcsComponent> Components = new();
            public Dictionary<Type, EcsComponent> Resources = new();
        }

        private sealed record MessageAccess(char Mode, EcsComponent Schema)
        {
            public byte[] Records = Array.Empty<byte>();
        }

        private sealed class EcsUpdate
        {
            public string Key = "";
            public MethodInfo Method = null!;
            public readonly List<(char Mode, EcsComponent Schema)> Columns = new();
            public bool Pair => Columns.Count == 2 && Columns[0].Mode == 'W' && Columns[1].Mode == 'R';

            // The original two-column wire signature stays valid.
            public (string First, string Second) Signature(bool layout)
            {
                string Text(EcsComponent c) => layout ? c.Descriptor : c.Name;
                if (Columns.Count == 0) return ("", "");
                if (Pair && (layout || HasTime))
                    return (Text(Columns[0].Schema), Text(Columns[1].Schema));
                return ("@" + string.Join("|", Columns.Select(c => c.Mode + Text(c.Schema))), "");
            }
            public readonly List<(char Mode, EcsComponent Schema)> Resources = new();
            public readonly Dictionary<Type, MessageAccess> Messages = new();
            public bool HasTime;
            public bool HasInput;
        }

        private sealed class SpawnCollector
        {
            public readonly EcsState State;
            public readonly List<byte[]> Entities = new();
            public readonly Dictionary<Type, object> Resources = new();
            public SpawnCollector(EcsState state) => State = state;
        }

        private sealed class CommandCollector
        {
            public readonly Dictionary<Type, EcsComponent> Events;
            public readonly Dictionary<Type, EcsComponent> Components;
            public readonly Dictionary<Type, EcsComponent> Resources;
            public readonly List<byte[]> Commands = new();
            public readonly Dictionary<Type, MessageAccess> Messages;
            public CommandCollector(EcsState ecs, EcsUpdate update)
            {
                Events = ecs.Events;
                Components = ecs.Components;
                Resources = ecs.Resources;
                Messages = update.Messages;
            }
        }

        [ThreadStatic] private static SpawnCollector? spawnCollector;
        [ThreadStatic] private static CommandCollector? commandCollector;

        // Resolve dependencies before invoking any startup callbacks. A sorted
        // ready set preserves the previous ordinal order for independent methods.
        private sealed record Scheduled(string Key, Schedule Phase, MethodInfo Method);

        private static IEnumerable<Scheduled> OrderSystems(Dictionary<string, Scheduled> systems)
        {
            var edges = systems.Keys.ToDictionary(k => k, _ => new HashSet<string>());
            var incoming = systems.Keys.ToDictionary(k => k, _ => 0);
            foreach (var item in systems.Values)
            {
                void Add(string target, bool before)
                {
                    if (string.IsNullOrWhiteSpace(target))
                        throw new ArgumentException($"Empty dependency on system '{item.Key}'.");
                    if (!systems.TryGetValue(target, out var other) &&
                        !systems.TryGetValue($"{item.Method.DeclaringType!.FullName}.{target}", out other))
                    {
                        var matches = systems.Values.Where(s => s.Method.Name == target).ToArray();
                        if (matches.Length != 1)
                            throw new ArgumentException($"System '{item.Key}' has {(matches.Length == 0 ? "unknown" : "ambiguous")} dependency '{target}'.");
                        other = matches[0];
                    }
                    if (other.Phase != item.Phase)
                        throw new ArgumentException($"Systems '{item.Key}' and '{other.Key}' belong to different schedules.");
                    var (from, to) = before ? (item.Key, other.Key) : (other.Key, item.Key);
                    if (edges[from].Add(to)) incoming[to]++;
                }
                foreach (var attr in item.Method.GetCustomAttributes<BeforeAttribute>()) Add(attr.Target, true);
                foreach (var attr in item.Method.GetCustomAttributes<AfterAttribute>()) Add(attr.Target, false);
            }
            var ready = new SortedSet<string>(systems.Keys.Where(k => incoming[k] == 0), StringComparer.Ordinal);
            while (ready.Count != 0)
            {
                string key = ready.Min!;
                ready.Remove(key);
                yield return systems[key];
                foreach (string next in edges[key])
                    if (--incoming[next] == 0) ready.Add(next);
            }
            var blocked = systems.Keys.Where(k => incoming[k] != 0).ToArray();
            if (blocked.Length != 0)
                throw new ArgumentException($"System dependency cycle blocks {string.Join(", ", blocked)}.");
        }

        internal static void RegisterEcs(Assembly assembly)
        {
            ArgumentNullException.ThrowIfNull(assembly);
            var plugin = starting ?? throw new InvalidOperationException("Register ECS components and systems during startup only.");
            if (plugin.Ecs != null) throw new InvalidOperationException("ECS discovery has already run for this script.");
            var types = assembly.GetTypes().OrderBy(t => t.FullName, StringComparer.Ordinal).ToArray();
            var byName = new SortedDictionary<string, (char Tag, EcsComponent Schema)>(StringComparer.Ordinal);
            var byType = new Dictionary<Type, EcsComponent>();
            var resources = new Dictionary<Type, EcsComponent>();
            var messages = new Dictionary<Type, EcsComponent>();
            var state = new EcsState();

            void RegisterState(Type type)
            {
                if (resources.ContainsKey(type)) return;
                if (!type.IsEnum || type.Assembly != assembly || type.IsDefined(typeof(FlagsAttribute), false))
                    throw new ArgumentException($"Game state '{type}' must be a script enum without [Flags].");
                var layout = EnumLayout(type, "game state");
                var descriptor = $"{type.Name}{{Value:{layout.Schema}}}/{layout.Size}/0";
                var schema = new EcsComponent(type, type.Name, descriptor, layout.Size,
                    CreateComponentWriter(type, layout), false, layout);
                if (!byName.TryAdd(type.Name, ('G', schema)))
                    throw new ArgumentException($"Duplicate game state or record name '{type.Name}'.");
                resources.Add(type, schema);
            }

            foreach (var type in types)
            {
                if (type.IsDefined(typeof(StateAttribute), false)) RegisterState(type);
                bool script = type.GetCustomAttribute<ComponentAttribute>(inherit: false) != null;
                bool native = type.GetCustomAttribute<NativeComponentAttribute>(inherit: false) != null;
                bool external = type.IsDefined(typeof(NativeResourceAttribute), false);
                if (external && type.IsDefined(typeof(ResourceAttribute), false))
                    throw new ArgumentException($"Native resource '{type}' cannot also declare [Resource].");
                bool resource = external || type.IsDefined(typeof(ResourceAttribute), false);
                bool message = type.IsDefined(typeof(MessageAttribute), false);
                bool isEvent = type.IsDefined(typeof(EventAttribute), false);
                if (!script && !native && !resource && !message && !isEvent) continue;
                if (isEvent && (script || native || resource || message))
                    throw new ArgumentException($"Event '{type}' cannot also be a component, resource or message.");
                if (message && (script || native || resource))
                    throw new ArgumentException($"Message '{type}' cannot also be a component or resource.");
                if (resource && (script || native))
                    throw new ArgumentException($"Resource '{type}' cannot also be a component.");
                if (script && native)
                    throw new ArgumentException($"Component type '{type}' must not use both [Component] and [NativeComponent].");
                var (tag, kind, registry) = isEvent ? ('E', "Event", state.Events)
                    : message ? ('M', "Message", messages)
                    : resource ? (external ? 'S' : 'R', "Resource", resources)
                    : (native ? 'N' : 'C', "Component", byType);
                var schema = native || external ? CreateNativeEcsComponent(type) : CreateEcsComponent(type, kind);
                if (!byName.TryAdd(schema.Name, (tag, schema)))
                    throw new ArgumentException($"Duplicate component, resource, message or event name '{schema.Name}'.");
                registry.Add(type, schema);
            }
            var observers = new SortedDictionary<string, MethodInfo>(StringComparer.Ordinal);
            var systems = new Dictionary<string, Scheduled>(StringComparer.Ordinal);
            foreach (var type in types)
            {
                var methods = type.GetMethods(BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static |
                        BindingFlags.Instance | BindingFlags.DeclaredOnly)
                    .OrderBy(m => m.Name, StringComparer.Ordinal).ToArray();
                foreach (var method in methods)
                {
                    var attribute = method.GetCustomAttribute<SystemAttribute>(inherit: false);
                    bool observer = method.IsDefined(typeof(ObserverAttribute), false);
                    var conditions = new HashSet<Type>();
                    foreach (var condition in method.GetCustomAttributes<RunIfAttribute>())
                    {
                        if (attribute == null || attribute.Schedule == Schedule.Startup)
                            throw new ArgumentException($"[RunIf] on '{method.Name}' requires a scheduled update system.");
                        if (condition.State is not Enum value || !Enum.IsDefined(value.GetType(), value))
                            throw new ArgumentException($"[RunIf] on '{method.Name}' requires a named enum value.");
                        if (!conditions.Add(value.GetType()))
                            throw new ArgumentException($"Duplicate state condition on '{method.Name}'.");
                        RegisterState(value.GetType());
                    }
                    if (observer && (attribute != null || method.IsDefined(typeof(BeforeAttribute)) || method.IsDefined(typeof(AfterAttribute))))
                        throw new ArgumentException($"Observer '{method.Name}' cannot be scheduled or ordered.");
                    if (attribute == null && !observer)
                    {
                        if (method.IsDefined(typeof(BeforeAttribute)) || method.IsDefined(typeof(AfterAttribute)))
                            throw new ArgumentException($"Ordering on '{method.Name}' requires [System].");
                        continue;
                    }
                    string key = $"{type.FullName ?? type.Name}.{method.Name}";
                    if (systems.ContainsKey(key) || observers.ContainsKey(key))
                        throw new ArgumentException($"Duplicate system name '{key}'.");
                    if (observer) observers.Add(key, method);
                    else systems.Add(key, new Scheduled(key, attribute!.Schedule, method));
                    if (type.IsGenericType || type.ContainsGenericParameters || type.IsByRefLike)
                        throw new ArgumentException($"System '{key}' declaring type '{type}' must be a non-generic, non-ref-like type.");
                    if (method.IsGenericMethod || method.ContainsGenericParameters)
                        throw new ArgumentException($"System '{key}' must not be generic.");
                    if (!method.IsStatic || method.ReturnType != typeof(void))
                        throw new ArgumentException($"System '{key}' must be a static void method.");
                    if (method.IsAbstract || method.IsDefined(typeof(UnmanagedCallersOnlyAttribute), false)
                        || method.CallingConvention.HasFlag(CallingConventions.VarArgs))
                        throw new ArgumentException($"System '{key}' must be callable as a managed method with fixed parameters.");
                    if (method.IsDefined(typeof(AsyncStateMachineAttribute), inherit: false))
                        throw new ArgumentException($"System '{key}' must be synchronous.");
                }
            }
            var startups = new List<Action>();
            var manifest = new StringBuilder();
            foreach (var (tag, schema) in byName.Values)
                manifest.Append(tag).Append('\t').Append(schema.Descriptor).Append('\n');
            foreach (var (key, method) in observers)
                RegisterObserver(state, key, method, messages, manifest);
            foreach (var item in OrderSystems(systems))
            {
                var parameters = item.Method.GetParameters();
                if (item.Phase == Schedule.Startup)
                {
                    if (parameters.Length != 0)
                        throw new ArgumentException($"Startup system '{item.Key}' must take no parameters.");
                    startups.Add(item.Method.CreateDelegate<Action>());
                    continue;
                }
                char phase = item.Phase switch {
                    Schedule.PreUpdate => 'P', Schedule.FixedUpdate => 'F',
                    Schedule.Update => 'U', Schedule.PostUpdate => 'L',
                    _ => throw new ArgumentException($"System '{item.Key}' has unsupported schedule '{item.Phase}'."),
                };
                var update = ParseUpdateSystem(item.Key, item.Method, parameters, byType, resources, messages);
                var (first, second) = update.Signature(false);
                manifest.Append(phase).Append('\t').Append(update.Key).Append('\t')
                    .Append(first).Append('\t').Append(second);
                foreach (var (mode, schema) in update.Resources)
                    manifest.Append('\t').Append(mode).Append(schema.Name);
                if (update.Resources.Count == 0 && update.Columns.Count == 0) manifest.Append("\tV");
                if ((update.Resources.Count != 0 || !update.Pair) && update.HasTime) manifest.Append("\tT");
                if (update.HasInput) manifest.Append("\tI");
                foreach (var access in update.Messages.Values)
                {
                    manifest.Append('\t').Append(access.Mode).Append(access.Schema.Name);
                    if (access.Mode == '<') state.Readers.Add((update.Key, access.Schema.Descriptor), access);
                }
                foreach (var condition in item.Method.GetCustomAttributes<RunIfAttribute>()
                    .OrderBy(c => c.State.GetType().Name, StringComparer.Ordinal))
                    manifest.Append("\t?").Append(condition.State.GetType().Name).Append('=')
                        .Append(Enum.GetName(condition.State.GetType(), condition.State));
                manifest.Append('\n');
                if (plugin.Exports.ContainsKey(update.Key) || plugin.BatchExports.ContainsKey(update.Key))
                    throw new InvalidOperationException($"Export '{update.Key}' is already registered; export names must be unique.");
                RegisterEcsBatch(plugin, update);
            }
            state.Manifest = ScriptHost.Utf8.GetBytes(manifest.ToString());
            state.Startups = startups;
            state.Components = byType;
            // Only script-owned resources participate in startup insertion.
            state.Resources = resources.Where(pair => !pair.Value.Native).ToDictionary(pair => pair.Key, pair => pair.Value);
            plugin.Ecs = state;
        }

        private static bool IsQuery(Type? type) =>
            type == typeof(Query<>) || type == typeof(Query<,>) || type == typeof(Query<,,>) ||
            type == typeof(Query<,,,>) || type == typeof(Query<,,,,>) || type == typeof(Query<,,,,,>) ||
            type == typeof(Query<,,,,,,>) || type == typeof(Query<,,,,,,,>);

        private static EcsUpdate ParseUpdateSystem(string key, MethodInfo method, ParameterInfo[] parameters,
            Dictionary<Type, EcsComponent> components, Dictionary<Type, EcsComponent> resources,
            Dictionary<Type, EcsComponent> messages)
        {
            var update = new EcsUpdate { Key = key, Method = method };
            Type? queryType = null;
            var seen = new HashSet<Type>();
            foreach (var parameter in parameters)
            {
                var type = parameter.ParameterType;
                var generic = type.IsGenericType ? type.GetGenericTypeDefinition() : null;
                if (type == typeof(Time) && !update.HasTime)
                    update.HasTime = true;
                else if (type == typeof(Input) && !update.HasInput)
                    update.HasInput = true;
                else if (IsQuery(generic) && queryType == null)
                    queryType = type;
                else if (generic == typeof(MessageWriter<>) || generic == typeof(MessageReader<>))
                {
                    var value = type.GetGenericArguments()[0];
                    if (!messages.TryGetValue(value, out var schema))
                        throw new ArgumentException($"System '{key}' requests unregistered message '{value}'.");
                    if (!update.Messages.TryAdd(value, new MessageAccess(generic == typeof(MessageWriter<>) ? '>' : '<', schema)))
                        throw new ArgumentException($"System '{key}' requests duplicate message '{value}'.");
                }
                else if (generic == typeof(Res<>) || generic == typeof(ResMut<>))
                {
                    var value = type.GetGenericArguments()[0];
                    if (!resources.TryGetValue(value, out var schema))
                        throw new ArgumentException($"System '{key}' requests unregistered resource '{value}'.");
                    if (value.IsEnum && generic == typeof(ResMut<>))
                        throw new ArgumentException($"Game state '{value}' is read-only. Use Commands.SetState.");
                    if (!seen.Add(value))
                        throw new ArgumentException($"System '{key}' requests duplicate resource '{value}'.");
                    update.Resources.Add((generic == typeof(ResMut<>) ? '+' : '-', schema));
                }
                else throw new ArgumentException($"Update system '{key}' must take unique Query, Time, Input, resource or message parameters; invalid '{parameter.Name}' of type '{type}'.");
            }
            if (queryType == null) return update;
            var types = new HashSet<Type>();
            foreach (var term in queryType.GetGenericArguments())
            {
                bool optional = term.IsGenericType && term.GetGenericTypeDefinition() == typeof(Optional<>);
                var inner = optional ? term.GetGenericArguments()[0] : term;
                var marker = inner.IsGenericType ? inner.GetGenericTypeDefinition() : null;
                char mode = marker == typeof(Write<>) ? (optional ? 'w' : 'W')
                    : marker == typeof(Read<>) ? (optional ? 'r' : 'R')
                    : !optional && marker == typeof(With<>) ? '+'
                    : !optional && marker == typeof(Without<>) ? '-'
                    : throw new ArgumentException($"Invalid query term '{term}' in system '{key}'.");
                var value = inner.GetGenericArguments()[0];
                if (!components.TryGetValue(value, out var schema))
                    throw new ArgumentException($"System '{key}' type '{value}' is not a registered component.");
                if (!types.Add(value))
                    throw new ArgumentException($"System '{key}' must use distinct query components; duplicate '{value}'.");
                update.Columns.Add((mode, schema));
            }
            if (!update.Columns.Any(c => c.Mode is 'W' or 'R' or '+'))
                throw new ArgumentException($"System '{key}' needs a required Read, Write or With term.");
            return update;
        }

        private static EcsComponent CreateEcsComponent(Type type, string kind)
        {
            var layout = InspectRecord(type, kind, native: false);
            return new EcsComponent(type, type.Name, layout.Descriptor, layout.Size, CreateComponentWriter(type, layout), false, layout);
        }

        private static EcsComponent CreateNativeEcsComponent(Type type)
        {
            if (!type.IsValueType || type.IsEnum || type.IsPrimitive || type.IsByRefLike || type.IsPointer
                || type.IsGenericType || type.ContainsGenericParameters
                || type.DeclaringType is { ContainsGenericParameters: true })
                throw new ArgumentException($"Native component type '{type}' must be a non-generic, non-enum, non-ref-like value type.");
            try
            {
                var create = typeof(Bridge).GetMethod(nameof(CreateNativeComponent), BindingFlags.NonPublic | BindingFlags.Static)
                    ?? throw new InvalidOperationException("Missing native component factory.");
                return (EcsComponent)create.MakeGenericMethod(type).Invoke(null, new object[] { type })!;
            }
            catch (TargetInvocationException error) when (error.InnerException != null)
            {
                ExceptionDispatchInfo.Capture(error.InnerException).Throw();
                throw;
            }
        }

        private static EcsComponent CreateNativeComponent<T>(Type type) where T : unmanaged
        {
            var (descriptor, size) = PodLayout<T>(type.Name, "native");
            return new EcsComponent(type, type.Name, descriptor, size, ComponentWriter<T>(null), true);
        }

        private static int ManagedSize(Type type) =>
            (int)typeof(Bridge).GetMethod(nameof(ManagedSizeOf), BindingFlags.NonPublic | BindingFlags.Static)!
                .MakeGenericMethod(type).Invoke(null, null)!;

        private static int ManagedSizeOf<T>() where T : unmanaged => sizeof(T);

        private static Action<Stream, object> CreateComponentWriter(Type type, RecordLayout layout) =>
            (Action<Stream, object>)typeof(Bridge).GetMethod(nameof(ComponentWriter), BindingFlags.NonPublic | BindingFlags.Static)!
                .MakeGenericMethod(type).Invoke(null, new object[] { layout })!;

        private static Action<Stream, object> ComponentWriter<T>(RecordLayout? layout) where T : unmanaged => (stream, value) =>
        {
            T typed = (T)value;
            var bytes = MemoryMarshal.AsBytes(MemoryMarshal.CreateSpan(ref typed, 1));
            if (layout != null)
            {
                // Never export unspecified padding bytes from the CLR.
                foreach (int gap in layout.Padding) bytes[gap] = 0;
                layout.Validate(bytes);
            }
            stream.Write(bytes);
        };

        private delegate void EcsInvoker(Batch batch, float dt, void** resources, Input? input);

        // Query and resource views are stack-only and cannot be boxed for
        // MethodInfo.Invoke. Build one typed call site per collectible system.
        private static void RegisterEcsBatch(Plugin plugin, EcsUpdate update)
        {
            var adapter = new DynamicMethod(update.Key, typeof(void),
                new[] { typeof(Batch), typeof(float), typeof(void**), typeof(Input) },
                update.Method.Module, skipVisibility: true);
            var il = adapter.GetILGenerator();
            int index = 0;
            foreach (var parameter in update.Method.GetParameters())
            {
                Type type = parameter.ParameterType;
                if (type == typeof(Time))
                {
                    il.Emit(OpCodes.Ldarg_1);
                    il.Emit(OpCodes.Newobj, typeof(Time).GetConstructor(new[] { typeof(float) })!);
                }
                else if (type == typeof(Input))
                    il.Emit(OpCodes.Ldarg_3);
                else if (type.GetGenericTypeDefinition() == typeof(MessageReader<>) ||
                         type.GetGenericTypeDefinition() == typeof(MessageWriter<>))
                {
                    // Stack-only tokens. Operations check the current system's declaration.
                    var token = il.DeclareLocal(type);
                    il.Emit(OpCodes.Ldloc, token);
                }
                else if (IsQuery(type.GetGenericTypeDefinition()))
                {
                    il.Emit(OpCodes.Ldarg_0);
                    il.Emit(OpCodes.Newobj, type.GetConstructor(BindingFlags.NonPublic | BindingFlags.Instance,
                        null, new[] { typeof(Batch) }, null)!);
                }
                else
                {
                    il.Emit(OpCodes.Ldarg_2);
                    il.Emit(OpCodes.Ldc_I4, index++);
                    il.Emit(OpCodes.Newobj, type.GetConstructor(BindingFlags.NonPublic | BindingFlags.Instance,
                        null, new[] { typeof(void**), typeof(int) }, null)!);
                }
            }
            il.Emit(OpCodes.Call, update.Method);
            il.Emit(OpCodes.Ret);
            var system = adapter.CreateDelegate<EcsInvoker>();
            // Reject invalid call sites before installing a candidate, even if
            // its query will be empty on the first frame.
            RuntimeHelpers.PrepareDelegate(system);
            var terms = update.Columns.Select(c => new QueryColumn(c.Schema.Type, c.Mode, c.Schema.Size)).ToArray();
            BatchInvoker invoke = (columns, count, dt, entities, resources) =>
                InvokeEcsUpdate(plugin, system, new Batch(terms, columns, count, entities), dt, resources, entities != null, update);
            var (first, second) = update.Signature(true);
            plugin.BatchExports.Add(update.Key, new BatchExport(invoke, first, second, 0, 0,
                update.Resources.Select(r => r.Mode + r.Schema.Descriptor).ToArray(), terms));
        }

        private static void InvokeEcsUpdate(Plugin plugin, EcsInvoker system, Batch batch,
            float dt, void** resources, bool hasEntities, EcsUpdate update)
        {
            var ecs = plugin.Ecs ?? throw new InvalidOperationException("ECS discovery has not run for this script.");
            if (update.HasInput && ecs.Input == null) throw new InvalidOperationException("Missing input snapshot.");
            if (!hasEntities && resources == null)
            {
                system(batch, dt, resources, ecs.Input);
                return;
            }
            var collector = new CommandCollector(ecs, update);
            commandCollector = collector;
            try
            {
                system(batch, dt, resources, ecs.Input);
                EmitCommands(collector);
            }
            finally { commandCollector = null; }
        }

        private static void EmitCommands(CommandCollector collector)
        {
            if (collector.Commands.Count == 0) return;
            using var stream = new MemoryStream();
            using (var writer = new BinaryWriter(stream, ScriptHost.Utf8, leaveOpen: true))
            {
                writer.Write(collector.Commands.Count);
                foreach (byte[] command in collector.Commands) writer.Write(command);
            }
            EmitBytes(2, stream.GetBuffer(), (int)stream.Length);
        }

        private sealed record EcsObserver(EcsComponent Event, EcsUpdate Access, Action<byte[]> Invoke);

        private static void RegisterObserver(EcsState state, string key, MethodInfo method,
            Dictionary<Type, EcsComponent> messages, StringBuilder manifest)
        {
            var parameters = method.GetParameters();
            if (parameters.Length == 0 || !parameters[0].ParameterType.IsGenericType ||
                parameters[0].ParameterType.GetGenericTypeDefinition() != typeof(On<>))
                throw new ArgumentException($"Observer '{key}' requires On<T> as its first parameter.");
            var on = parameters[0].ParameterType;
            if (!state.Events.TryGetValue(on.GetGenericArguments()[0], out var schema))
                throw new ArgumentException($"Observer '{key}' requires a registered [Event].");
            var access = new EcsUpdate { Key = key, Method = method };
            var adapter = new DynamicMethod(key, typeof(void), new[] { typeof(byte[]) },
                method.Module, skipVisibility: true);
            var il = adapter.GetILGenerator();
            il.Emit(OpCodes.Ldarg_0);
            il.Emit(OpCodes.Newobj, on.GetConstructor(BindingFlags.NonPublic | BindingFlags.Instance,
                null, new[] { typeof(byte[]) }, null)!);
            manifest.Append("O\t").Append(key).Append('\t').Append(schema.Name);
            foreach (var parameter in parameters.Skip(1))
            {
                Type type = parameter.ParameterType;
                if (!type.IsGenericType || type.GetGenericTypeDefinition() != typeof(MessageWriter<>))
                    throw new ArgumentException($"Observer '{key}' only accepts message writers after On<T>.");
                var value = type.GetGenericArguments()[0];
                if (!messages.TryGetValue(value, out var message) ||
                    !access.Messages.TryAdd(value, new MessageAccess('>', message)))
                    throw new ArgumentException($"Observer '{key}' requires distinct registered message writers.");
                manifest.Append("\t>").Append(message.Name);
                il.Emit(OpCodes.Ldloc, il.DeclareLocal(type));
            }
            manifest.Append('\n');
            il.Emit(OpCodes.Call, method);
            il.Emit(OpCodes.Ret);
            var invoke = adapter.CreateDelegate<Action<byte[]>>();
            RuntimeHelpers.PrepareDelegate(invoke);
            state.Observers.Add(key, new EcsObserver(schema, access, invoke));
        }

        private static void InvokeObserver(Plugin plugin, byte* payload, int len)
        {
            using var stream = Payload(payload, len);
            using var reader = new BinaryReader(stream, ScriptHost.Utf8);
            string key = ScriptHost.ReadString(reader);
            string descriptor = ScriptHost.ReadString(reader);
            var ecs = plugin.Ecs;
            if (ecs == null || !ecs.Observers.TryGetValue(key, out var observer) ||
                descriptor != observer.Event.Descriptor || stream.Length - stream.Position != observer.Event.Size)
                throw new ArgumentException($"Invalid event or observer '{key}' for '{descriptor}'.");
            var collector = new CommandCollector(ecs, observer.Access);
            commandCollector = collector;
            try
            {
                var bytes = reader.ReadBytes(observer.Event.Size);
                observer.Event.Layout!.Validate(bytes);
                observer.Invoke(bytes);
                EmitCommands(collector);
            }
            finally { commandCollector = null; }
        }

        internal static void TriggerEvent<T>(T value) where T : unmanaged
        {
            var collector = RequireUpdateCommands("Trigger");
            if (!collector.Events.TryGetValue(typeof(T), out var schema))
                throw new ArgumentException($"Type '{typeof(T)}' is not a registered event.");
            collector.Commands.Add(EncodeCommand(writer =>
            {
                writer.Write((byte)7);
                ScriptHost.WriteString(writer, schema.Name);
                writer.Write(schema.Size);
                schema.Write(writer.BaseStream, value);
            }));
        }

        private static void SetMessages(Plugin plugin, byte* payload, int len)
        {
            using var stream = Payload(payload, len);
            using var reader = new BinaryReader(stream, ScriptHost.Utf8);
            string system = ScriptHost.ReadString(reader);
            string descriptor = ScriptHost.ReadString(reader);
            if (plugin.Ecs == null || !plugin.Ecs.Readers.TryGetValue((system, descriptor), out var access))
                throw new ArgumentException($"Unknown message reader '{system}' for '{descriptor}'.");
            int remaining = checked((int)(stream.Length - stream.Position));
            if (remaining % access.Schema.Size != 0) throw new ArgumentException("Truncated message payload.");
            var records = reader.ReadBytes(remaining);
            access.Schema.Layout!.Validate(records);
            access.Records = records;
        }

        internal static ReadOnlySpan<T> ReadMessages<T>() where T : unmanaged
        {
            var collector = RequireUpdateCommands("Read");
            if (!collector.Messages.TryGetValue(typeof(T), out var access) || access.Mode != '<')
                throw new InvalidOperationException($"Undeclared message reader for '{typeof(T)}'.");
            var records = access.Records;
            if (records.Length == 0) return default;
            access.Records = Array.Empty<byte>();
            collector.Commands.Add(EncodeCommand(writer =>
            {
                writer.Write((byte)6);
                ScriptHost.WriteString(writer, access.Schema.Name);
            }));
            return MemoryMarshal.Cast<byte, T>(records.AsSpan());
        }

        internal static void WriteMessage<T>(T value) where T : unmanaged
        {
            var collector = RequireUpdateCommands("Write");
            if (!collector.Messages.TryGetValue(typeof(T), out var access) || access.Mode != '>')
                throw new InvalidOperationException($"Undeclared message writer for '{typeof(T)}'.");
            collector.Commands.Add(EncodeCommand(writer =>
            {
                writer.Write((byte)5);
                ScriptHost.WriteString(writer, access.Schema.Name);
                writer.Write(access.Schema.Size);
                access.Schema.Write(writer.BaseStream, value);
            }));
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
            var ecs = plugin.Ecs ?? throw new InvalidOperationException("ECS discovery has not run.");
            var collector = new SpawnCollector(ecs);
            spawnCollector = collector;
            try
            {
                foreach (var startup in ecs.Startups) startup();
            }
            finally { spawnCollector = null; }
            using var stream = new MemoryStream();
            using (var writer = new BinaryWriter(stream, ScriptHost.Utf8, leaveOpen: true))
            {
                writer.Write(collector.Entities.Count);
                foreach (byte[] entity in collector.Entities) writer.Write(entity);
                foreach (var schema in ecs.Resources.Values)
                {
                    if (schema.Type.IsEnum && !collector.Resources.ContainsKey(schema.Type))
                    {
                        var initial = Enum.ToObject(schema.Type, 0);
                        if (!Enum.IsDefined(schema.Type, initial))
                            throw new InvalidOperationException($"State '{schema.Name}' needs Commands.SetState at startup or a zero member.");
                        collector.Resources.Add(schema.Type, initial);
                    }
                    if (!collector.Resources.ContainsKey(schema.Type))
                        throw new InvalidOperationException($"Missing startup resource '{schema.Name}'. Use Commands.InsertResource.");
                }
                if (ecs.Resources.Count != 0)
                    writer.Write(EncodeEntity(collector.Resources.Values.ToArray(), ecs.Resources, "InsertResource"));
            }
            EmitBytes(2, stream.GetBuffer(), (int)stream.Length);
        }

        internal static void EcsSetState<T>(T value) where T : unmanaged, Enum
        {
            string member = Enum.GetName(value) ?? throw new ArgumentException($"Unknown state '{value}'.");
            if (spawnCollector is { } startup)
            {
                if (!startup.State.Resources.ContainsKey(typeof(T)))
                    throw new ArgumentException($"Declare '{typeof(T)}' with [State] or use it in [RunIf].");
                startup.Resources[typeof(T)] = value;
                return;
            }
            var commands = RequireUpdateCommands("SetState");
            if (!commands.Resources.TryGetValue(typeof(T), out var state))
                throw new ArgumentException($"Unregistered game state '{typeof(T)}'.");
            commands.Commands.Add(EncodeCommand(writer =>
            {
                writer.Write((byte)11);
                ScriptHost.WriteString(writer, state.Name);
                ScriptHost.WriteString(writer, member);
            }));
        }

        internal static void EcsInsertResource<T>(T value) where T : unmanaged
        {
            var collector = spawnCollector ?? throw new InvalidOperationException("Commands.InsertResource is only allowed during startup.");
            if (typeof(T).IsEnum) throw new ArgumentException("Use Commands.SetState to initialize game states.");
            if (!collector.State.Resources.ContainsKey(typeof(T)))
                throw new ArgumentException($"Type '{typeof(T)}' is not a registered resource.");
            if (!collector.Resources.TryAdd(typeof(T), value))
                throw new ArgumentException($"Duplicate startup resource '{typeof(T)}'.");
        }

        // Encode the entire tree before queuing it. Ordinary leaf spawns retain
        // the original component record. Branches start with -1 and child count.
        private static byte[] EncodeTree(object[] values, Dictionary<Type, EcsComponent> known)
        {
            if (values is not [Prefab root]) return EncodeEntity(values, known, "Spawn");
            void WriteNode(BinaryWriter writer, Prefab node, int depth)
            {
                if (depth > 64) throw new ArgumentException("Prefab exceeds 64 levels.");
                if (node.Children.Length != 0)
                {
                    writer.Write(-1);
                    writer.Write(node.Children.Length);
                }
                writer.Write(EncodeEntity(node.Components, known, "Spawn"));
                foreach (var child in node.Children) WriteNode(writer, child, depth + 1);
            }
            return EncodeCommand(writer => WriteNode(writer, root, 1));
        }

        internal static void EcsSpawn(object[] components)
        {
            if (commandCollector is { } commands)
            {
                commands.Commands.Add(EncodeCommand(writer =>
                {
                    writer.Write((byte)1);
                    writer.Write(EncodeTree(components, commands.Components));
                }));
                return;
            }
            var collector = spawnCollector
                ?? throw new InvalidOperationException("Commands.Spawn is only allowed during startup or an ECS update system or observer.");
            collector.Entities.Add(EncodeTree(components, collector.State.Components));
        }

        internal static void EcsSpawnChild(Entity parent, object[] components)
        {
            var collector = RequireUpdateCommands("SpawnChild");
            collector.Commands.Add(EncodeCommand(writer =>
            {
                writer.Write((byte)8);
                writer.Write(EntityId(parent, "SpawnChild"));
                writer.Write(EncodeTree(components, collector.Components));
            }));
        }

        internal static void EcsParent(Entity child, Entity? parent)
        {
            string method = parent.HasValue ? "SetParent" : "RemoveParent";
            var collector = RequireUpdateCommands(method);
            collector.Commands.Add(EncodeCommand(writer =>
            {
                writer.Write((byte)(parent.HasValue ? 9 : 10));
                writer.Write(EntityId(child, method));
                if (parent.HasValue) writer.Write(EntityId(parent.Value, method));
            }));
        }

        internal static void EcsDespawn(Entity entity)
        {
            var collector = RequireUpdateCommands("Despawn");
            ulong id = EntityId(entity, "Despawn");
            collector.Commands.Add(EncodeCommand(writer =>
            {
                writer.Write((byte)2);
                writer.Write(id);
            }));
        }

        internal static void EcsInsert(Entity entity, object[] components)
        {
            var collector = RequireUpdateCommands("Insert");
            ulong id = EntityId(entity, "Insert");
            byte[] record = EncodeEntity(components, collector.Components, "Insert");
            collector.Commands.Add(EncodeCommand(writer =>
            {
                writer.Write((byte)3);
                writer.Write(id);
                writer.Write(record);
            }));
        }

        internal static void EcsRemove<T>(Entity entity)
        {
            var collector = RequireUpdateCommands("Remove");
            ulong id = EntityId(entity, "Remove");
            var type = typeof(T);
            if (!collector.Components.TryGetValue(type, out var component))
                throw new ArgumentException($"Type '{type}' is not a registered component.");
            collector.Commands.Add(EncodeCommand(writer =>
            {
                writer.Write((byte)4);
                writer.Write(id);
                ScriptHost.WriteString(writer, component.Name);
            }));
        }

        private static CommandCollector RequireUpdateCommands(string command) =>
            commandCollector ?? throw new InvalidOperationException($"Commands.{command} is only allowed during an ECS update system or observer.");

        private static ulong EntityId(Entity entity, string command)
        {
            ulong id = entity.Id;
            if (id == 0)
                throw new ArgumentException($"Commands.{command} requires a valid entity handle.", nameof(entity));
            return id;
        }

        private static byte[] EncodeCommand(Action<BinaryWriter> write)
        {
            using var stream = new MemoryStream();
            using (var writer = new BinaryWriter(stream, ScriptHost.Utf8, leaveOpen: true)) write(writer);
            return stream.ToArray();
        }

        private static byte[] EncodeEntity(object[] components, Dictionary<Type, EcsComponent> known, string command)
        {
            if (components == null) throw new ArgumentNullException(nameof(components));
            if (components.Length == 0)
                throw new ArgumentException($"{command} requires at least one component.", nameof(components));
            using var stream = new MemoryStream();
            using (var writer = new BinaryWriter(stream, ScriptHost.Utf8, leaveOpen: true))
            {
                writer.Write(components.Length);
                var seen = new HashSet<Type>();
                foreach (object? item in components)
                {
                    if (item == null)
                        throw new ArgumentException($"{command}ed components must not be null.", nameof(components));
                    var type = item.GetType();
                    if (!known.TryGetValue(type, out var component))
                        throw new ArgumentException($"Type '{type}' is not a registered component.", nameof(components));
                    if (!seen.Add(type))
                        throw new ArgumentException($"Duplicate component '{component.Name}' in one entity.", nameof(components));
                    ScriptHost.WriteString(writer, component.Name);
                    writer.Write(component.Size);
                    component.Write(stream, item);
                }
            }
            return stream.ToArray();
        }
    }
}

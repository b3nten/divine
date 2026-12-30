using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Runtime.Loader;
using System.Security.Cryptography;
using System.Text;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.CSharp;
using Microsoft.CodeAnalysis.Emit;

namespace RustCS;

public static class ScriptHost
{
    internal static readonly UTF8Encoding Utf8 = new(encoderShouldEmitUTF8Identifier: false, throwOnInvalidBytes: true);
    public static void Log(string message) => Bridge.Emit(0, message);
    public static void OnUpdate(Action<float> callback) => Bridge.RegisterUpdate(callback);
    public static void Export(string name, Delegate callback) => Bridge.RegisterExport(name, callback);
    public static void ExportBatch<W, R>(string name, Action<Span<W>, ReadOnlySpan<R>, float> callback)
        where W : unmanaged where R : unmanaged => Bridge.RegisterBatch(name, callback);
    public static object? Invoke(string name, Type result, params object[] args) => Bridge.InvokeHost(name, result, args);

    public static bool ReadBool(BinaryReader reader)
    {
        ArgumentNullException.ThrowIfNull(reader);
        byte b = reader.ReadByte();
        return b <= 1 ? b != 0 : throw new ArgumentException($"Invalid bool byte {b}.");
    }
    public static unsafe string ReadString(BinaryReader reader)
    {
        ArgumentNullException.ThrowIfNull(reader);
        int length = reader.ReadInt32();
        if (length < 0) throw new ArgumentException($"Negative string length {length}.");
        if (length == 0) return "";
        Stream stream = reader.BaseStream;
        if (stream is UnmanagedMemoryStream unmanaged)
        {
            long remaining = unmanaged.Length - unmanaged.Position;
            if (length > remaining) throw new ArgumentException($"String length {length} exceeds remaining {remaining} byte(s).");
            string value = DecodeUtf8(new ReadOnlySpan<byte>(unmanaged.PositionPointer, length));
            unmanaged.Position += length;
            return value;
        }
        if (stream.CanSeek)
        {
            long remaining = stream.Length - stream.Position;
            if (length > remaining) throw new ArgumentException($"String length {length} exceeds remaining {remaining} byte(s).");
        }
        byte[] bytes = new byte[length];
        stream.ReadExactly(bytes);
        return DecodeUtf8(bytes);
    }
    public static void WriteString(BinaryWriter writer, string value)
    {
        ArgumentNullException.ThrowIfNull(writer);
        ArgumentNullException.ThrowIfNull(value);
        byte[] bytes;
        try { bytes = Utf8.GetBytes(value); }
        catch (EncoderFallbackException) { throw new ArgumentException("String is not valid Unicode."); }
        writer.Write(bytes.Length);
        writer.Write(bytes);
    }
    public static void WriteStruct<T>(BinaryWriter writer, T value) where T : struct, IRustValue
    {
        ArgumentNullException.ThrowIfNull(writer);
        value.Write(writer);
    }
    public static T ReadStruct<T>(BinaryReader reader) where T : struct, IRustValue
    {
        ArgumentNullException.ThrowIfNull(reader);
        T value = default;
        value.Read(reader);
        return value;
    }
    internal static string DecodeUtf8(ReadOnlySpan<byte> bytes)
    {
        try { return Utf8.GetString(bytes); }
        catch (DecoderFallbackException) { throw new ArgumentException("Invalid UTF-8."); }
    }
}

[AttributeUsage(AttributeTargets.Struct | AttributeTargets.Class, Inherited = false, AllowMultiple = false)]
public sealed class RustValueAttribute : Attribute
{
    public string Schema { get; }
    public RustValueAttribute(string schema)
    {
        ArgumentNullException.ThrowIfNull(schema);
        if (schema.Length == 0) throw new ArgumentException("Schema must not be empty.", nameof(schema));
        Schema = schema;
    }
}

[AttributeUsage(AttributeTargets.Struct, Inherited = false, AllowMultiple = false)]
public sealed class RustPodAttribute : Attribute
{
    public string Schema { get; }
    public RustPodAttribute(string schema)
    {
        ArgumentNullException.ThrowIfNull(schema);
        if (schema.Length == 0) throw new ArgumentException("Schema must not be empty.", nameof(schema));
        Schema = schema;
    }
}

public interface IRustValue
{
    void Write(BinaryWriter writer);
    void Read(BinaryReader reader);
}

public abstract class RustObject
{
    internal readonly ulong key;
    protected RustObject(ulong key) => this.key = key;

    // Each crossing may construct a fresh wrapper. Compare the Rust identity,
    // not the CLR allocation, without keeping a global proxy cache alive.
    public sealed override bool Equals(object? obj) =>
        obj is RustObject other && other.GetType() == GetType() && other.key == key;
    public sealed override int GetHashCode() => HashCode.Combine(GetType(), key);
    public static bool operator ==(RustObject? left, RustObject? right) => object.Equals(left, right);
    public static bool operator !=(RustObject? left, RustObject? right) => !object.Equals(left, right);
}

// Native contract: managed/ABI.md, managed/interop.md, managed/ecs.md and managed/mixed.md. Rust serializes calls.
public static unsafe partial class Bridge
{
    private const byte TagVoid = (byte)'v', TagBool = (byte)'b', TagInt = (byte)'i', TagUInt = (byte)'u',
        TagLong = (byte)'l', TagULong = (byte)'L', TagFloat = (byte)'f', TagDouble = (byte)'d', TagString = (byte)'s',
        TagStruct = (byte)'S';

    // Script statics live in a collectible ALC, but must share this bridge assembly.
    private sealed class Plugin() : AssemblyLoadContext(isCollectible: true)
    {
        public Action<float>? Update;
        public readonly Dictionary<string, Export> Exports = new(StringComparer.Ordinal);
        public readonly Dictionary<string, BatchExport> BatchExports = new(StringComparer.Ordinal);
        public EcsState? Ecs;
        public bool EcsStartupRan;
        protected override Assembly? Load(AssemblyName name) =>
            name.Name == typeof(ScriptHost).Assembly.GetName().Name ? typeof(ScriptHost).Assembly : null;
    }
    private sealed record Export(Delegate Callback, ValueSpec Return, ValueSpec[] Args);
    private sealed record BatchExport(BatchInvoker Invoke, string WritableDescriptor, string ReadableDescriptor, int WritableSize, int ReadableSize, string[]? Resources = null, Ecs.QueryColumn[]? Query = null);
    private delegate void BatchInvoker(void** columns, int count, float dt, ulong* entities, void** resources);
    // Keep CLR type references scoped to their plugin or the current call.
    private readonly record struct ValueSpec(byte Tag, string? Schema, Type ClrType);
    private readonly record struct WireType(byte Tag, string? Schema)
    {
        public bool Matches(ValueSpec spec) =>
            Tag == spec.Tag && (Tag != TagStruct || string.Equals(Schema, spec.Schema, StringComparison.Ordinal));
    }
    private static readonly Dictionary<long, Plugin> Plugins = new();
    private static long nextId;
    private static MetadataReference[]? references;
    private const int MaxCacheEntries = 16;
    private const long MaxCacheBytes = 16L * 1024 * 1024;
    private sealed record CacheEntry(byte[] Pe, byte[] Pdb);
    private sealed record SourceFile(string Path, string Text);
    private static readonly Dictionary<string, CacheEntry> Cache = new(StringComparer.Ordinal);
    private static readonly Queue<string> CacheOrder = new();
    private static long cacheBytes;
    [ThreadStatic] private static Plugin? starting;
    [ThreadStatic] private static void* ctx;
    [ThreadStatic] private static delegate* unmanaged[Cdecl]<void*, int, byte*, int, void> emitFn;
    [ThreadStatic] private static delegate* unmanaged[Cdecl]<void*, byte*, int, byte**, int> invokeFn;
    [ThreadStatic] private static bool active, emitting, invoking;

    // Delegate.Method reports only the last member of a multicast delegate.
    // An async void handler anywhere in the chain could outlive the native call.
    private static bool HasAsyncHandler(Delegate callback) => callback.GetInvocationList()
        .Any(handler => handler.Method.IsDefined(typeof(AsyncStateMachineAttribute)));

    internal static void RegisterUpdate(Action<float> callback)
    {
        var plugin = starting ?? throw new InvalidOperationException("Register update handlers during startup only.");
        ArgumentNullException.ThrowIfNull(callback);
        if (HasAsyncHandler(callback))
            throw new InvalidOperationException("ScriptHost.OnUpdate requires a synchronous handler.");
        plugin.Update += callback;
    }
    internal static void RegisterExport(string name, Delegate callback)
    {
        var plugin = starting ?? throw new InvalidOperationException("Register exports during startup only.");
        if (string.IsNullOrWhiteSpace(name)) throw new ArgumentException("Export name must not be blank.", nameof(name));
        ArgumentNullException.ThrowIfNull(callback);
        if (plugin.Exports.ContainsKey(name) || plugin.BatchExports.ContainsKey(name))
            throw new InvalidOperationException($"Export '{name}' is already registered; export names must be unique.");
        plugin.Exports.Add(name, CreateExport(name, callback));
    }
    internal static void RegisterBatch<W, R>(string name, Action<Span<W>, ReadOnlySpan<R>, float> callback)
        where W : unmanaged where R : unmanaged
    {
        var plugin = starting ?? throw new InvalidOperationException("Register exports during startup only.");
        if (string.IsNullOrWhiteSpace(name)) throw new ArgumentException("Export name must not be blank.", nameof(name));
        ArgumentNullException.ThrowIfNull(callback);
        if (plugin.Exports.ContainsKey(name) || plugin.BatchExports.ContainsKey(name))
            throw new InvalidOperationException($"Export '{name}' is already registered; export names must be unique.");
        if (HasAsyncHandler(callback))
            throw new ArgumentException($"Export '{name}' must be synchronous; async callbacks are not supported.", nameof(callback));
        var (writable, writableSize) = PodLayout<W>(name, "writable");
        var (readable, readableSize) = PodLayout<R>(name, "readable");
        BatchInvoker invoke = (columns, count, dt, _, _) => callback(
            new Span<W>(columns[0], count), new ReadOnlySpan<R>(columns[1], count), dt);
        plugin.BatchExports.Add(name, new BatchExport(invoke, writable, readable, writableSize, readableSize));
    }
    private static (string Descriptor, int Size) PodLayout<T>(string export, string column) where T : unmanaged
    {
        var type = typeof(T);
        if (!type.IsValueType || type.IsEnum || type.IsPrimitive || type.IsGenericType || type.ContainsGenericParameters)
            throw new ArgumentException($"Export '{export}' {column} type '{type}' must be a non-generic POD struct.");
        var pod = type.GetCustomAttribute<RustPodAttribute>(inherit: false)
            ?? throw new ArgumentException($"Export '{export}' {column} type '{type}' must have [RustPodAttribute].");
        if (type.StructLayoutAttribute is not { Value: LayoutKind.Explicit } layout || layout.Size <= 0)
            throw new ArgumentException($"Export '{export}' {column} type '{type}' must use explicit StructLayout with a positive Size.");
        if (!IsCanonicalName(type.Name))
            throw new ArgumentException($"Export '{export}' {column} type name '{type.Name}' is not canonical UpperCamelCase.");
        var fields = type.GetFields(BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance | BindingFlags.Static);
        if (fields.Length == 0)
            throw new ArgumentException($"Export '{export}' {column} type '{type}' must have at least one field.");
        var ordered = new List<(int Offset, FieldInfo Field, byte Tag, int Size)>(fields.Length);
        foreach (var field in fields)
        {
            if (field.IsStatic || !field.IsPublic)
                throw new ArgumentException($"Export '{export}' {column} type '{type}' field '{field.Name}' must be a public instance field.");
            if (!IsCanonicalName(field.Name))
                throw new ArgumentException($"Export '{export}' {column} type '{type}' field name '{field.Name}' is not canonical UpperCamelCase.");
            if (!PodField(field.FieldType, out byte tag, out int size))
                throw new ArgumentException($"Export '{export}' {column} type '{type}' field '{field.Name}' has unsupported type '{field.FieldType}'.");
            var offset = field.GetCustomAttribute<FieldOffsetAttribute>(inherit: false)
                ?? throw new ArgumentException($"Export '{export}' {column} type '{type}' field '{field.Name}' must have [FieldOffset].");
            if (offset.Value < 0)
                throw new ArgumentException($"Export '{export}' {column} type '{type}' field '{field.Name}' has negative offset {offset.Value}.");
            ordered.Add((offset.Value, field, tag, size));
        }
        ordered.Sort((a, b) => a.Offset.CompareTo(b.Offset));
        var schema = new StringBuilder(type.Name).Append('{');
        var offsets = new StringBuilder();
        int expected = 0;
        for (int i = 0; i < ordered.Count; i++)
        {
            var (offset, field, tag, size) = ordered[i];
            if (offset != expected)
                throw new ArgumentException($"Export '{export}' {column} type '{type}' field '{field.Name}' offset {offset} is not contiguous (expected {expected}).");
            if (i != 0) { schema.Append(','); offsets.Append(','); }
            schema.Append(field.Name).Append(':').Append((char)tag);
            offsets.Append(offset);
            expected = checked(expected + size);
        }
        schema.Append('}');
        if (expected != layout.Size || expected != sizeof(T))
            throw new ArgumentException($"Export '{export}' {column} type '{type}' declares size {layout.Size}, CLR stride {sizeof(T)}, expected {expected}.");
        string canonical = schema.ToString();
        if (!string.Equals(pod.Schema, canonical, StringComparison.Ordinal))
            throw new ArgumentException($"Export '{export}' {column} type '{type}' RustPodAttribute schema '{pod.Schema}' does not match layout schema '{canonical}'.");
        return ($"{canonical}/{expected}/{offsets}", expected);
    }
    private static bool IsCanonicalName(string name)
    {
        if (name.Length == 0 || name[0] is < 'A' or > 'Z') return false;
        foreach (char c in name)
            if (!char.IsAsciiLetterOrDigit(c)) return false;
        return true;
    }
    private static bool PodField(Type type, out byte tag, out int size)
    {
        tag = type == typeof(int) ? TagInt : type == typeof(uint) ? TagUInt : type == typeof(long) ? TagLong
            : type == typeof(ulong) ? TagULong : type == typeof(float) ? TagFloat : type == typeof(double) ? TagDouble : (byte)0;
        size = tag is TagInt or TagUInt or TagFloat ? 4 : tag is TagLong or TagULong or TagDouble ? 8 : 0;
        return tag != 0;
    }

    private static Export CreateExport(string name, Delegate callback)
    {
        if (HasAsyncHandler(callback))
            throw new ArgumentException($"Export '{name}' must be synchronous; async callbacks are not supported.", nameof(callback));
        var invoke = callback.GetType().GetMethod("Invoke")
            ?? throw new ArgumentException($"Export '{name}' does not have a delegate Invoke method.", nameof(callback));
        ValueSpec returnSpec;
        if (invoke.ReturnType == typeof(void)) returnSpec = new ValueSpec(TagVoid, null, typeof(void));
        else if (invoke.ReturnType.IsByRef)
            throw new ArgumentException($"Export '{name}' cannot return by reference.", nameof(callback));
        else returnSpec = SpecOf(invoke.ReturnType)
            ?? throw new ArgumentException($"Export '{name}' has unsupported return type '{invoke.ReturnType}'.", nameof(callback));
        var parameters = invoke.GetParameters();
        if (parameters.Length > 4) throw new ArgumentException($"Export '{name}' supports at most 4 parameters.", nameof(callback));
        var argSpecs = new ValueSpec[parameters.Length];
        for (int i = 0; i < parameters.Length; i++)
        {
            var p = parameters[i];
            if (p.ParameterType.IsByRef || p.IsOut) throw new ArgumentException($"Export '{name}' parameter '{p.Name}' cannot be ref, out, or in.", nameof(callback));
            argSpecs[i] = SpecOf(p.ParameterType) ?? throw new ArgumentException($"Export '{name}' parameter '{p.Name}' has unsupported type '{p.ParameterType}'.", nameof(callback));
        }
        return new Export(callback, returnSpec, argSpecs);
    }

    internal static object? InvokeHost(string name, Type result, object[] args)
    {
        if (string.IsNullOrWhiteSpace(name)) throw new ArgumentException("Host function name must not be blank.", nameof(name));
        ArgumentNullException.ThrowIfNull(result);
        ArgumentNullException.ThrowIfNull(args);
        if (args.Length > 4) throw new ArgumentException("Host calls support at most 4 arguments.", nameof(args));
        ValueSpec returnSpec = result == typeof(void)
            ? new ValueSpec(TagVoid, null, result)
            : SpecOf(result) ?? throw new ArgumentException($"Unsupported host call result type '{result}'.", nameof(result));
        var fn = invokeFn;
        if (fn == null) throw new InvalidOperationException("Host calls require an active dispatch call.");
        if (invoking) throw new InvalidOperationException("Re-entrant host calls are not supported.");
        using var stream = new MemoryStream();
        using (var writer = new BinaryWriter(stream, ScriptHost.Utf8, leaveOpen: true))
        {
            ScriptHost.WriteString(writer, name);
            WriteWireType(writer, returnSpec);
            writer.Write((byte)args.Length);
            for (int i = 0; i < args.Length; i++)
            {
                object arg = args[i] ?? throw new ArgumentException(
                    $"Host call '{name}' argument {i} is null; arguments must not be null.", nameof(args));
                var argSpec = SpecOf(arg.GetType()) ?? throw new ArgumentException(
                    $"Host call '{name}' argument {i} has unsupported type '{arg.GetType()}'.", nameof(args));
                WriteWireType(writer, argSpec);
                WriteValue(writer, argSpec, arg);
            }
        }
        byte[] request = stream.GetBuffer();
        int requestLength = (int)stream.Length;
        invoking = true;
        try
        {
            fixed (byte* requestPtr = request)
            {
                byte* reply = null;
                int count = fn(ctx, requestPtr, requestLength, &reply);
                if (count > 0)
                {
                    if (reply == null) throw new InvalidOperationException($"Host call '{name}' returned a null reply pointer.");
                    return DecodeResponse(reply, count, returnSpec, name);
                }
                if (count < 0)
                {
                    long errorLength = -(long)count;
                    if (errorLength > int.MaxValue || (reply == null && errorLength > 0))
                        throw new InvalidOperationException($"Host call '{name}' returned an invalid error reply.");
                    string message = errorLength == 0 ? "" : Encoding.UTF8.GetString(new ReadOnlySpan<byte>(reply, (int)errorLength));
                    throw new InvalidOperationException(message.Length == 0 ? $"Host call '{name}' failed." : $"Host call '{name}' failed: {message}");
                }
                throw new InvalidOperationException($"Host call '{name}' returned an empty reply.");
            }
        }
        finally { invoking = false; }
    }

    internal static void Emit(int kind, string message)
    {
        if (message == null) throw new ArgumentNullException(nameof(message));
        byte[] bytes = Encoding.UTF8.GetBytes(message);
        EmitBytes(kind, bytes, bytes.Length);
    }
    private static void EmitBytes(int kind, byte[] bytes, int length)
    {
        if (emitFn == null) throw new InvalidOperationException("Host emit requires a host call.");
        if (emitting) throw new InvalidOperationException("Re-entrant emit is not allowed.");
        emitting = true;
        try { fixed (byte* data = bytes) emitFn(ctx, kind, data, length); }
        finally { emitting = false; }
    }
    private static void ReportError(Exception error)
    {
        string message;
        try { message = error.GetBaseException().ToString() ?? "Managed exception"; }
        catch (Exception) { message = "Failed to format managed exception"; }
        try { Emit(1, message); } catch (Exception) { }
    }

    [UnmanagedCallersOnly(CallConvs = new[] { typeof(CallConvCdecl) })]
    public static long DispatchV14(int op, long id, byte* payload, int len, float dt, void* context,
        delegate* unmanaged[Cdecl]<void*, int, byte*, int, void> emit,
        delegate* unmanaged[Cdecl]<void*, byte*, int, byte**, int> invoke,
        void** columns, int width, int count, ulong* entities, void** resources, int resourceCount)
    {
        if (active)
        {
            try { Emit(1, "Re-entrant bridge call is not allowed."); } catch (Exception) { }
            return -1;
        }
        active = true;
        starting = null;
        ctx = context; emitFn = emit; invokeFn = invoke;
        try
        {
            switch (op)
            {
                case 1:
                    DecodeLoadPayload(payload, len, out var path, out var hostSource);
                    return Load(path, hostSource, null);
                case 2:
                    GetPlugin(id).Update?.Invoke(dt);
                    return 0;
                case 3:
                    var plugin = GetPlugin(id);
                    Plugins.Remove(id);
                    plugin.Update = null; plugin.Exports.Clear(); plugin.BatchExports.Clear(); plugin.Ecs = null; plugin.Unload();
                    return 0;
                case 4:
                    InvokeExport(GetPlugin(id), payload, len);
                    return 0;
                case 7:
                    InvokeBatch(GetPlugin(id), payload, len, dt, columns, width, count, entities, resources, resourceCount);
                    return 0;
                case 8:
                    // Check the named batch signature without invoking its handler.
                    DecodeBatch(GetPlugin(id), payload, len);
                    return 0;
                case 5:
                    DecodeLoadPayload(payload, len, out var probePath, out var probeHost);
                    var probe = Snapshot(probePath, probeHost);
                    EmitBytes(2, probe.Fingerprint, probe.Fingerprint.Length);
                    return 0;
                case 6:
                    DecodeConditionalPayload(payload, len, out var expected, out var condPath, out var condHost);
                    return Load(condPath, condHost, expected);
                case 9:
                    EmitEcsManifest(GetPlugin(id));
                    return 0;
                case 10:
                    EmitEcsStartup(GetPlugin(id));
                    return 0;
                case 11:
                    var ecs = GetPlugin(id).Ecs ?? throw new InvalidOperationException("Input requires ECS discovery.");
                    var input = new ReadOnlySpan<byte>(payload, len);
                    if (ecs.Input == null || !ecs.Input.Matches(input))
                        ecs.Input = new Ecs.Input(input);
                    return 0;
                case 12:
                    SetMessages(GetPlugin(id), payload, len);
                    return 0;
                case 13:
                    InvokeObserver(GetPlugin(id), payload, len);
                    return 0;
                default:
                    throw new ArgumentException($"Unknown opcode: {op}");
            }
        }
        catch (Exception error) { ReportError(error); return -1; }
        finally { starting = null; ctx = null; emitFn = null; invokeFn = null; active = false; }
    }
    private static Plugin GetPlugin(long id) =>
        Plugins.TryGetValue(id, out var plugin) ? plugin : throw new ArgumentException($"Unknown plugin id: {id}.");
    private static void InvokeExport(Plugin plugin, byte* payload, int len)
    {
        var (export, args) = DecodeRequest(plugin, payload, len);
        object? result = export.Callback.DynamicInvoke(args);
        using var stream = new MemoryStream();
        using (var writer = new BinaryWriter(stream, ScriptHost.Utf8, leaveOpen: true))
        {
            WriteWireType(writer, export.Return);
            if (export.Return.Tag != TagVoid) WriteValue(writer, export.Return, result);
        }
        EmitBytes(2, stream.GetBuffer(), (int)stream.Length);
    }
    private static void InvokeBatch(Plugin plugin, byte* payload, int len, float dt, void** columns, int width, int count, ulong* entities, void** resources, int resourceCount)
    {
        var export = DecodeBatch(plugin, payload, len);
        if (count < 0) throw new ArgumentException($"Batch element count must not be negative: {count}.");
        if (width != (export.Query?.Length ?? 2) || (width != 0 && columns == null))
            throw new ArgumentException("Batch column count mismatch.");
        if (export.Query is { } query)
        {
            if (width == 0 && count != 0)
                throw new ArgumentException("Query-free system received entity rows.");
            for (int i = 0; i < width; i++)
            {
                var term = query[i];
                if (term.Mode is '+' or '-')
                {
                    if (columns[i] != null) throw new ArgumentException("Filter received a data pointer.");
                }
                else if (columns[i] != null || term.Mode is 'W' or 'R')
                    CheckBuffer(columns[i], count, term.Size, term.Type.Name);
            }
        }
        else
        {
            CheckBuffer(columns[0], count, export.WritableSize, "writable");
            CheckBuffer(columns[1], count, export.ReadableSize, "readable");
        }
        if (resourceCount != (export.Resources?.Length ?? 0) || (resourceCount > 0 && resources == null))
            throw new ArgumentException("Batch resource count mismatch.");
        for (int i = 0; i < resourceCount; i++)
            if (resources[i] == null) throw new ArgumentException($"Missing resource {i}.");
        export.Invoke(columns, count, dt, entities, resources);
    }
    private static void CheckBuffer(void* buffer, int count, int size, string column)
    {
        if ((long)count * size > int.MaxValue)
            throw new ArgumentException($"Batch {column} byte size exceeds Int32.MaxValue.");
        if (count > 0 && buffer == null)
            throw new ArgumentException($"Batch {column} buffer is null for {count} element(s).");
    }
    private static BatchExport DecodeBatch(Plugin plugin, byte* payload, int len)
    {
        using var stream = Payload(payload, len);
        using var reader = new BinaryReader(stream, ScriptHost.Utf8, leaveOpen: true);
        try
        {
            string name = ScriptHost.ReadString(reader);
            if (string.IsNullOrWhiteSpace(name)) throw new ArgumentException("Batch request: function name must not be blank.");
            string writable = ScriptHost.ReadString(reader);
            string readable = ScriptHost.ReadString(reader);
            if (!plugin.BatchExports.TryGetValue(name, out var export))
                throw new InvalidOperationException($"Unknown batch export '{name}'.");
            if (!string.Equals(writable, export.WritableDescriptor, StringComparison.Ordinal))
                throw new InvalidOperationException($"Batch export '{name}' writable descriptor mismatch: expected '{export.WritableDescriptor}', got '{writable}'.");
            if (!string.Equals(readable, export.ReadableDescriptor, StringComparison.Ordinal))
                throw new InvalidOperationException($"Batch export '{name}' readable descriptor mismatch: expected '{export.ReadableDescriptor}', got '{readable}'.");
            if (export.Resources != null)
                foreach (var expected in export.Resources)
                    if (expected != ScriptHost.ReadString(reader))
                        throw new InvalidOperationException($"Batch export '{name}' resource descriptor mismatch: expected '{expected}'.");
            long trailing = stream.Length - stream.Position;
            if (trailing != 0) throw new ArgumentException($"Batch request: {trailing} trailing byte(s).");
            return export;
        }
        catch (EndOfStreamException) { throw new ArgumentException("Batch request: truncated."); }
    }
    private static (Export Export, object?[]? Args) DecodeRequest(Plugin plugin, byte* payload, int len)
    {
        using var stream = Payload(payload, len);
        using var reader = new BinaryReader(stream, ScriptHost.Utf8, leaveOpen: true);
        try
        {
            string name = ScriptHost.ReadString(reader);
            if (string.IsNullOrWhiteSpace(name)) throw new ArgumentException("Request: function name must not be blank.");
            WireType returnType = ReadWireType(reader, allowVoid: true, "Request");
            int argCount = reader.ReadByte();
            if (argCount > 4) throw new ArgumentException($"Request: at most 4 arguments are supported, got {argCount}.");
            if (!plugin.Exports.TryGetValue(name, out var export))
                throw new InvalidOperationException($"Unknown script export '{name}'.");
            if (!returnType.Matches(export.Return))
                throw new InvalidOperationException($"Export '{name}' signature mismatch: expects {Describe(export.Return)} return, got {Describe(returnType)}.");
            if (argCount != export.Args.Length)
                throw new InvalidOperationException($"Export '{name}' signature mismatch: expects {export.Args.Length} argument(s), got {argCount}.");
            object?[]? args = argCount == 0 ? null : new object?[argCount];
            for (int i = 0; i < argCount; i++)
            {
                WireType argType = ReadWireType(reader, allowVoid: false, $"Request argument {i}");
                if (!argType.Matches(export.Args[i]))
                    throw new InvalidOperationException($"Export '{name}' signature mismatch: argument {i} expects {Describe(export.Args[i])}, got {Describe(argType)}.");
                args![i] = ReadValue(reader, export.Args[i]);
            }
            long trailing = stream.Length - stream.Position;
            if (trailing != 0) throw new ArgumentException($"Request: {trailing} trailing byte(s).");
            return (export, args);
        }
        catch (EndOfStreamException) { throw new ArgumentException("Request: truncated."); }
    }

    private static UnmanagedMemoryStream Payload(byte* payload, int len)
    {
        if (len < 0) throw new ArgumentException($"Negative payload length: {len}.");
        if (payload == null || len == 0) throw new ArgumentException(payload == null ? "Payload pointer is null." : "Payload is empty.");
        return new UnmanagedMemoryStream(payload, len);
    }
    private static void DecodeLoadPayload(byte* payload, int len, out string path, out string hostSource)
    {
        using var stream = Payload(payload, len);
        using var reader = new BinaryReader(stream, ScriptHost.Utf8, leaveOpen: true);
        try
        {
            path = ScriptHost.ReadString(reader);
            if (string.IsNullOrWhiteSpace(path)) throw new ArgumentException("Load payload: path must not be blank.");
            int remaining = (int)(stream.Length - stream.Position);
            hostSource = remaining == 0 ? "" : ScriptHost.DecodeUtf8(new ReadOnlySpan<byte>(stream.PositionPointer, remaining));
        }
        catch (EndOfStreamException) { throw new ArgumentException("Load payload: truncated."); }
    }
    private static void DecodeConditionalPayload(byte* payload, int len, out byte[] expected, out string path, out string hostSource)
    {
        if (payload == null) throw new ArgumentException("Payload pointer is null.");
        if (len < 32) throw new ArgumentException("Conditional load payload: truncated fingerprint.");
        expected = new ReadOnlySpan<byte>(payload, 32).ToArray();
        DecodeLoadPayload(payload + 32, len - 32, out path, out hostSource);
    }
    private static object? DecodeResponse(byte* reply, int count, ValueSpec expected, string name)
    {
        using var stream = new UnmanagedMemoryStream(reply, count);
        using var reader = new BinaryReader(stream, ScriptHost.Utf8, leaveOpen: true);
        try
        {
            WireType type = ReadWireType(reader, allowVoid: true, $"Host call '{name}' reply");
            if (!type.Matches(expected))
                throw new InvalidOperationException($"Host call '{name}' returned {Describe(type)}, expected {Describe(expected)}.");
            object? value = expected.Tag == TagVoid ? null : ReadValue(reader, expected);
            long trailing = stream.Length - stream.Position;
            if (trailing != 0) throw new ArgumentException($"Host call '{name}' reply: {trailing} trailing byte(s).");
            return value;
        }
        catch (EndOfStreamException) { throw new ArgumentException($"Host call '{name}' reply: truncated."); }
    }
    private static bool IsHandleSchema(string? schema) => schema is { Length: > 1 } && schema[0] == '@';
    private static bool IsHandle(ValueSpec spec) => spec.Tag == TagStruct && IsHandleSchema(spec.Schema);
    private static string? ProxySchema(Type t)
    {
        if (!t.IsClass || !t.IsVisible || !t.IsSealed || t.IsGenericType || !typeof(RustObject).IsAssignableFrom(t)) return null;
        var attribute = t.GetCustomAttribute<RustValueAttribute>(inherit: false);
        if (attribute == null || !IsHandleSchema(attribute.Schema)) return null;
        if (t.GetConstructors(BindingFlags.Instance | BindingFlags.Public).Length != 0) return null;
        if (t.GetConstructor(BindingFlags.Instance | BindingFlags.NonPublic, null, new[] { typeof(ulong) }, null) == null) return null;
        return attribute.Schema;
    }
    private static ValueSpec? SpecOf(Type t)
    {
        if (t == typeof(bool)) return new ValueSpec(TagBool, null, t);
        if (t == typeof(int)) return new ValueSpec(TagInt, null, t);
        if (t == typeof(uint)) return new ValueSpec(TagUInt, null, t);
        if (t == typeof(long)) return new ValueSpec(TagLong, null, t);
        if (t == typeof(ulong)) return new ValueSpec(TagULong, null, t);
        if (t == typeof(float)) return new ValueSpec(TagFloat, null, t);
        if (t == typeof(double)) return new ValueSpec(TagDouble, null, t);
        if (t == typeof(string)) return new ValueSpec(TagString, null, t);
        if (ProxySchema(t) is { } handleSchema) return new ValueSpec(TagStruct, handleSchema, t);
        if (t.IsValueType && !t.IsPrimitive && !t.IsEnum && typeof(IRustValue).IsAssignableFrom(t))
        {
            var attribute = t.GetCustomAttribute<RustValueAttribute>(inherit: false);
            if (attribute != null && !IsHandleSchema(attribute.Schema)) return new ValueSpec(TagStruct, attribute.Schema, t);
        }
        return null;
    }
    private static bool IsScalarTag(byte tag) =>
        tag is TagBool or TagInt or TagUInt or TagLong or TagULong or TagFloat or TagDouble or TagString;
    private static WireType ReadWireType(BinaryReader reader, bool allowVoid, string context)
    {
        byte tag = reader.ReadByte();
        if (tag == TagStruct)
        {
            string schema = ScriptHost.ReadString(reader);
            if (schema.Length == 0) throw new ArgumentException($"{context}: empty struct schema.");
            return new WireType(tag, schema);
        }
        if (tag == TagVoid)
        {
            if (!allowVoid) throw new ArgumentException($"{context}: invalid type tag 0x{tag:x2}.");
            return new WireType(tag, null);
        }
        if (!IsScalarTag(tag)) throw new ArgumentException($"{context}: invalid type tag 0x{tag:x2}.");
        return new WireType(tag, null);
    }
    private static void WriteWireType(BinaryWriter writer, ValueSpec spec)
    {
        writer.Write(spec.Tag);
        if (spec.Tag == TagStruct) ScriptHost.WriteString(writer, spec.Schema!);
    }
    private static string Describe(byte tag, string? schema) =>
        tag == TagStruct ? (IsHandleSchema(schema) ? $"handle '{schema}'" : $"struct '{schema}'") : DescribeTag(tag);
    private static string Describe(ValueSpec spec) => Describe(spec.Tag, spec.Schema);
    private static string Describe(WireType type) => Describe(type.Tag, type.Schema);
    private static string DescribeTag(byte tag) => tag switch
    {
        TagVoid => "void", TagBool => "bool", TagInt => "int", TagUInt => "uint", TagLong => "long", TagULong => "ulong",
        TagFloat => "float", TagDouble => "double", TagString => "string", TagStruct => "struct", _ => $"tag 0x{tag:x2}",
    };
    private static object? ReadValue(BinaryReader reader, ValueSpec spec)
    {
        if (spec.Tag == TagStruct)
        {
            if (IsHandle(spec))
            {
                ulong key = reader.ReadUInt64();
                var ctor = spec.ClrType.GetConstructor(BindingFlags.Instance | BindingFlags.NonPublic, null, new[] { typeof(ulong) }, null)
                    ?? throw new InvalidOperationException($"Unsupported object proxy type '{spec.ClrType}'.");
                return ctor.Invoke(new object[] { key });
            }
            object value = Activator.CreateInstance(spec.ClrType)
                ?? throw new InvalidOperationException($"Could not create struct value of type '{spec.ClrType}'.");
            ((IRustValue)value).Read(reader);
            return value;
        }
        return ReadScalar(reader, spec.Tag);
    }
    private static object ReadScalar(BinaryReader reader, byte tag) => tag switch
    {
        TagBool => ScriptHost.ReadBool(reader),
        TagInt => reader.ReadInt32(), TagUInt => reader.ReadUInt32(), TagLong => reader.ReadInt64(),
        TagULong => reader.ReadUInt64(), TagFloat => reader.ReadSingle(), TagDouble => reader.ReadDouble(),
        TagString => ScriptHost.ReadString(reader),
        TagVoid => throw new ArgumentException("Void tag cannot be used for a value."),
        _ => throw new ArgumentException($"Unknown type tag 0x{tag:x2}."),
    };
    private static void WriteValue(BinaryWriter writer, ValueSpec spec, object? value)
    {
        if (spec.Tag == TagVoid) return;
        if (spec.Tag == TagStruct)
        {
            if (IsHandle(spec))
            {
                if (value is not RustObject handle || value.GetType() != spec.ClrType)
                    throw new InvalidOperationException($"Expected handle '{spec.Schema}' value, got {(value == null ? "null" : $"'{value.GetType()}'")}.");
                writer.Write(handle.key);
                return;
            }
            if (value == null || !spec.ClrType.IsInstanceOfType(value))
                throw new InvalidOperationException($"Expected struct '{spec.Schema}' value, got {(value == null ? "null" : $"'{value.GetType()}'")}.");
            ((IRustValue)value).Write(writer);
            return;
        }
        WriteScalar(writer, spec.Tag, value);
    }
    private static void WriteScalar(BinaryWriter writer, byte tag, object? value)
    {
        if (tag == TagBool && value is bool b) writer.Write(b);
        else if (tag == TagInt && value is int i) writer.Write(i);
        else if (tag == TagUInt && value is uint u) writer.Write(u);
        else if (tag == TagLong && value is long l) writer.Write(l);
        else if (tag == TagULong && value is ulong ul) writer.Write(ul);
        else if (tag == TagFloat && value is float f) writer.Write(f);
        else if (tag == TagDouble && value is double d) writer.Write(d);
        else if (tag == TagString && value is string s) ScriptHost.WriteString(writer, s);
        else throw new InvalidOperationException($"Expected {DescribeTag(tag)} value, got {(value == null ? "null" : $"'{value.GetType()}'")}.");
    }

    private static IEnumerable<string> Sources(string path)
    {
        if (File.Exists(path))
        {
            if (!path.EndsWith(".cs", StringComparison.OrdinalIgnoreCase)) throw new ArgumentException($"Expected a .cs file: {path}");
            yield return path;
            yield break;
        }
        // Don't follow directory symlinks or Windows junctions into cycles.
        var options = new EnumerationOptions { AttributesToSkip = FileAttributes.ReparsePoint, IgnoreInaccessible = false };
        foreach (var item in new DirectoryInfo(path).EnumerateFileSystemInfos("*", options))
        {
            if (item is DirectoryInfo)
            {
                if (item.Name.ToLowerInvariant() is "bin" or "obj" or ".git" or ".rust-cs") continue;
                foreach (var file in Sources(item.FullName)) yield return file;
            }
            else if (item.Extension.Equals(".cs", StringComparison.OrdinalIgnoreCase)) yield return item.FullName;
        }
    }

    private static MetadataReference[] References()
    {
        // hostfxr supplies framework assembly paths; no SDK or NuGet restore needed.
        var paths = (string)AppContext.GetData("TRUSTED_PLATFORM_ASSEMBLIES")!;
        return paths.Split(Path.PathSeparator, StringSplitOptions.RemoveEmptyEntries).Append(typeof(ScriptHost).Assembly.Location)
            .Distinct(StringComparer.Ordinal).Select(path => MetadataReference.CreateFromFile(path)).ToArray();
    }

    private static (SourceFile[] Files, byte[] Fingerprint) Snapshot(string path, string hostSource)
    {
        var files = Sources(path).Order(StringComparer.Ordinal)
            .Select(file => new SourceFile(file, File.ReadAllText(file))).ToArray();
        return (files, Fingerprint(hostSource, files));
    }

    private static byte[] Fingerprint(string hostSource, SourceFile[] files)
    {
        // Process-local key. Hash length-delimited UTF-16 spans directly; don't
        // build a second copy of the entire source tree on every watch tick.
        using var hash = IncrementalHash.CreateHash(HashAlgorithmName.SHA256);
        void Append(string value)
        {
            Span<byte> size = stackalloc byte[sizeof(int)];
            System.Buffers.Binary.BinaryPrimitives.WriteInt32LittleEndian(size, value.Length);
            hash.AppendData(size);
            hash.AppendData(MemoryMarshal.AsBytes(value.AsSpan()));
        }
        Append(hostSource);
        foreach (var file in files)
        {
            Append(file.Path);
            Append(file.Text);
        }
        return hash.GetHashAndReset();
    }

    private static void CacheStore(string key, byte[] pe, byte[] pdb)
    {
        long size = (long)pe.Length + pdb.Length;
        if (size > MaxCacheBytes) return;
        while (Cache.Count >= MaxCacheEntries || cacheBytes + size > MaxCacheBytes)
        {
            string oldest = CacheOrder.Dequeue();
            if (Cache.Remove(oldest, out var evicted)) cacheBytes -= (long)evicted.Pe.Length + evicted.Pdb.Length;
        }
        Cache.Add(key, new CacheEntry(pe, pdb));
        CacheOrder.Enqueue(key);
        cacheBytes += size;
    }

    private static void EmitLoadResult(byte[] fingerprint, bool cacheHit)
    {
        byte[] result = new byte[fingerprint.Length + 1];
        fingerprint.CopyTo(result, 0);
        result[^1] = cacheHit ? (byte)1 : (byte)0;
        EmitBytes(2, result, result.Length);
    }

    private static long Load(string path, string hostSource, byte[]? expectedFingerprint)
    {
        var snapshot = Snapshot(path, hostSource);
        if (expectedFingerprint != null && !snapshot.Fingerprint.AsSpan().SequenceEqual(expectedFingerprint)) return 0;
        if (snapshot.Files.Length == 0) throw new ArgumentException($"Found no .cs files in {path}");
        string key = Convert.ToHexString(snapshot.Fingerprint);
        byte[] peBytes, pdbBytes;
        bool cacheHit;
        if (Cache.TryGetValue(key, out var cached))
        {
            peBytes = cached.Pe;
            pdbBytes = cached.Pdb;
            cacheHit = true;
        }
        else
        {
            cacheHit = false;
            var trees = new List<SyntaxTree> { CSharpSyntaxTree.ParseText(hostSource, path: "RustCS.Host.g.cs", encoding: Encoding.UTF8) };
            trees.AddRange(snapshot.Files.Select(file => CSharpSyntaxTree.ParseText(file.Text, path: file.Path, encoding: Encoding.UTF8)));
            var compilation = CSharpCompilation.Create("RustCS.Script", trees, references ??= References(),
                new CSharpCompilationOptions(OutputKind.ConsoleApplication, optimizationLevel: OptimizationLevel.Release));
            using var pe = new MemoryStream();
            using var pdb = new MemoryStream();
            var result = compilation.Emit(pe, pdb, options: new EmitOptions(debugInformationFormat: DebugInformationFormat.PortablePdb));
            if (!result.Success)
            {
                foreach (var d in result.Diagnostics.Where(d => d.Severity == DiagnosticSeverity.Error)) Emit(1, d.Location.IsInSource ? d.ToString() : $"{path}: {d}");
                return -1;
            }
            // Check the source symbol; the compiler wraps Task-returning Main in a sync stub.
            var main = compilation.GetEntryPoint(default)!;
            // A top-level statement otherwise silently takes precedence over
            // the generated ECS Main, running user code instead of discovery.
            var ecsEntry = compilation.GetTypeByMetadataName("RustCsEcsEntry");
            if (ecsEntry?.Locations.FirstOrDefault()?.SourceTree == trees[0] &&
                !SymbolEqualityComparer.Default.Equals(main.ContainingType, ecsEntry))
                throw new ArgumentException($"{path}: ECS scripts must use [System] methods, not top-level statements.");
            if (main.IsAsync || !(main.ReturnsVoid || main.ReturnType.SpecialType == SpecialType.System_Int32))
                throw new ArgumentException($"{path}: async entry points are not supported");
            peBytes = pe.ToArray();
            pdbBytes = pdb.ToArray();
            CacheStore(key, peBytes, pdbBytes);
        }
        using var peStream = new MemoryStream(peBytes, writable: false);
        using var pdbStream = new MemoryStream(pdbBytes, writable: false);
        var plugin = new Plugin();
        try
        {
            var entry = plugin.LoadFromStream(peStream, pdbStream).EntryPoint!;
            starting = plugin;
            var status = entry.Invoke(null, entry.GetParameters().Length == 0 ? null : new object[] { Array.Empty<string>() });
            if (status is int code && code != 0) throw new InvalidOperationException($"{path}: startup returned {code}");
            EmitLoadResult(snapshot.Fingerprint, cacheHit);
            long id = ++nextId;
            Plugins.Add(id, plugin);
            return id;
        }
        catch { plugin.Update = null; plugin.Exports.Clear(); plugin.BatchExports.Clear(); plugin.Ecs = null; plugin.Unload(); throw; }
    }
}

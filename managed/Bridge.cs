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
    public static void Log(string message) => Bridge.Emit(0, message);
    public static void OnUpdate(Action<float> callback) => Bridge.RegisterUpdate(callback);
    public static void Export(string name, Delegate callback) => Bridge.RegisterExport(name, callback);
    public static object? Invoke(string name, Type result, params object[] args) => Bridge.InvokeHost(name, result, args);
}

// Native contract: managed/ABI.md and managed/interop.md. Rust serializes calls.
public static unsafe class Bridge
{
    private const byte TagVoid = (byte)'v', TagBool = (byte)'b', TagInt = (byte)'i', TagUInt = (byte)'u',
        TagLong = (byte)'l', TagULong = (byte)'L', TagFloat = (byte)'f', TagDouble = (byte)'d', TagString = (byte)'s';
    private static readonly UTF8Encoding Utf8 = new(encoderShouldEmitUTF8Identifier: false, throwOnInvalidBytes: true);

    // Script statics live in a collectible ALC, but must share this bridge assembly.
    private sealed class Plugin() : AssemblyLoadContext(isCollectible: true)
    {
        public Action<float>? Update;
        public readonly Dictionary<string, Export> Exports = new(StringComparer.Ordinal);
        protected override Assembly? Load(AssemblyName name) =>
            name.Name == typeof(ScriptHost).Assembly.GetName().Name ? typeof(ScriptHost).Assembly : null;
    }
    private sealed record Export(Delegate Callback, byte ReturnTag, byte[] ArgTags);
    private sealed record CallRequest(string Name, byte ReturnTag, byte[] ArgTags, object?[] Args);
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
        if (plugin.Exports.ContainsKey(name))
            throw new InvalidOperationException($"Export '{name}' is already registered; export names must be unique.");
        plugin.Exports.Add(name, CreateExport(name, callback));
    }

    private static Export CreateExport(string name, Delegate callback)
    {
        if (HasAsyncHandler(callback))
            throw new ArgumentException($"Export '{name}' must be synchronous; async callbacks are not supported.", nameof(callback));
        var invoke = callback.GetType().GetMethod("Invoke")
            ?? throw new ArgumentException($"Export '{name}' does not have a delegate Invoke method.", nameof(callback));
        byte returnTag;
        if (invoke.ReturnType == typeof(void)) returnTag = TagVoid;
        else if (invoke.ReturnType.IsByRef)
            throw new ArgumentException($"Export '{name}' cannot return by reference.", nameof(callback));
        else returnTag = TagOf(invoke.ReturnType)
            ?? throw new ArgumentException($"Export '{name}' has unsupported return type '{invoke.ReturnType}'.", nameof(callback));
        var parameters = invoke.GetParameters();
        if (parameters.Length > 4) throw new ArgumentException($"Export '{name}' supports at most 4 parameters.", nameof(callback));
        var argTags = new byte[parameters.Length];
        for (int i = 0; i < parameters.Length; i++)
        {
            var p = parameters[i];
            if (p.ParameterType.IsByRef || p.IsOut) throw new ArgumentException($"Export '{name}' parameter '{p.Name}' cannot be ref, out, or in.", nameof(callback));
            argTags[i] = TagOf(p.ParameterType) ?? throw new ArgumentException($"Export '{name}' parameter '{p.Name}' has unsupported type '{p.ParameterType}'.", nameof(callback));
        }
        return new Export(callback, returnTag, argTags);
    }

    internal static object? InvokeHost(string name, Type result, object[] args)
    {
        if (string.IsNullOrWhiteSpace(name)) throw new ArgumentException("Host function name must not be blank.", nameof(name));
        ArgumentNullException.ThrowIfNull(result);
        ArgumentNullException.ThrowIfNull(args);
        if (args.Length > 4) throw new ArgumentException("Host calls support at most 4 arguments.", nameof(args));
        byte returnTag = result == typeof(void) ? TagVoid
            : TagOf(result) ?? throw new ArgumentException($"Unsupported host call result type '{result}'.", nameof(result));
        var fn = invokeFn;
        if (fn == null) throw new InvalidOperationException("Host calls require an active DispatchV3 call.");
        if (invoking) throw new InvalidOperationException("Re-entrant host calls are not supported.");
        using var stream = new MemoryStream();
        using (var writer = new BinaryWriter(stream, Utf8, leaveOpen: true))
        {
            WriteString(writer, name);
            writer.Write(returnTag);
            writer.Write((byte)args.Length);
            for (int i = 0; i < args.Length; i++)
            {
                object arg = args[i] ?? throw new ArgumentException(
                    $"Host call '{name}' argument {i} is null; strings must not be null.", nameof(args));
                byte tag = TagOf(arg.GetType()) ?? throw new ArgumentException(
                    $"Host call '{name}' argument {i} has unsupported type '{arg.GetType()}'.", nameof(args));
                writer.Write(tag);
                WriteValue(writer, tag, arg);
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
                    return DecodeResponse(reply, count, returnTag, name);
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
    public static long DispatchV3(int op, long id, byte* payload, int len, float dt, void* context,
        delegate* unmanaged[Cdecl]<void*, int, byte*, int, void> emit,
        delegate* unmanaged[Cdecl]<void*, byte*, int, byte**, int> invoke)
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
                    plugin.Update = null; plugin.Exports.Clear(); plugin.Unload();
                    return 0;
                case 4:
                    InvokeExport(GetPlugin(id), payload, len);
                    return 0;
                case 5:
                    DecodeLoadPayload(payload, len, out var probePath, out var probeHost);
                    var probe = Snapshot(probePath, probeHost);
                    EmitBytes(2, probe.Fingerprint, probe.Fingerprint.Length);
                    return 0;
                case 6:
                    DecodeConditionalPayload(payload, len, out var expected, out var condPath, out var condHost);
                    return Load(condPath, condHost, expected);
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
        var request = DecodeRequest(payload, len);
        if (!plugin.Exports.TryGetValue(request.Name, out var export))
            throw new InvalidOperationException($"Unknown script export '{request.Name}'.");
        if (request.ReturnTag != export.ReturnTag || request.ArgTags.Length != export.ArgTags.Length || !request.ArgTags.AsSpan().SequenceEqual(export.ArgTags))
            throw new InvalidOperationException($"Export '{request.Name}' signature mismatch: expects {SignatureText(export.ReturnTag, export.ArgTags)}, request expects {SignatureText(request.ReturnTag, request.ArgTags)}.");
        object? result = export.Callback.DynamicInvoke(request.Args.Length == 0 ? null : request.Args);
        using var stream = new MemoryStream();
        using (var writer = new BinaryWriter(stream, Utf8, leaveOpen: true))
        {
            writer.Write(export.ReturnTag);
            WriteValue(writer, export.ReturnTag, result);
        }
        EmitBytes(2, stream.GetBuffer(), (int)stream.Length);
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
        using var reader = new BinaryReader(stream, Utf8, leaveOpen: true);
        try
        {
            path = ReadString(reader);
            if (string.IsNullOrWhiteSpace(path)) throw new ArgumentException("Load payload: path must not be blank.");
            int remaining = (int)(stream.Length - stream.Position);
            hostSource = remaining == 0 ? "" : DecodeUtf8(new ReadOnlySpan<byte>(stream.PositionPointer, remaining));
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
    private static CallRequest DecodeRequest(byte* payload, int len)
    {
        using var stream = Payload(payload, len);
        using var reader = new BinaryReader(stream, Utf8, leaveOpen: true);
        try
        {
            string name = ReadString(reader);
            if (string.IsNullOrWhiteSpace(name)) throw new ArgumentException("Request: function name must not be blank.");
            byte returnTag = reader.ReadByte();
            if (returnTag != TagVoid && !IsValueTag(returnTag)) throw new ArgumentException($"Request: invalid return type tag 0x{returnTag:x2}.");
            int argCount = reader.ReadByte();
            if (argCount > 4) throw new ArgumentException($"Request: at most 4 arguments are supported, got {argCount}.");
            var argTags = new byte[argCount];
            var args = new object?[argCount];
            for (int i = 0; i < argCount; i++)
            {
                byte tag = reader.ReadByte();
                if (!IsValueTag(tag)) throw new ArgumentException($"Request argument {i}: invalid type tag 0x{tag:x2}.");
                argTags[i] = tag;
                args[i] = ReadValue(reader, tag);
            }
            long trailing = stream.Length - stream.Position;
            if (trailing != 0) throw new ArgumentException($"Request: {trailing} trailing byte(s).");
            return new CallRequest(name, returnTag, argTags, args);
        }
        catch (EndOfStreamException) { throw new ArgumentException("Request: truncated."); }
    }
    private static object? DecodeResponse(byte* reply, int count, byte expectedTag, string name)
    {
        using var stream = new UnmanagedMemoryStream(reply, count);
        using var reader = new BinaryReader(stream, Utf8, leaveOpen: true);
        try
        {
            byte tag = reader.ReadByte();
            if (tag != expectedTag)
                throw new InvalidOperationException($"Host call '{name}' returned {DescribeTag(tag)}, expected {DescribeTag(expectedTag)}.");
            object? value = expectedTag == TagVoid ? null : ReadValue(reader, tag);
            long trailing = stream.Length - stream.Position;
            if (trailing != 0) throw new ArgumentException($"Host call '{name}' reply: {trailing} trailing byte(s).");
            return value;
        }
        catch (EndOfStreamException) { throw new ArgumentException($"Host call '{name}' reply: truncated."); }
    }
    private static byte? TagOf(Type t) =>
        t == typeof(bool) ? TagBool : t == typeof(int) ? TagInt : t == typeof(uint) ? TagUInt :
        t == typeof(long) ? TagLong : t == typeof(ulong) ? TagULong : t == typeof(float) ? TagFloat :
        t == typeof(double) ? TagDouble : t == typeof(string) ? TagString : null;
    private static bool IsValueTag(byte tag) =>
        tag is TagBool or TagInt or TagUInt or TagLong or TagULong or TagFloat or TagDouble or TagString;
    private static string DescribeTag(byte tag) => tag switch
    {
        TagVoid => "void", TagBool => "bool", TagInt => "int", TagUInt => "uint", TagLong => "long", TagULong => "ulong",
        TagFloat => "float", TagDouble => "double", TagString => "string", _ => $"tag 0x{tag:x2}",
    };
    private static string SignatureText(byte returnTag, byte[] argTags) =>
        $"({string.Join(", ", argTags.Select(DescribeTag))}) -> {DescribeTag(returnTag)}";
    private static string ReadString(BinaryReader reader)
    {
        int length = reader.ReadInt32();
        if (length < 0) throw new ArgumentException($"Negative string length {length}.");
        var stream = (UnmanagedMemoryStream)reader.BaseStream;
        long remaining = stream.Length - stream.Position;
        if (length > remaining) throw new ArgumentException($"String length {length} exceeds remaining {remaining} byte(s).");
        if (length == 0) return "";
        string value = DecodeUtf8(new ReadOnlySpan<byte>(stream.PositionPointer, length));
        stream.Position += length;
        return value;
    }
    private static string DecodeUtf8(ReadOnlySpan<byte> bytes)
    {
        try { return Utf8.GetString(bytes); }
        catch (DecoderFallbackException) { throw new ArgumentException("Invalid UTF-8."); }
    }
    private static void WriteString(BinaryWriter writer, string value)
    {
        byte[] bytes;
        try { bytes = Utf8.GetBytes(value); }
        catch (EncoderFallbackException) { throw new ArgumentException("String is not valid Unicode."); }
        writer.Write(bytes.Length);
        writer.Write(bytes);
    }
    private static object ReadValue(BinaryReader reader, byte tag) => tag switch
    {
        TagBool => ReadBool(reader),
        TagInt => reader.ReadInt32(), TagUInt => reader.ReadUInt32(), TagLong => reader.ReadInt64(),
        TagULong => reader.ReadUInt64(), TagFloat => reader.ReadSingle(), TagDouble => reader.ReadDouble(),
        TagString => ReadString(reader),
        TagVoid => throw new ArgumentException("Void tag cannot be used for a value."),
        _ => throw new ArgumentException($"Unknown type tag 0x{tag:x2}."),
    };
    private static bool ReadBool(BinaryReader reader)
    {
        byte b = reader.ReadByte();
        return b <= 1 ? b != 0 : throw new ArgumentException($"Invalid bool byte {b}.");
    }
    private static void WriteValue(BinaryWriter writer, byte tag, object? value)
    {
        if (tag == TagVoid) return;
        if (tag == TagBool && value is bool b) writer.Write(b);
        else if (tag == TagInt && value is int i) writer.Write(i);
        else if (tag == TagUInt && value is uint u) writer.Write(u);
        else if (tag == TagLong && value is long l) writer.Write(l);
        else if (tag == TagULong && value is ulong ul) writer.Write(ul);
        else if (tag == TagFloat && value is float f) writer.Write(f);
        else if (tag == TagDouble && value is double d) writer.Write(d);
        else if (tag == TagString && value is string s) WriteString(writer, s);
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
        catch { plugin.Update = null; plugin.Exports.Clear(); plugin.Unload(); throw; }
    }
}

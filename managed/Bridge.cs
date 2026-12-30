using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Runtime.Loader;
using System.Text;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.CSharp;
using Microsoft.CodeAnalysis.Emit;

namespace RustCS;

public static class Host
{
    public static void Log(string message) => Bridge.Emit(0, message);
    public static void OnUpdate(Action<float> callback) => Bridge.Register(callback);
}

// The managed/native contract is documented in ABI.md. Rust serializes calls.
public static unsafe class Bridge
{
    // Each instance owns a separate copy of script statics, but must resolve Host
    // to this exact bridge, even when hostfxr loaded us outside the default ALC.
    private sealed class Plugin() : AssemblyLoadContext(isCollectible: true)
    {
        public Action<float>? Update;
        protected override Assembly? Load(AssemblyName name) =>
            name.Name == typeof(Host).Assembly.GetName().Name ? typeof(Host).Assembly : null;
    }

    private static readonly Dictionary<long, Plugin> Plugins = new();
    private static long nextId;
    private static MetadataReference[]? references;

    [ThreadStatic] private static Plugin? starting;
    [ThreadStatic] private static void* output;
    [ThreadStatic] private static delegate* unmanaged[Cdecl]<void*, int, byte*, int, void> emit;

    internal static void Register(Action<float> callback)
    {
        if (starting == null)
            throw new InvalidOperationException("Register update handlers during startup only.");
        if (callback.Method.IsDefined(typeof(AsyncStateMachineAttribute)))
            throw new InvalidOperationException("Host.OnUpdate requires a synchronous handler.");
        starting.Update += callback;
    }

    internal static void Emit(int kind, string message)
    {
        if (emit == null) throw new InvalidOperationException("Host.Log requires a host call.");
        byte[] bytes = Encoding.UTF8.GetBytes(message);
        fixed (byte* data = bytes) emit(output, kind, data, bytes.Length);
    }

    [UnmanagedCallersOnly(CallConvs = new[] { typeof(CallConvCdecl) })]
    public static long Dispatch(int op, long id, byte* path, int len, float dt, void* context,
        delegate* unmanaged[Cdecl]<void*, int, byte*, int, void> send)
    {
        output = context;
        emit = send;
        try
        {
            switch (op)
            {
                case 1: return Load(Encoding.UTF8.GetString(path, len));
                case 2:
                    Plugins[id].Update?.Invoke(dt);
                    return 0;
                case 3:
                    var plugin = Plugins[id];
                    Plugins.Remove(id);
                    plugin.Update = null;
                    plugin.Unload();
                    return 0;
                default: throw new ArgumentException($"Unknown opcode: {op}");
            }
        }
        catch (Exception error)
        {
            // A plugin can override Exception.ToString(). Even its formatter must
            // not be allowed to throw through UnmanagedCallersOnly.
            try { Emit(1, error.GetBaseException().ToString()); }
            catch (Exception) { Emit(1, "Failed to format managed exception"); }
            return -1;
        }
        finally
        {
            starting = null;
            output = null;
            emit = null;
        }
    }

    private static IEnumerable<string> Sources(string path)
    {
        if (File.Exists(path))
        {
            if (!path.EndsWith(".cs", StringComparison.OrdinalIgnoreCase))
                throw new ArgumentException($"Expected a .cs file: {path}");
            yield return path;
            yield break;
        }
        // Don't follow directory symlinks or Windows junctions into cycles.
        var options = new EnumerationOptions { AttributesToSkip = FileAttributes.ReparsePoint, IgnoreInaccessible = false };
        foreach (var item in new DirectoryInfo(path).EnumerateFileSystemInfos("*", options))
        {
            if (item is DirectoryInfo)
            {
                if (item.Name.ToLowerInvariant() is "bin" or "obj" or ".git") continue;
                foreach (var file in Sources(item.FullName)) yield return file;
            }
            else if (item.Extension.Equals(".cs", StringComparison.OrdinalIgnoreCase))
                yield return item.FullName;
        }
    }

    private static MetadataReference[] References()
    {
        // hostfxr supplies the framework assembly paths. No SDK reference packs
        // or NuGet restore are needed to compile against this particular runtime.
        var paths = (string)AppContext.GetData("TRUSTED_PLATFORM_ASSEMBLIES")!;
        return paths.Split(Path.PathSeparator, StringSplitOptions.RemoveEmptyEntries)
            .Append(typeof(Host).Assembly.Location)
            .Distinct(StringComparer.Ordinal)
            .Select(path => MetadataReference.CreateFromFile(path)).ToArray();
    }

    private static long Load(string path)
    {
        var trees = Sources(path).Order(StringComparer.Ordinal)
            .Select(file => CSharpSyntaxTree.ParseText(File.ReadAllText(file), path: file, encoding: Encoding.UTF8))
            .ToArray();
        if (trees.Length == 0) throw new ArgumentException($"Found no .cs files in {path}");
        var compilation = CSharpCompilation.Create("RustCS.Script", trees, references ??= References(),
            new CSharpCompilationOptions(OutputKind.ConsoleApplication, optimizationLevel: OptimizationLevel.Release));

        using var pe = new MemoryStream();
        using var pdb = new MemoryStream();
        var result = compilation.Emit(pe, pdb, options: new EmitOptions(debugInformationFormat: DebugInformationFormat.PortablePdb));
        if (!result.Success)
        {
            foreach (var d in result.Diagnostics.Where(d => d.Severity == DiagnosticSeverity.Error))
                Emit(1, d.Location.IsInSource ? d.ToString() : $"{path}: {d}");
            return -1;
        }
        // Check the source symbol, not Assembly.EntryPoint: the compiler wraps
        // Task-returning Main in a synchronous stub that would hide async code.
        var main = compilation.GetEntryPoint(default)!;
        if (main.IsAsync || !(main.ReturnsVoid || main.ReturnType.SpecialType == SpecialType.System_Int32))
            throw new ArgumentException($"{path}: async entry points are not supported");

        pe.Position = pdb.Position = 0;
        var plugin = new Plugin();
        try
        {
            var entry = plugin.LoadFromStream(pe, pdb).EntryPoint!;
            starting = plugin;
            var status = entry.Invoke(null, entry.GetParameters().Length == 0 ? null : new object[] { Array.Empty<string>() });
            if (status is int code && code != 0) throw new InvalidOperationException($"{path}: startup returned {code}");
            Plugins.Add(++nextId, plugin);
            return nextId;
        }
        catch
        {
            plugin.Unload();
            throw;
        }
    }
}

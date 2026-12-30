using System;
using System.Collections.Generic;
using System.Numerics;
using System.Reflection;
using System.Reflection.Emit;
using System.Runtime.InteropServices;
using System.Text;

namespace RustCS;

public static unsafe partial class Bridge
{
    private sealed record RecordLayout(string Schema, int Size, int Alignment, string Offsets)
    {
        public string Descriptor => $"{Schema}/{Size}/{Offsets}";
    }

    // Measure managed offsets, including inside sequential records. Marshal.OffsetOf
    // describes the unmanaged marshaller's representation, which can differ.
    private static int ManagedOffset(Type type, FieldInfo field)
    {
        var method = new DynamicMethod("FieldOffset", typeof(int), Type.EmptyTypes, type.Module, true);
        var il = method.GetILGenerator();
        var local = il.DeclareLocal(type);
        il.Emit(OpCodes.Ldloca, local);
        il.Emit(OpCodes.Ldflda, field);
        il.Emit(OpCodes.Conv_U);
        il.Emit(OpCodes.Ldloca, local);
        il.Emit(OpCodes.Conv_U);
        il.Emit(OpCodes.Sub);
        il.Emit(OpCodes.Conv_I4);
        il.Emit(OpCodes.Ret);
        return method.CreateDelegate<Func<int>>()();
    }

    // Do not cache Type or FieldInfo across collectible plugin lifetimes.
    private static RecordLayout InspectRecord(Type type, string context, bool native, int depth = 0)
    {
        if (depth >= 32) throw new ArgumentException($"{context} exceeds 32 levels of nesting.");
        if (!type.IsValueType || type.IsEnum || type.IsPrimitive || type.IsByRefLike || type.IsPointer ||
            type.IsGenericType || type.ContainsGenericParameters || type.DeclaringType is { ContainsGenericParameters: true })
            throw new ArgumentException($"{context} has unsupported type '{type}'. Expected a non-generic value type.");
        if (!IsCanonicalName(type.Name))
            throw new ArgumentException($"{context} type name '{type.Name}' is not canonical UpperCamelCase.");

        var pod = type.GetCustomAttribute<RustPodAttribute>(inherit: false);
        var layout = type.StructLayoutAttribute;
        bool math = type == typeof(Vector2) || type == typeof(Vector3) ||
                    type == typeof(Vector4) || type == typeof(Quaternion);
        if (native)
        {
            if (pod == null) throw new ArgumentException($"{context} type '{type}' must have [RustPodAttribute].");
            if (layout is not { Value: LayoutKind.Explicit, Pack: 0 } || layout.Size <= 0)
                throw new ArgumentException($"{context} type '{type}' must use explicit StructLayout with a positive Size.");
        }
        else if (!math && layout is not { Value: LayoutKind.Sequential, Pack: 0, Size: 0 })
            throw new ArgumentException($"{context} type '{type}' must use default sequential layout.");

        var fields = type.GetFields(BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance |
            (math ? 0 : BindingFlags.Static));
        if (fields.Length == 0) throw new ArgumentException($"{context} type '{type}' must have at least one field.");
        var ordered = new List<(int Offset, string Name, RecordLayout Value)>(fields.Length);
        foreach (var field in fields)
        {
            var path = $"{context} '{type.Name}' field '{field.Name}'";
            if (field.IsStatic || !field.IsPublic)
                throw new ArgumentException($"{path} must be a public instance field.");
            if (!IsCanonicalName(field.Name))
                throw new ArgumentException($"{path} is not canonical UpperCamelCase.");
            RecordLayout value;
            if (PodField(field.FieldType, out byte tag, out int size))
                value = new RecordLayout(((char)tag).ToString(), size, size, "");
            else
                value = InspectRecord(field.FieldType, path,
                    native || field.FieldType.IsDefined(typeof(RustPodAttribute), false), depth + 1);

            int offset = ManagedOffset(type, field);
            if (native && field.GetCustomAttribute<FieldOffsetAttribute>()?.Value != offset)
                throw new ArgumentException($"{path} has a mismatched FieldOffset.");
            ordered.Add((offset, field.Name, value));
        }

        ordered.Sort((a, b) => a.Offset.CompareTo(b.Offset));
        var schema = new StringBuilder(type.Name).Append('{');
        var offsets = new StringBuilder();
        int expected = 0, alignment = 1;
        foreach (var (offset, name, value) in ordered)
        {
            if (offset != expected || offset % value.Alignment != 0)
                throw new ArgumentException($"{context} '{type.Name}' field '{name}' offset {offset} is not contiguous or aligned (expected {expected}). Check padding and overlap.");
            if (expected != 0) { schema.Append(','); offsets.Append(','); }
            schema.Append(name).Append(':').Append(value.Schema);
            offsets.Append(offset);
            expected = checked(expected + value.Size);
            alignment = Math.Max(alignment, value.Alignment);
        }
        string canonical = schema.Append('}').ToString();
        int stride = ManagedSize(type);
        if (stride != expected || expected % alignment != 0 || (native && layout!.Size != expected))
            throw new ArgumentException($"{context} type '{type}' size mismatch: CLR stride {stride}, fields cover {expected} bytes. Check trailing padding.");
        if (native && !string.Equals(pod!.Schema, canonical, StringComparison.Ordinal))
            throw new ArgumentException($"{context} type '{type}' RustPodAttribute schema '{pod.Schema}' does not match layout schema '{canonical}'.");
        return new RecordLayout(canonical, stride, alignment, offsets.ToString());
    }
}

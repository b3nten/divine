using System;
using System.Collections.Generic;
using System.Globalization;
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
        public bool AllowsPadding;
        public readonly List<int> Booleans = new();
        public readonly List<(int Offset, bool Collection)> References = new();
        public readonly List<int> Padding = new();

        public void Validate(ReadOnlySpan<byte> bytes)
        {
            for (int start = 0; start < bytes.Length; start += Size)
                foreach (int offset in Booleans)
                    if (bytes[start + offset] > 1)
                        throw new ArgumentException($"Invalid boolean byte in '{Schema}'.");
        }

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

    // Include every named value in the reload contract, even aliases. Like
    // C#, the storage accepts all bit patterns of the backing integer.
    private static RecordLayout EnumLayout(Type type, string path)
    {
        if (!IsCanonicalName(type.Name) || type.ContainsGenericParameters)
            throw new ArgumentException($"{path} has an invalid enum name.");
        Type underlying = Enum.GetUnderlyingType(type);
        var (tag, width) = underlying == typeof(int) ? ('i', 4)
            : underlying == typeof(uint) ? ('u', 4)
            : underlying == typeof(long) ? ('l', 8)
            : underlying == typeof(ulong) ? ('L', 8)
            : underlying == typeof(byte) ? ('C', 1)
            : underlying == typeof(sbyte) ? ('c', 1)
            : underlying == typeof(short) ? ('h', 2)
            : underlying == typeof(ushort) ? ('H', 2)
            : throw new ArgumentException($"{path} has an unsupported enum representation.");
        var schema = new StringBuilder(type.IsDefined(typeof(FlagsAttribute), false) ? "^" : "~")
            .Append(tag).Append(':').Append(type.Name);
        var fields = type.GetFields(BindingFlags.Public | BindingFlags.Static);
        Array.Sort(fields, (a, b) => StringComparer.Ordinal.Compare(a.Name, b.Name));
        foreach (var member in fields)
        {
            if (!IsCanonicalName(member.Name))
                throw new ArgumentException($"{path} has invalid enum member '{member.Name}'.");
            schema.Append(';').Append(member.Name).Append('=')
                .Append(Convert.ToString(member.GetRawConstantValue(), CultureInfo.InvariantCulture));
        }
        return new RecordLayout(schema.ToString(), width, width, "") { AllowsPadding = true };
    }

    private static bool IsCollection(Type type) => type.IsGenericType &&
        (type.GetGenericTypeDefinition() == typeof(Ecs.Vec<>) ||
         type.GetGenericTypeDefinition() == typeof(Ecs.HashMap<,>));

    private static RecordLayout CollectionLayout(Type type, int depth)
    {
        if (depth >= 8) throw new ArgumentException("Collection nesting exceeds eight levels.");
        if (ManagedSize(type) != 8) throw new ArgumentException("Invalid collection stride.");
        string shape = CollectionShape(type, depth + 1);
        string token = "!" + Convert.ToHexString(Encoding.UTF8.GetBytes(shape));
        var layout = new RecordLayout(token, 8, 8, "") { AllowsPadding = true };
        layout.References.Add((0, true));
        return layout;
    }

    private static RecordLayout ElementLayout(Type type, bool key, int depth = 0)
    {
        if (type.IsEnum) return EnumLayout(type, "collection");
        if (PodField(type, out byte tag, out int size) &&
            !(key && tag is TagFloat or TagDouble or TagCollection))
        {
            var value = new RecordLayout(((char)tag).ToString(), size, size, "");
            if (tag == TagBool) value.Booleans.Add(0);
            if (tag is TagSharedString or TagCollection) value.References.Add((0, tag == TagCollection));
            return value;
        }
        if (key) throw new ArgumentException($"Unsupported HashMap key '{type}'.");
        if (IsCollection(type)) return CollectionLayout(type, depth);
        return InspectRecord(type, "collection element", type.IsDefined(typeof(RustPodAttribute), false),
            collectionDepth: depth);
    }

    internal static void WriteReferences(Type type, System.IO.BinaryWriter writer)
    {
        var layout = ElementLayout(type.GetGenericArguments()[^1], false);
        foreach (var (offset, collection) in layout.References)
        {
            writer.Write(offset);
            writer.Write(collection);
        }
    }

    internal static string CollectionShape(Type type, int depth = 0)
    {
        string Part(Type t, bool key)
        {
            var layout = ElementLayout(t, key, depth);
            return layout.Size.ToString(CultureInfo.InvariantCulture) + ":" + layout.Schema;
        }
        var args = type.GetGenericArguments();
        return args.Length == 1 ? "V" + Part(args[0], false)
            : "M" + Part(args[0], true) + "|" + Part(args[1], false);
    }

    // Each closed codec belongs to its element's loader context.
    internal static class Element<T> where T : unmanaged
    {
        private static readonly RecordLayout Layout = ElementLayout(typeof(T), false);
        internal static void Write(System.IO.BinaryWriter writer, T value)
        {
            Span<byte> bytes = MemoryMarshal.AsBytes(MemoryMarshal.CreateSpan(ref value, 1));
            foreach (int gap in Layout.Padding) bytes[gap] = 0;
            Layout.Validate(bytes);
            writer.Write(bytes);
        }

        internal static void Read(System.IO.BinaryReader reader, Span<T> values)
        {
            var bytes = MemoryMarshal.AsBytes(values);
            reader.BaseStream.ReadExactly(bytes);
            Layout.Validate(bytes);
        }
    }

    // Do not cache Type or FieldInfo across collectible plugin lifetimes.
    private static RecordLayout InspectRecord(Type type, string context, bool native, int depth = 0, int collectionDepth = 0)
    {
        bool option = !native && type.IsGenericType && type.GetGenericTypeDefinition() == typeof(Ecs.Option<>);
        string recordName = option ? "Option" : type.Name;
        if (depth >= 32) throw new ArgumentException($"{context} exceeds 32 levels of nesting.");
        if (!type.IsValueType || type.IsEnum || type.IsPrimitive || type.IsByRefLike || type.IsPointer ||
            (type.IsGenericType && !option) || type.ContainsGenericParameters || type.DeclaringType is { ContainsGenericParameters: true })
            throw new ArgumentException($"{context} has unsupported type '{type}'. Expected a non-generic value type.");
        if (!IsCanonicalName(recordName))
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
            {
                value = new RecordLayout(((char)tag).ToString(), size, size, "");
                if (tag == TagBool) value.Booleans.Add(0);
                if (tag is TagSharedString or TagCollection) value.References.Add((0, tag == TagCollection));
                value.AllowsPadding = tag is TagEntity or TagSharedString or TagAsset or TagCollection;
            }
            else if (!native && IsCollection(field.FieldType))
                value = CollectionLayout(field.FieldType, collectionDepth);
            else if (!native && field.FieldType.IsEnum)
                value = EnumLayout(field.FieldType, path);
            else
                value = InspectRecord(field.FieldType, path,
                    native || field.FieldType.IsDefined(typeof(RustPodAttribute), false), depth + 1, collectionDepth);

            int offset = ManagedOffset(type, field);
            if (native && field.GetCustomAttribute<FieldOffsetAttribute>()?.Value != offset)
                throw new ArgumentException($"{path} has a mismatched FieldOffset.");
            ordered.Add((offset, field.Name, value));
        }

        ordered.Sort((a, b) => a.Offset.CompareTo(b.Offset));
        var schema = new StringBuilder(recordName).Append('{');
        var offsets = new StringBuilder();
        int expected = 0, alignment = 1;
        var references = new List<(int, bool)>();
        var padding = new List<int>();
        var booleans = new List<int>();
        // Script structs can have natural alignment gaps around flags, enums and entity fields.
        // Native PODs must always initialize every byte, including nested values.
        bool flexible = ordered.Exists(item => item.Value.AllowsPadding);
        bool allowGaps = !native && (flexible || ordered.Exists(item => item.Value.Booleans.Count != 0));
        void Align(int width)
        {
            if (allowGaps)
                while (expected % width != 0) padding.Add(expected++);
        }
        foreach (var (offset, name, value) in ordered)
        {
            Align(value.Alignment);
            if (offset != expected || offset % value.Alignment != 0)
                throw new ArgumentException($"{context} '{type.Name}' field '{name}' offset {offset} is not contiguous or aligned (expected {expected}). Check padding and overlap.");
            if (expected != 0) { schema.Append(','); offsets.Append(','); }
            schema.Append(name).Append(':').Append(value.Schema);
            offsets.Append(offset);
            foreach (var (at, collection) in value.References) references.Add((checked(offset + at), collection));
            foreach (int flag in value.Booleans) booleans.Add(checked(offset + flag));
            foreach (int gap in value.Padding) padding.Add(checked(offset + gap));
            expected = checked(expected + value.Size);
            alignment = Math.Max(alignment, value.Alignment);
        }
        string canonical = schema.Append('}').ToString();
        Align(alignment);
        int stride = ManagedSize(type);
        if (stride != expected || expected % alignment != 0 || (native && layout!.Size != expected))
            throw new ArgumentException($"{context} type '{type}' size mismatch: CLR stride {stride}, fields cover {expected} bytes. Check trailing padding.");
        if (native && !string.Equals(pod!.Schema, canonical, StringComparison.Ordinal))
            throw new ArgumentException($"{context} type '{type}' RustPodAttribute schema '{pod.Schema}' does not match layout schema '{canonical}'.");
        var result = new RecordLayout(canonical, stride, alignment, offsets.ToString());
        result.AllowsPadding = flexible;
        result.References.AddRange(references);
        result.Padding.AddRange(padding);
        result.Booleans.AddRange(booleans);
        return result;
    }
}

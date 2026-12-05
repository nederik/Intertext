using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.Json;

namespace Intertext.Runtime;

public enum ValueKind { Int, Float, Bool, Str, Node, List }

/// <summary>Immutable dialogue value. See Intertext/docs/runtime-format.md "Values".</summary>
public sealed class Value
{
    public readonly ValueKind Kind;
    public readonly long I;
    public readonly double F;
    public readonly bool B;
    /// <summary>String value, or node id for <see cref="ValueKind.Node"/> (null = empty node).</summary>
    public readonly string S;
    /// <summary>Qualified items ("list.item") for <see cref="ValueKind.List"/>.</summary>
    public readonly HashSet<string> Items;

    private Value(ValueKind kind, long i = 0, double f = 0, bool b = false, string s = null, HashSet<string> items = null)
    {
        Kind = kind; I = i; F = f; B = b; S = s; Items = items;
    }

    public static Value Int(long v) => new(ValueKind.Int, i: v);
    public static Value Float(double v) => new(ValueKind.Float, f: v);
    public static Value Bool(bool v) => new(ValueKind.Bool, b: v);
    public static Value Str(string v) => new(ValueKind.Str, s: v ?? "");
    public static Value Node(string id) => new(ValueKind.Node, s: id);
    public static Value List(IEnumerable<string> items) => new(ValueKind.List, items: new HashSet<string>(items ?? Array.Empty<string>(), StringComparer.Ordinal));

    public static readonly Value Zero = Int(0);

    public bool IsNumber => Kind is ValueKind.Int or ValueKind.Float;
    public double AsDouble => Kind == ValueKind.Int ? I : F;

    public bool Truthy => Kind switch
    {
        ValueKind.Bool => B,
        ValueKind.Int => I != 0,
        ValueKind.Float => F != 0,
        ValueKind.Str => S.Length > 0,
        ValueKind.List => Items.Count > 0,
        ValueKind.Node => !string.IsNullOrEmpty(S),
        _ => false,
    };

    // ---- JSON (tagged) ----

    public static Value FromJson(JsonElement e)
    {
        if (e.ValueKind != JsonValueKind.Object)
            throw new FormatException("value must be an object");
        foreach (JsonProperty p in e.EnumerateObject())
        {
            switch (p.Name)
            {
                case "int": return Int(p.Value.GetInt64());
                case "float": return Float(p.Value.GetDouble());
                case "bool": return Bool(p.Value.GetBoolean());
                case "str": return Str(p.Value.GetString());
                case "node": return Node(p.Value.ValueKind == JsonValueKind.Null ? null : p.Value.GetString());
                case "list": return List(p.Value.EnumerateArray().Select(x => x.GetString()));
            }
        }
        throw new FormatException("unknown value tag");
    }

    public void WriteJson(Utf8JsonWriter w)
    {
        w.WriteStartObject();
        switch (Kind)
        {
            case ValueKind.Int: w.WriteNumber("int", I); break;
            case ValueKind.Float: w.WriteNumber("float", F); break;
            case ValueKind.Bool: w.WriteBoolean("bool", B); break;
            case ValueKind.Str: w.WriteString("str", S); break;
            case ValueKind.Node:
                if (S == null) w.WriteNull("node"); else w.WriteString("node", S);
                break;
            case ValueKind.List:
                w.WriteStartArray("list");
                foreach (string item in Items.OrderBy(x => x, StringComparer.Ordinal)) w.WriteStringValue(item);
                w.WriteEndArray();
                break;
        }
        w.WriteEndObject();
    }

    // ---- Numeric helpers shared with the Rust runtime ----

    /// <summary>Truncate toward zero and saturate, NaN → 0 (matches Rust `as i64`).</summary>
    public static long SaturatingToLong(double d)
    {
        if (double.IsNaN(d)) return 0;
        if (d >= 9223372036854775807.0) return long.MaxValue;
        if (d <= -9223372036854775808.0) return long.MinValue;
        return (long)Math.Truncate(d);
    }

    /// <summary>Shortest round-trip decimal without exponent (matches Rust `{}` for f64).</summary>
    public static string FormatFloat(double d)
    {
        if (double.IsNaN(d)) return "NaN";
        if (double.IsPositiveInfinity(d)) return "inf";
        if (double.IsNegativeInfinity(d)) return "-inf";
        string r = d.ToString("R", CultureInfo.InvariantCulture);
        int e = r.IndexOfAny(new[] { 'E', 'e' });
        if (e < 0) return r;

        bool negative = r[0] == '-';
        string mantissa = r.Substring(negative ? 1 : 0, e - (negative ? 1 : 0));
        int exponent = int.Parse(r.Substring(e + 1), CultureInfo.InvariantCulture);
        int dot = mantissa.IndexOf('.');
        string digits = dot < 0 ? mantissa : mantissa.Remove(dot, 1);
        int pointPos = (dot < 0 ? mantissa.Length : dot) + exponent;

        string result;
        if (pointPos <= 0)
            result = "0." + new string('0', -pointPos) + digits;
        else if (pointPos >= digits.Length)
            result = digits + new string('0', pointPos - digits.Length);
        else
            result = digits.Substring(0, pointPos) + "." + digits.Substring(pointPos);
        return negative ? "-" + result : result;
    }
}

public sealed record Tag(string Key, string Value);

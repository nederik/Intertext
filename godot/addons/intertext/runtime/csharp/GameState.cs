using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.Json;

namespace Intertext.Runtime;

/// <summary>
/// The story's global variables (scene-local ones live in the runner). Game code reads and writes them
/// through the generated <c>DialogueVars</c> class or the typed helpers here.
/// </summary>
public sealed class GameState : IVariableStore
{
    /// <summary>The state of the running <see cref="DialogueSystem"/>.</summary>
    public static GameState Instance { get; internal set; }

    /// <summary>A variable changed (name).</summary>
    public event Action<string> VariableChanged;

    private readonly Dictionary<string, Value> _values = new(StringComparer.Ordinal);

    public bool TryGet(string name, out Value value) => _values.TryGetValue(name, out value);

    public void Set(string name, Value value)
    {
        _values[name] = value;
        VariableChanged?.Invoke(name);
    }

    /// <summary>Every variable back to its start value.</summary>
    public void ResetTo(DialogueDatabase db)
    {
        _values.Clear();
        foreach (var kv in db.InitialGlobals())
            _values[kv.Key] = kv.Value;
    }

    private Value Get(string name) => _values.TryGetValue(name, out Value v) ? v : null;

    public long GetInt(string name)
    {
        Value v = Get(name);
        return v == null ? 0 : v.Kind == ValueKind.Int ? v.I : v.Kind == ValueKind.Float ? Value.SaturatingToLong(v.F) : v.Truthy ? 1 : 0;
    }

    public double GetFloat(string name)
    {
        Value v = Get(name);
        return v == null ? 0 : v.IsNumber ? v.AsDouble : 0;
    }

    public bool GetBool(string name) => Get(name)?.Truthy ?? false;
    public string GetString(string name) => Get(name) is { Kind: ValueKind.Str } v ? v.S : "";
    public string GetNode(string name) => Get(name) is { Kind: ValueKind.Node } v ? v.S : null;
    public IReadOnlyCollection<string> GetList(string name) => Get(name) is { Kind: ValueKind.List } v ? v.Items : Array.Empty<string>();

    public void SetInt(string name, long value) => Set(name, Value.Int(value));
    public void SetFloat(string name, double value) => Set(name, Value.Float(value));
    public void SetBool(string name, bool value) => Set(name, Value.Bool(value));
    public void SetString(string name, string value) => Set(name, Value.Str(value));
    public void SetNode(string name, string nodeId) => Set(name, Value.Node(nodeId));

    public bool ListHas(string list, string item) => GetList(list).Contains(item);
    public void ListAdd(string list, string item) => Set(list, Value.List(GetList(list).Append(item)));
    public void ListRemove(string list, string item) => Set(list, Value.List(GetList(list).Where(i => i != item)));

    /// <summary>All variables as JSON (for saving).</summary>
    public string ToJson()
    {
        using var ms = new MemoryStream();
        using (var w = new Utf8JsonWriter(ms))
        {
            w.WriteStartObject();
            foreach (var kv in _values.OrderBy(k => k.Key, StringComparer.Ordinal))
            {
                w.WritePropertyName(kv.Key);
                kv.Value.WriteJson(w);
            }
            w.WriteEndObject();
        }
        return Encoding.UTF8.GetString(ms.ToArray());
    }

    public void LoadJson(string json)
    {
        using JsonDocument doc = JsonDocument.Parse(json);
        _values.Clear();
        foreach (JsonProperty p in doc.RootElement.EnumerateObject())
            _values[p.Name] = Value.FromJson(p.Value);
    }
}

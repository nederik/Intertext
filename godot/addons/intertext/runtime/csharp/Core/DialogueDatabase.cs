using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.Json;

namespace Intertext.Runtime;

/// <summary>A declared variable. <see cref="Scene"/> is set for scene-local variables: the scene (root node id)
/// whose start resets them; they live in the runner state, not in the variable store.</summary>
public sealed record VariableDef(string Name, Value Initial, bool Const, string Scene = null);
/// <summary>A scene the host starts when the game sends <see cref="Signal"/>.</summary>
public sealed record SignalTrigger(string Signal, string Node);
public sealed record ListDef(string Name, string[] Items, string[] Initial);
public sealed record GameFunctionDef(string Name, string[] Params, string Returns);

/// <summary>All dialogue nodes and declarations, loaded from Intertext's runtime JSON.</summary>
public sealed class DialogueDatabase
{
    public const int Schema = 1;

    public string Start { get; private set; }
    public IReadOnlyList<VariableDef> Variables { get; private set; } = Array.Empty<VariableDef>();
    public IReadOnlyList<ListDef> Lists { get; private set; } = Array.Empty<ListDef>();
    public IReadOnlyList<GameFunctionDef> GameFunctions { get; private set; } = Array.Empty<GameFunctionDef>();
    /// <summary>Signal names the game can send (declared in C# with [DialogueSignal]).</summary>
    public IReadOnlyList<string> Signals { get; private set; } = Array.Empty<string>();
    /// <summary>Scenes started by a signal (the host decides when; see DialogueSystem).</summary>
    public IReadOnlyList<SignalTrigger> Triggers { get; private set; } = Array.Empty<SignalTrigger>();

    private readonly Dictionary<string, DialogueNode> byId = new(StringComparer.Ordinal);
    private readonly Dictionary<string, DialogueNode> byName = new(StringComparer.Ordinal);
    private readonly Dictionary<string, (int list, int ordinal)> itemOrder = new(StringComparer.Ordinal);
    private readonly Dictionary<string, VariableDef> consts = new(StringComparer.Ordinal);
    private readonly Dictionary<string, VariableDef> sceneVars = new(StringComparer.Ordinal);

    public IEnumerable<DialogueNode> Nodes => byId.Values;

    /// <summary>Loads manifest.json and every file it lists. <paramref name="readText"/> maps a path relative to the dialogues folder to its content.</summary>
    public static DialogueDatabase Load(Func<string, string> readText)
    {
        var db = new DialogueDatabase();
        using JsonDocument manifest = JsonDocument.Parse(readText("manifest.json"));
        db.ReadManifest(manifest.RootElement);
        foreach (JsonElement f in manifest.RootElement.GetProperty("files").EnumerateArray())
        {
            using JsonDocument file = JsonDocument.Parse(readText(f.GetString()));
            CheckHeader(file.RootElement, f.GetString());
            db.ReadNodes(file.RootElement.GetProperty("nodes"));
        }
        return db;
    }

    public static DialogueDatabase LoadDirectory(string directory) =>
        Load(rel => File.ReadAllText(Path.Combine(directory, rel), Encoding.UTF8));

    /// <summary>Loads a bundle: { "manifest": {...}, "nodes": [...] }.</summary>
    public static DialogueDatabase LoadBundle(string json)
    {
        var db = new DialogueDatabase();
        using JsonDocument doc = JsonDocument.Parse(json);
        db.ReadManifest(doc.RootElement.GetProperty("manifest"));
        db.ReadNodes(doc.RootElement.GetProperty("nodes"));
        return db;
    }

    private static void CheckHeader(JsonElement root, string what)
    {
        if (!root.TryGetProperty("schema", out JsonElement s) || s.GetInt32() != Schema)
            throw new FormatException($"{what}: unsupported schema (expected {Schema})");
    }

    private void ReadManifest(JsonElement m)
    {
        CheckHeader(m, "manifest");
        Start = DialogueNode.Str(m, "start");
        Variables = m.GetProperty("variables").EnumerateArray()
            .Select(v => new VariableDef(v.GetProperty("name").GetString(), Value.FromJson(v.GetProperty("value")),
                v.TryGetProperty("const", out JsonElement c) && c.GetBoolean(),
                DialogueNode.Str(v, "scene") is { Length: > 0 } scene ? scene : null))
            .ToArray();
        Lists = m.GetProperty("lists").EnumerateArray()
            .Select(l => new ListDef(l.GetProperty("name").GetString(),
                l.GetProperty("items").EnumerateArray().Select(x => x.GetString()).ToArray(),
                l.GetProperty("initial").EnumerateArray().Select(x => x.GetString()).ToArray()))
            .ToArray();
        GameFunctions = m.TryGetProperty("gameFunctions", out JsonElement gf)
            ? gf.EnumerateArray().Select(g => new GameFunctionDef(g.GetProperty("name").GetString(),
                g.GetProperty("params").EnumerateArray().Select(x => x.GetString()).ToArray(),
                DialogueNode.Str(g, "returns"))).ToArray()
            : Array.Empty<GameFunctionDef>();
        Signals = m.TryGetProperty("signals", out JsonElement sg) && sg.ValueKind == JsonValueKind.Array
            ? sg.EnumerateArray().Select(x => x.GetString()).ToArray()
            : Array.Empty<string>();
        Triggers = m.TryGetProperty("triggers", out JsonElement tr) && tr.ValueKind == JsonValueKind.Array
            ? tr.EnumerateArray().Select(t => new SignalTrigger(DialogueNode.Str(t, "signal"), DialogueNode.Str(t, "node"))).ToArray()
            : Array.Empty<SignalTrigger>();

        for (int li = 0; li < Lists.Count; li++)
            for (int ii = 0; ii < Lists[li].Items.Length; ii++)
                itemOrder[Lists[li].Name + "." + Lists[li].Items[ii]] = (li, ii + 1);
        foreach (VariableDef v in Variables.Where(v => v.Const))
            consts[v.Name] = v;
        foreach (VariableDef v in Variables.Where(v => v.Scene != null))
            sceneVars[v.Name] = v;
    }

    private void ReadNodes(JsonElement nodes)
    {
        foreach (JsonElement n in nodes.EnumerateArray())
        {
            DialogueNode node = DialogueNode.Parse(n);
            byId[node.Id] = node;
            byName.TryAdd(node.Name, node);
        }
    }

    public DialogueNode Get(string id) => id != null && byId.TryGetValue(id, out DialogueNode n) ? n : null;

    /// <summary>Find by id first, then by name.</summary>
    public DialogueNode Find(string idOrName) =>
        Get(idOrName) ?? (idOrName != null && byName.TryGetValue(idOrName, out DialogueNode n) ? n : null);

    public bool TryGetConst(string name, out Value value)
    {
        if (consts.TryGetValue(name, out VariableDef v)) { value = v.Initial; return true; }
        value = null;
        return false;
    }

    public bool IsConst(string name) => consts.ContainsKey(name);

    /// <summary>The scene-local variable named <paramref name="name"/>, or null.</summary>
    public VariableDef SceneVar(string name) => name != null && sceneVars.TryGetValue(name, out VariableDef v) ? v : null;

    /// <summary>Scene-local variables reset when node <paramref name="id"/> starts.</summary>
    public IEnumerable<VariableDef> SceneVarsOf(string id) => Variables.Where(v => v.Scene == id);

    /// <summary>Initial values of every non-const, non-scene variable and list.</summary>
    public IEnumerable<KeyValuePair<string, Value>> InitialGlobals()
    {
        foreach (VariableDef v in Variables.Where(v => !v.Const && v.Scene == null))
            yield return new(v.Name, v.Initial);
        foreach (ListDef l in Lists)
            yield return new(l.Name, Value.List(l.Initial.Select(i => l.Name + "." + i)));
    }

    // ---- list helpers ----

    /// <summary>1-based ordinal of a qualified item in its list (0 if unknown).</summary>
    public int Ordinal(string item) => itemOrder.TryGetValue(item, out var o) ? o.ordinal : 0;

    public IEnumerable<string> SortItems(IEnumerable<string> items) =>
        items.OrderBy(i => itemOrder.TryGetValue(i, out var o) ? o.list : int.MaxValue)
             .ThenBy(i => itemOrder.TryGetValue(i, out var o) ? o.ordinal : 0)
             .ThenBy(i => i, StringComparer.Ordinal);

    public ListDef ListOf(string item)
    {
        if (!itemOrder.TryGetValue(item, out var o)) return null;
        return Lists[o.list];
    }

    public string Format(Value v) => v.Kind switch
    {
        ValueKind.Int => v.I.ToString(System.Globalization.CultureInfo.InvariantCulture),
        ValueKind.Float => Value.FormatFloat(v.F),
        ValueKind.Bool => v.B ? "true" : "false",
        ValueKind.Str => v.S,
        ValueKind.Node => v.S == null ? "" : (Get(v.S)?.Name ?? v.S),
        ValueKind.List => string.Join(", ", SortItems(v.Items).Select(i => i.Contains('.') ? i[(i.IndexOf('.') + 1)..] : i)),
        _ => "",
    };
}

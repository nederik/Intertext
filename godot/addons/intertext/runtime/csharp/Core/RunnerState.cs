using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.Json;

namespace Intertext.Runtime;

public sealed class Local
{
    public Value Value;
    /// <summary>Global variable name for ref parameters, otherwise null.</summary>
    public string Ref;
}

public sealed class Frame
{
    public string ReturnTo;
    public Dictionary<string, Local> Locals = new(StringComparer.Ordinal);
}

/// <summary>Everything the runner needs to resume after a save/load (globals live in the variable store).</summary>
public sealed class RunnerState
{
    public Dictionary<string, int> Visits = new(StringComparer.Ordinal);
    public Dictionary<string, int> LastTurn = new(StringComparer.Ordinal);
    public Dictionary<string, int> ChoiceCounts = new(StringComparer.Ordinal);
    public Dictionary<string, int> Vary = new(StringComparer.Ordinal);
    public int Turns;
    public string Current;
    public string WaitingBlock;
    /// <summary>Paused on a waiting game event: the event node and the command index.</summary>
    public string WaitingEvent;
    public int WaitingEventIndex;
    /// <summary>Paused on a Wait for signal node.</summary>
    public string WaitingSignal;
    /// <summary>How many times each signal arrived.</summary>
    public Dictionary<string, int> SignalCounts = new(StringComparer.Ordinal);
    /// <summary>Last branch picked by each Random node (for "don't repeat").</summary>
    public Dictionary<string, int> LastRandom = new(StringComparer.Ordinal);
    /// <summary>Scene-local variable values (missing = start value). Not in the variable store.</summary>
    public Dictionary<string, Value> SceneVars = new(StringComparer.Ordinal);
    public List<Frame> Stack = new();
    public ulong Rng;

    public string ToJson()
    {
        using var ms = new MemoryStream();
        using (var w = new Utf8JsonWriter(ms, new JsonWriterOptions { Indented = false }))
        {
            w.WriteStartObject();
            WriteMap(w, "visits", Visits);
            WriteMap(w, "lastTurn", LastTurn);
            WriteMap(w, "choiceCounts", ChoiceCounts);
            WriteMap(w, "vary", Vary);
            w.WriteNumber("turns", Turns);
            WriteStr(w, "current", Current);
            WriteStr(w, "waitingBlock", WaitingBlock);
            WriteStr(w, "waitingEvent", WaitingEvent);
            w.WriteNumber("waitingEventIndex", WaitingEventIndex);
            WriteStr(w, "waitingSignal", WaitingSignal);
            WriteMap(w, "signalCounts", SignalCounts);
            WriteMap(w, "lastRandom", LastRandom);
            w.WriteStartObject("sceneVars");
            foreach (var kv in SceneVars.OrderBy(k => k.Key, StringComparer.Ordinal))
            {
                w.WritePropertyName(kv.Key);
                kv.Value.WriteJson(w);
            }
            w.WriteEndObject();
            w.WriteString("rng", Rng.ToString(System.Globalization.CultureInfo.InvariantCulture));
            w.WriteStartArray("stack");
            foreach (Frame f in Stack)
            {
                w.WriteStartObject();
                WriteStr(w, "returnTo", f.ReturnTo);
                w.WriteStartObject("locals");
                foreach (var kv in f.Locals.OrderBy(k => k.Key, StringComparer.Ordinal))
                {
                    w.WriteStartObject(kv.Key);
                    if (kv.Value.Ref != null) w.WriteString("ref", kv.Value.Ref);
                    else { w.WritePropertyName("value"); kv.Value.Value.WriteJson(w); }
                    w.WriteEndObject();
                }
                w.WriteEndObject();
                w.WriteEndObject();
            }
            w.WriteEndArray();
            w.WriteEndObject();
        }
        return Encoding.UTF8.GetString(ms.ToArray());
    }

    public static RunnerState FromJson(string json)
    {
        using JsonDocument doc = JsonDocument.Parse(json);
        JsonElement r = doc.RootElement;
        var s = new RunnerState
        {
            Visits = ReadMap(r, "visits"),
            LastTurn = ReadMap(r, "lastTurn"),
            ChoiceCounts = ReadMap(r, "choiceCounts"),
            Vary = ReadMap(r, "vary"),
            Turns = r.TryGetProperty("turns", out JsonElement t) ? t.GetInt32() : 0,
            Current = DialogueNode.Str(r, "current"),
            WaitingBlock = DialogueNode.Str(r, "waitingBlock"),
            WaitingEvent = DialogueNode.Str(r, "waitingEvent"),
            WaitingEventIndex = r.TryGetProperty("waitingEventIndex", out JsonElement wi) ? wi.GetInt32() : 0,
            WaitingSignal = DialogueNode.Str(r, "waitingSignal"),
            SignalCounts = ReadMap(r, "signalCounts"),
            LastRandom = ReadMap(r, "lastRandom"),
            Rng = r.TryGetProperty("rng", out JsonElement rng) ? ulong.Parse(rng.GetString(), System.Globalization.CultureInfo.InvariantCulture) : 0,
        };
        if (r.TryGetProperty("sceneVars", out JsonElement sv) && sv.ValueKind == JsonValueKind.Object)
            foreach (JsonProperty p in sv.EnumerateObject()) s.SceneVars[p.Name] = Value.FromJson(p.Value);
        if (r.TryGetProperty("stack", out JsonElement stack))
        {
            foreach (JsonElement f in stack.EnumerateArray())
            {
                var frame = new Frame { ReturnTo = DialogueNode.Str(f, "returnTo") };
                foreach (JsonProperty p in f.GetProperty("locals").EnumerateObject())
                {
                    frame.Locals[p.Name] = p.Value.TryGetProperty("ref", out JsonElement rf)
                        ? new Local { Ref = rf.GetString() }
                        : new Local { Value = Value.FromJson(p.Value.GetProperty("value")) };
                }
                s.Stack.Add(frame);
            }
        }
        return s;
    }

    private static void WriteStr(Utf8JsonWriter w, string name, string v)
    {
        if (v == null) w.WriteNull(name); else w.WriteString(name, v);
    }

    private static void WriteMap(Utf8JsonWriter w, string name, Dictionary<string, int> map)
    {
        w.WriteStartObject(name);
        foreach (var kv in map.OrderBy(k => k.Key, StringComparer.Ordinal)) w.WriteNumber(kv.Key, kv.Value);
        w.WriteEndObject();
    }

    private static Dictionary<string, int> ReadMap(JsonElement r, string name)
    {
        var map = new Dictionary<string, int>(StringComparer.Ordinal);
        if (r.TryGetProperty(name, out JsonElement m))
            foreach (JsonProperty p in m.EnumerateObject()) map[p.Name] = p.Value.GetInt32();
        return map;
    }
}

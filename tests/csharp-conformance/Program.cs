using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.Json;
using Intertext.Runtime;

namespace Intertext.Conformance;

internal static class Program
{
    private sealed class FixedFunctions(Dictionary<string, Value> results) : IGameFunctions
    {
        public bool TryCall(string name, Value[] args, out Value result) => results.TryGetValue(name, out result);
    }

    private static int Main(string[] args)
    {
        Console.OutputEncoding = Encoding.UTF8;
        string dir = args.Length > 0 ? args[0]
            : Environment.GetEnvironmentVariable("INTERTEXT_CONFORMANCE")
              ?? Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "..", "..", "..", "..", "..", "conformance"));
        if (!Directory.Exists(dir))
        {
            Console.Error.WriteLine("Conformance folder not found: " + dir);
            return 2;
        }

        int failed = 0, total = 0;
        foreach (string caseDir in Directory.GetDirectories(dir).OrderBy(d => d, StringComparer.Ordinal))
        {
            total++;
            string name = Path.GetFileName(caseDir);
            string expected = File.ReadAllText(Path.Combine(caseDir, "expected.txt"), Encoding.UTF8).Replace("\r\n", "\n").TrimEnd('\n');
            string actual;
            try { actual = Run(caseDir); }
            catch (Exception e) { actual = "EXCEPTION " + e; }
            if (actual == expected)
            {
                Console.WriteLine("PASS " + name);
            }
            else
            {
                failed++;
                Console.WriteLine("FAIL " + name);
                Console.WriteLine("--- expected\n" + expected + "\n--- actual\n" + actual + "\n---");
            }
        }
        Console.WriteLine($"{total - failed}/{total} passed");
        return failed == 0 ? 0 : 1;
    }

    public static string Run(string caseDir)
    {
        DialogueDatabase db = DialogueDatabase.LoadBundle(File.ReadAllText(Path.Combine(caseDir, "bundle.json"), Encoding.UTF8));
        using JsonDocument run = JsonDocument.Parse(File.ReadAllText(Path.Combine(caseDir, "run.json"), Encoding.UTF8));
        JsonElement r = run.RootElement;
        ulong seed = r.TryGetProperty("seed", out JsonElement sd) ? sd.GetUInt64() : 0;
        var fixedResults = new Dictionary<string, Value>();
        if (r.TryGetProperty("gameFunctions", out JsonElement gf))
            foreach (JsonProperty p in gf.EnumerateObject()) fixedResults[p.Name] = Value.FromJson(p.Value);

        var runner = new DialogueRunner(db, new MemoryVariableStore(), new FixedFunctions(fixedResults), seed);
        var log = new List<string>();
        if (r.TryGetProperty("runs", out JsonElement runs))
        {
            foreach (JsonElement one in runs.EnumerateArray())
            {
                log.Add("START " + (DialogueNode.Str(one, "start") ?? ""));
                if (!OneRun(runner, db, one, log)) break;
            }
        }
        else OneRun(runner, db, r, log);
        return string.Join("\n", log);
    }

    /// <summary>Plays one start until the end (or until picks/signals run out). False if the start failed.</summary>
    private static bool OneRun(DialogueRunner runner, DialogueDatabase db, JsonElement r, List<string> log)
    {
        string start = DialogueNode.Str(r, "start") ?? "";
        var picks = new Queue<int>(r.TryGetProperty("picks", out JsonElement pk) ? pk.EnumerateArray().Select(p => p.GetInt32()) : Enumerable.Empty<int>());
        var signals = new Queue<string>(r.TryGetProperty("signals", out JsonElement sg) ? sg.EnumerateArray().Select(p => p.GetString()) : Enumerable.Empty<string>());
        if (!runner.Start(start)) { log.Add("ERROR unknown node " + start); return false; }

        for (int guard = 0; guard < 10000; guard++)
        {
            DialogueEvent ev = runner.Continue();
            switch (ev)
            {
                case LineEvent l:
                    string tags = l.Tags.Count == 0 ? "" : "|" + string.Join(",", l.Tags.Select(t => t.Key + ":" + t.Value));
                    log.Add($"LINE {l.SpeakerId}|{l.Text}{tags}");
                    break;
                case ChoicesEvent c:
                    log.Add("CHOICES " + string.Join("|", c.Options.Select(o => o.Text)));
                    if (picks.Count == 0) { log.Add("END"); return true; }
                    int pick = picks.Dequeue();
                    log.Add("PICK " + pick);
                    runner.Choose(pick);
                    break;
                case GameEventEvent g:
                    log.Add($"EVENT {g.Name}|{string.Join(",", g.Args.Select(db.Format))}{(g.Wait ? "|wait" : "")}");
                    if (g.Wait) { log.Add("RESUME"); runner.Resume(); }
                    break;
                case WaitSignalEvent w:
                    log.Add($"WAIT {w.Signal}|{(w.Timeout is double t ? db.Format(Value.Float(t)) : "")}");
                    if (signals.Count == 0) { log.Add("END"); return true; }
                    string s = signals.Dequeue();
                    if (s == "timeout") { log.Add("TIMEOUT"); runner.Timeout(); }
                    else { log.Add("SIGNAL " + s); runner.Signal(s); }
                    break;
                case EndEvent e:
                    log.Add(e.Error == null ? "END" : "ERROR " + e.Error);
                    return true;
                default:
                    log.Add("ERROR unexpected event " + ev.GetType().Name);
                    return true;
            }
        }
        log.Add("ERROR transcript too long");
        return true;
    }
}

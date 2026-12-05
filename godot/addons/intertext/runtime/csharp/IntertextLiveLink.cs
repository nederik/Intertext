using System;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace Intertext.Runtime;

/// <summary>
/// Tells an open Intertext window where the game's dialogue is (the "Live game" panel). Debug runs only, one way:
/// Intertext never stops or changes the game. Sending happens in the background; if Intertext is closed or
/// anything fails, it is silently skipped.
/// </summary>
public sealed class IntertextLiveLink : IDisposable
{
    private readonly HttpClient _http = new(new SocketsHttpHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(2) };
    private readonly string _infoPath;
    private int _sending;

    public IntertextLiveLink(string infoPath = null) => _infoPath = infoPath ?? DefaultInfoPath();

    /// <summary>The file the open Intertext window writes (port and token).</summary>
    private static string DefaultInfoPath()
    {
        string Env(string k) => Environment.GetEnvironmentVariable(k) is { Length: > 0 } v ? v : null;
        string dir = Env("INTERTEXT_DATA_DIR");
        if (dir == null)
        {
            if (OperatingSystem.IsWindows())
                dir = Path.Combine(Env("APPDATA") ?? Path.GetTempPath(), "Intertext");
            else if (OperatingSystem.IsMacOS())
                dir = Path.Combine(Env("HOME") ?? "", "Library", "Application Support", "Intertext");
            else
                dir = Path.Combine(Env("XDG_CONFIG_HOME") ?? Path.Combine(Env("HOME") ?? "", ".config"), "intertext");
        }
        return Path.Combine(dir, "control.json");
    }

    /// <summary>The state to send. <paramref name="shown"/> is the event the player last got: its node is on screen.</summary>
    public static string Snapshot(DialogueRunner runner, DialogueEvent shown, string globalsJson, string project)
    {
        (string kind, string node) = shown switch
        {
            LineEvent l => ("line", l.NodeId),
            ChoicesEvent c => ("choices", c.NodeId),
            GameEventEvent g => ("game", g.NodeId),
            WaitSignalEvent w => ("waitSignal", w.NodeId),
            EndEvent => ("end", null),
            _ => ("running", runner.CurrentNodeId),
        };
        using var ms = new MemoryStream();
        using (var w = new Utf8JsonWriter(ms))
        {
            w.WriteStartObject();
            w.WriteString("project", project);
            w.WriteString("event", kind);
            w.WriteString("node", node);
            w.WritePropertyName("variables");
            w.WriteRawValue(globalsJson);
            w.WriteStartObject("sceneVariables");
            foreach (VariableDef def in runner.Database.Variables.Where(v => v.Scene != null))
            {
                w.WritePropertyName(def.Name);
                (runner.State.SceneVars.TryGetValue(def.Name, out Value v) ? v : def.Initial).WriteJson(w);
            }
            w.WriteEndObject();
            w.WriteStartObject("visits");
            foreach (var kv in runner.State.Visits) w.WriteNumber(kv.Key, kv.Value);
            w.WriteEndObject();
            w.WriteEndObject();
        }
        return Encoding.UTF8.GetString(ms.ToArray());
    }

    /// <summary>Sends in the background. False while the previous send is still running (try again later).</summary>
    public bool TrySend(string snapshot)
    {
        if (Interlocked.Exchange(ref _sending, 1) == 1)
            return false;
        Task.Run(async () =>
        {
            try { await Send(snapshot); }
            catch { /* Intertext is closed or unreachable: the game is not affected */ }
            finally { Volatile.Write(ref _sending, 0); }
        });
        return true;
    }

    private async Task Send(string snapshot)
    {
        if (!File.Exists(_infoPath))
            return;
        using JsonDocument info = JsonDocument.Parse(await File.ReadAllTextAsync(_infoPath));
        int port = info.RootElement.GetProperty("port").GetInt32();
        string token = JsonSerializer.Serialize(info.RootElement.GetProperty("token").GetString());
        using var body = new StringContent($"{{\"token\":{token},\"cmd\":\"game_state\",\"payload\":{snapshot}}}", Encoding.UTF8, "application/json");
        using HttpResponseMessage _ = await _http.PostAsync($"http://127.0.0.1:{port}/control", body);
    }

    public void Dispose() => _http.Dispose();
}

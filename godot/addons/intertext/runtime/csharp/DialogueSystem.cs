using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using Godot;
using FileAccess = Godot.FileAccess;

namespace Intertext.Runtime;

/// <summary>
/// The "Dialogue" autoload for C# projects (added by the Intertext addon). Loads the dialogue Intertext exports
/// to res://dialogues and keeps one <see cref="DialogueRunner"/>, so visit counts and once-only choices last the
/// whole game. Usage: <c>DialogueSystem.Instance.Start("storm")</c>, then <c>Continue()</c> / <c>Choose(i)</c>.
/// In debug runs the dialogue reloads when Intertext saves, and the game reports to Intertext's Live game panel.
/// </summary>
public partial class DialogueSystem : Node
{
    public static DialogueSystem Instance { get; private set; }

    /// <summary>The dialogue was (re)loaded; a running conversation goes on from a safe point.</summary>
    [Signal] public delegate void ReloadedEventHandler();
    /// <summary>A waiting game event finished; call <see cref="Continue"/> again.</summary>
    [Signal] public delegate void EventFinishedEventHandler();
    /// <summary>The awaited signal arrived or its time ran out; call <see cref="Continue"/> again.</summary>
    [Signal] public delegate void WaitFinishedEventHandler();
    /// <summary>A game signal started a scene ("Starts on signal"): open the dialogue box and call Continue().</summary>
    [Signal] public delegate void SceneTriggeredEventHandler(string node);

    public string Folder { get; private set; } = "res://dialogues";
    public DialogueDatabase Database { get; private set; }
    public DialogueRunner Runner { get; private set; }
    public GameState State { get; } = new();
    public string LoadError { get; private set; }

    private readonly DialogueFunctionRegistry _functions = new();
    private readonly DialogueEventRegistry _events = new();
    private readonly List<string> _queuedScenes = new();
    private GameEventEvent _running;
    private bool _active;
    private WaitSignalEvent _waitingFor;
    private double _waitElapsed;
    private DialogueEvent _shown;
    private long _manifestTime;
    private double _reloadCheck;
    private IntertextLiveLink _live;
    private string _projectPath;
    private double _liveIn;

    private const double ReloadEvery = 0.5;
    private const double LiveDebounce = 0.1;
    private const double LiveHeartbeat = 4;

    public override void _EnterTree()
    {
        Instance = this;
        GameState.Instance = State;
    }

    public override void _Ready()
    {
        Folder = (string)ProjectSettings.GetSetting("intertext/dialogues_folder", Folder);
        Load();
        if (OS.IsDebugBuild())
        {
            _projectPath = ProjectSettings.GlobalizePath("res://");
            _live = new IntertextLiveLink();
            State.VariableChanged += _ => ReportLive();
        }
    }

    public override void _ExitTree()
    {
        _live?.Dispose();
        _live = null;
    }

    public override void _Process(double delta)
    {
        TickTimeout(delta);
        if (!OS.IsDebugBuild())
            return;
        _reloadCheck -= delta;
        if (_reloadCheck <= 0)
        {
            _reloadCheck = ReloadEvery;
            long t = (long)FileAccess.GetModifiedTime($"{Folder}/manifest.json");
            if (t != 0 && t != _manifestTime)
                Load();
        }
        TickLive(delta);
    }

    /// <summary>Starts a conversation at a node name or id; null = the story's start node.</summary>
    public bool Start(string nodeName = null)
    {
        _running = null;
        _waitingFor = null;
        _shown = null;
        _active = Runner?.Start(nodeName) ?? false;
        ReportLive();
        return _active;
    }

    /// <summary>True from Start() until the end event.</summary>
    public bool IsActive => _active;

    /// <summary>
    /// The game sends a signal (fields marked [DialogueSignal]). It is always counted. If the dialogue waits for it,
    /// it goes on (<see cref="WaitFinished"/>). Otherwise a scene that starts on it starts now, or after the running
    /// conversation.
    /// </summary>
    public void SendSignal(string name)
    {
        if (Runner == null || string.IsNullOrEmpty(name))
            return;
        ReportLive();
        if (Runner.Signal(name))
        {
            _waitingFor = null;
            EmitSignal(SignalName.WaitFinished);
            return;
        }
        SignalTrigger trigger = Database.Triggers.FirstOrDefault(t => t.Signal == name);
        if (trigger == null)
            return;
        if (_active)
        {
            if (!_queuedScenes.Contains(trigger.Node))
                _queuedScenes.Add(trigger.Node);
            return;
        }
        StartTriggered(trigger.Node);
    }

    private void StartTriggered(string node)
    {
        if (Start(node))
            EmitSignal(SignalName.SceneTriggered, node);
    }

    // The time limit of a "Wait for signal" node counts game time (it stops while the game is paused).
    private void TickTimeout(double delta)
    {
        if (_waitingFor?.Timeout is not double limit || Runner == null)
            return;
        if (!Runner.IsWaitingForSignal || Runner.CurrentNodeId != _waitingFor.NodeId)
        {
            _waitingFor = null;
            return;
        }
        _waitElapsed += delta;
        if (_waitElapsed < limit)
            return;
        _waitingFor = null;
        Runner.Timeout();
        EmitSignal(SignalName.WaitFinished);
    }

    /// <summary>
    /// The next event. Game event commands are sent to the game here: ones that don't wait never reach the
    /// caller; a waiting one is returned as a <see cref="GameEventEvent"/>, the dialogue goes on by itself when it
    /// is done and <see cref="EventFinished"/> is emitted (then call Continue() again).
    /// </summary>
    public DialogueEvent Continue()
    {
        _shown = NextEvent();
        ReportLive();
        return _shown;
    }

    private DialogueEvent NextEvent()
    {
        if (Runner == null)
            return new EndEvent(LoadError ?? "no dialogue loaded");
        while (true)
        {
            DialogueEvent ev = Runner.Continue();
            if (ev is WaitSignalEvent w)
            {
                if (!ReferenceEquals(w, _waitingFor))
                {
                    _waitingFor = w;
                    _waitElapsed = 0;
                }
                return w;
            }
            if (ev is EndEvent)
            {
                _active = false;
                _waitingFor = null;
                if (_queuedScenes.Count > 0)
                {
                    string next = _queuedScenes[0];
                    _queuedScenes.RemoveAt(0);
                    Callable.From(() => StartTriggered(next)).CallDeferred();
                }
                return ev;
            }
            if (ev is not GameEventEvent g)
                return ev;
            if (ReferenceEquals(g, _running))
                return g; // still running
            Task task = _events.Run(g.Name, g.Args);
            if (!g.Wait)
                continue;
            if (task.IsCompleted)
            {
                Runner.Resume();
                continue;
            }
            _running = g;
            _ = ResumeWhenDone(g, task);
            return g;
        }
    }

    public void Choose(int index)
    {
        Runner?.Choose(index);
        ReportLive();
    }

    private async Task ResumeWhenDone(GameEventEvent g, Task task)
    {
        try
        {
            await task;
        }
        catch (Exception e)
        {
            GD.PushError($"Intertext: game event \"{g.Name}\" failed: {e.Message}");
        }
        if (!ReferenceEquals(_running, g))
            return; // the conversation was restarted meanwhile
        _running = null;
        Runner?.Resume();
        EmitSignal(SignalName.EventFinished);
    }

    /// <summary>A new game: variables back to their start values, counters to zero.</summary>
    public void NewGame()
    {
        if (Database == null)
            return;
        State.ResetTo(Database);
        _running = null;
        _waitingFor = null;
        _active = false;
        _shown = null;
        _queuedScenes.Clear();
        Runner = new DialogueRunner(Database, State, _functions, NewSeed());
        ReportLive();
    }

    /// <summary>Everything to save with the game: variables and the runner state, as JSON.</summary>
    public string SaveGame() => $"{{\"variables\":{State.ToJson()},\"runner\":{Runner?.State.ToJson() ?? "null"}}}";

    public void LoadGame(string json)
    {
        if (Runner == null || string.IsNullOrEmpty(json))
            return;
        using var doc = System.Text.Json.JsonDocument.Parse(json);
        State.LoadJson(doc.RootElement.GetProperty("variables").GetRawText());
        _running = null;
        _waitingFor = null;
        _shown = null;
        if (doc.RootElement.TryGetProperty("runner", out var r) && r.ValueKind == System.Text.Json.JsonValueKind.Object)
            Runner.Restore(RunnerState.FromJson(r.GetRawText()));
        _active = Runner.CurrentNodeId != null;
        ReportLive();
    }

    /// <summary>The character resource for a speaker id (res://data/characters/&lt;id&gt;.tres), or null.</summary>
    public Resource Character(string id) =>
        !string.IsNullOrEmpty(id) && ResourceLoader.Exists($"res://data/characters/{id}.tres") ? GD.Load<Resource>($"res://data/characters/{id}.tres") : null;

    /// <summary>The name to show for a speaker id ("" for narration).</summary>
    public string SpeakerName(string id)
    {
        Resource c = Character(id);
        Variant name = c?.Get("display_name") ?? default;
        return name.VariantType == Variant.Type.String ? name.AsString() : id ?? "";
    }

    private static ulong NewSeed() => (ulong)GD.Randi() << 32 | GD.Randi();

    private void Load()
    {
        string manifest = $"{Folder}/manifest.json";
        _manifestTime = (long)FileAccess.GetModifiedTime(manifest);
        if (!FileAccess.FileExists(manifest))
        {
            LoadError = "No dialogue yet: save in Intertext (Ctrl+S) to export it.";
            return;
        }
        DialogueDatabase db;
        try
        {
            db = DialogueDatabase.Load(rel => FileAccess.GetFileAsString($"{Folder}/{rel}"));
        }
        catch (Exception e)
        {
            LoadError = e.Message;
            GD.PushError($"Intertext: the dialogue could not be loaded: {e.Message}");
            return;
        }
        LoadError = null;
        bool first = Database == null;
        Database = db;
        if (Runner == null)
        {
            if (first)
                State.ResetTo(db);
            Runner = new DialogueRunner(db, State, _functions, NewSeed());
        }
        else
        {
            Runner.Reload(db);
            GD.Print("Intertext: dialogue reloaded");
        }
        EmitSignal(SignalName.Reloaded);
    }

    private void ReportLive() => _liveIn = Math.Min(_liveIn, LiveDebounce);

    private void TickLive(double delta)
    {
        if (_live == null || Runner == null)
            return;
        _liveIn -= delta;
        if (_liveIn > 0)
            return;
        _liveIn = LiveHeartbeat;
        try
        {
            if (!_live.TrySend(IntertextLiveLink.Snapshot(Runner, _shown, State.ToJson(), _projectPath)))
                _liveIn = LiveDebounce;
        }
        catch (Exception)
        {
            // e.g. a number JSON cannot hold (NaN): this is only a development view and must not affect the game.
        }
    }
}

using System;
using System.Collections.Generic;
using System.Linq;
using System.Text;

namespace Intertext.Runtime;

// ---------------- Events ----------------

public abstract record DialogueEvent;

/// <summary>A line of dialogue. <see cref="SpeakerId"/> is empty for narration.</summary>
public sealed record LineEvent(string SpeakerId, string Text, IReadOnlyList<Tag> Tags, string NodeId) : DialogueEvent;

public sealed record ChoiceOption(int Index, string Text, string NodeId, string ChoiceId);

public sealed record ChoicesEvent(IReadOnlyList<ChoiceOption> Options, string NodeId) : DialogueEvent;

/// <summary>
/// A game event command: the game runs <see cref="Name"/>(<see cref="Args"/>). With <see cref="Wait"/> the
/// dialogue pauses until <see cref="DialogueRunner.Resume"/>; Continue() returns this same object meanwhile,
/// so the host must run it only once.
/// </summary>
public sealed record GameEventEvent(string Name, Value[] Args, bool Wait, string NodeId) : DialogueEvent;

/// <summary>
/// Paused on a Wait for signal node until the game calls <see cref="DialogueRunner.Signal"/> with
/// <see cref="Signal"/>. With a <see cref="Timeout"/> (seconds) the host counts the time and calls
/// <see cref="DialogueRunner.Timeout"/>. Continue() returns this same object meanwhile.
/// </summary>
public sealed record WaitSignalEvent(string Signal, double? Timeout, string NodeId) : DialogueEvent;

/// <summary>The dialogue ended. <see cref="Error"/> is null on a normal end.</summary>
public sealed record EndEvent(string Error) : DialogueEvent;

// ---------------- Host interfaces ----------------

public interface IVariableStore
{
    bool TryGet(string name, out Value value);
    void Set(string name, Value value);
}

public interface IGameFunctions
{
    bool TryCall(string name, Value[] args, out Value result);
}

public sealed class MemoryVariableStore : IVariableStore
{
    public readonly Dictionary<string, Value> Values = new(StringComparer.Ordinal);
    public bool TryGet(string name, out Value value) => Values.TryGetValue(name, out value);
    public void Set(string name, Value value) => Values[name] = value;
}

public sealed class DialogueError(string message) : Exception(message);

// ---------------- Runner ----------------

/// <summary>
/// Executes Intertext dialogue graphs. Semantics are defined in Intertext/docs/runtime-format.md and must
/// stay identical to the Rust runtime in Intertext (checked by the conformance tests).
/// </summary>
public sealed class DialogueRunner
{
    public const int MaxDepth = 256;
    public const int MaxSteps = 100000;

    private DialogueDatabase db;
    private readonly IVariableStore vars;
    private readonly IGameFunctions functions;

    private RunnerState st = new();
    private readonly Queue<DialogueEvent> queue = new();
    private readonly List<Frame> fnFrames = new();
    private HeldLine held;
    private ChoicesEvent waiting;
    private List<PendingChoice> waitingOptions = new();
    private GameEventEvent waitingEvent;
    private WaitSignalEvent waitingSignal;

    private sealed class HeldLine
    {
        public string Speaker;
        public StringBuilder Text = new();
        public List<Tag> Tags = new();
        public string NodeId;
    }

    private sealed record PendingChoice(BlockNode Owner, Choice Choice, string DisplayBlock);

    public DialogueRunner(DialogueDatabase db, IVariableStore vars, IGameFunctions functions = null, ulong seed = 0)
    {
        this.db = db;
        this.vars = vars;
        this.functions = functions;
        st.Rng = seed;
        EnsureDefaults();
    }

    public DialogueDatabase Database => db;
    public RunnerState State => st;
    /// <summary>Node currently executing or waiting for a choice (for editor highlighting).</summary>
    public string CurrentNodeId => st.WaitingEvent ?? st.WaitingSignal ?? (waiting != null ? st.WaitingBlock : st.Current);
    public bool IsWaitingForChoice => waiting != null && queue.Count == 0;
    /// <summary>True while paused on a waiting game event (call <see cref="Resume"/> when the game is done).</summary>
    public bool IsWaitingForEvent => waitingEvent != null;
    /// <summary>True while paused on a Wait for signal node.</summary>
    public bool IsWaitingForSignal => waitingSignal != null;

    private void EnsureDefaults()
    {
        foreach (var kv in db.InitialGlobals())
            if (!vars.TryGet(kv.Key, out _))
                vars.Set(kv.Key, kv.Value);
    }

    /// <summary>Starts (or restarts) a conversation at a node id or name. Visit counts and variables persist.</summary>
    public bool Start(string idOrName = null)
    {
        DialogueNode node = db.Find(idOrName ?? db.Start);
        ResetFlow();
        if (node == null) return false;
        ResetSceneVars(node.Id);
        st.Current = node.Id;
        return true;
    }

    /// <summary>A scene or conversation starts (Start, or a call into it): its scene-local variables start over.</summary>
    private void ResetSceneVars(string root)
    {
        foreach (VariableDef v in db.SceneVarsOf(root)) st.SceneVars.Remove(v.Name);
    }

    private void ResetFlow()
    {
        queue.Clear();
        fnFrames.Clear();
        st.Stack.Clear();
        held = null;
        waiting = null;
        waitingOptions.Clear();
        st.WaitingBlock = null;
        waitingEvent = null;
        st.WaitingEvent = null;
        st.WaitingEventIndex = 0;
        waitingSignal = null;
        st.WaitingSignal = null;
        st.Current = null;
    }

    /// <summary>The game sent <paramref name="name"/>. It is always counted (see signalCount); a Wait for signal
    /// node waiting for it goes on. Returns true when the dialogue resumed.</summary>
    public bool Signal(string name)
    {
        st.SignalCounts[name] = st.SignalCounts.GetValueOrDefault(name) + 1;
        if (st.WaitingSignal == null) return false;
        if (db.Get(st.WaitingSignal) is not WaitSignalNode node || node.Signal != name) return false;
        waitingSignal = null;
        st.WaitingSignal = null;
        Goto(node.Next);
        return true;
    }

    /// <summary>The host's timer for the waiting signal ran out: take the timeout exit.</summary>
    public bool Timeout()
    {
        if (st.WaitingSignal == null) return false;
        string id = st.WaitingSignal;
        waitingSignal = null;
        st.WaitingSignal = null;
        Goto((db.Get(id) as WaitSignalNode)?.TimeoutNext);
        return true;
    }

    /// <summary>The game finished a waiting game event: run the node's remaining commands, then go on.
    /// Returns false when nothing was waiting.</summary>
    public bool Resume()
    {
        if (st.WaitingEvent == null) return false;
        string id = st.WaitingEvent;
        int index = st.WaitingEventIndex;
        waitingEvent = null;
        st.WaitingEvent = null;
        st.WaitingEventIndex = 0;
        try
        {
            EventNode node = db.Get(id) as EventNode ?? throw new DialogueError("unknown node " + id);
            RunCommands(node, index + 1);
        }
        catch (DialogueError e)
        {
            ResetFlow();
            queue.Enqueue(new EndEvent(e.Message));
        }
        return true;
    }

    /// <summary>
    /// True when the next <see cref="Continue"/> only hands out choices or the end that are already decided:
    /// nothing new to read, so an interface that shows one line per click can show it right away.
    /// Reading this changes nothing.
    /// </summary>
    public bool NextNeedsNoClick => queue.Count == 0 && waitingEvent == null && waitingSignal == null
        && (waiting != null || (held == null && (st.Current == null || IsChoiceOnly(st.Current))));

    // A block with no lines of its own: stepping into it only offers its choices.
    private bool IsChoiceOnly(string id) =>
        db.Get(id) is BlockNode { Lines.Length: 0 } b && (b.Choices.Length > 0 || b.Includes.Length > 0);

    public DialogueEvent Continue()
    {
        int steps = 0;
        try
        {
            while (true)
            {
                if (queue.Count > 0) return queue.Dequeue();
                if (waitingEvent != null) return waitingEvent;
                if (waitingSignal != null) return waitingSignal;
                if (waiting != null) return waiting;
                if (st.Current == null)
                {
                    if (FlushHeld()) continue;
                    return new EndEvent(null);
                }
                if (++steps > MaxSteps) throw new DialogueError("step limit exceeded");
                Step();
            }
        }
        catch (DialogueError e)
        {
            ResetFlow();
            return new EndEvent(e.Message);
        }
    }

    public void Choose(int index)
    {
        try
        {
            if (waiting == null || queue.Count > 0 || index < 0 || index >= waitingOptions.Count)
                throw new DialogueError("invalid choice " + index);
            PendingChoice pick = waitingOptions[index];
            waiting = null;
            waitingOptions = new List<PendingChoice>();
            st.WaitingBlock = null;
            TakeChoice(pick, countTurn: true);
        }
        catch (DialogueError e)
        {
            ResetFlow();
            queue.Enqueue(new EndEvent(e.Message));
        }
    }

    /// <summary>Hot reload: swap the database and continue from a safe point.</summary>
    public void Reload(DialogueDatabase newDb)
    {
        db = newDb;
        EnsureDefaults();
        if (st.WaitingSignal != null)
        {
            if (db.Get(st.WaitingSignal) is not WaitSignalNode) ResetFlow();
        }
        else if (st.WaitingEvent != null)
        {
            // Keep waiting if that command still exists; otherwise start over like a missing node.
            if (!(db.Get(st.WaitingEvent) is EventNode en && st.WaitingEventIndex < en.Commands.Length)) ResetFlow();
        }
        else if (waiting != null)
        {
            string blockId = st.WaitingBlock;
            waiting = null;
            waitingOptions.Clear();
            st.WaitingBlock = null;
            if (db.Get(blockId) is BlockNode block)
            {
                try { OfferChoices(block, allowFallback: false); }
                catch (DialogueError) { ResetFlow(); }
                if (waiting == null) ResetFlow();
            }
            else ResetFlow();
        }
        else if (st.Current != null && db.Get(st.Current) == null)
        {
            ResetFlow();
        }
    }

    /// <summary>Restores a saved state. If it was waiting for a choice, the choices are offered again.</summary>
    public void Restore(RunnerState state)
    {
        ResetFlow();
        st = state;
        string waitingBlock = st.WaitingBlock;
        st.WaitingBlock = null;
        if (st.WaitingSignal != null)
        {
            if (db.Get(st.WaitingSignal) is WaitSignalNode wn) waitingSignal = new WaitSignalEvent(wn.Signal, wn.Timeout, wn.Id);
            else st.WaitingSignal = null;
        }
        else if (st.WaitingEvent != null)
        {
            // Paused on a game event: offer the same event again (the game runs it anew after loading).
            if (db.Get(st.WaitingEvent) is EventNode en && st.WaitingEventIndex < en.Commands.Length)
                waitingEvent = MakeEvent(en, en.Commands[st.WaitingEventIndex]);
            else { st.WaitingEvent = null; st.WaitingEventIndex = 0; }
        }
        else if (waitingBlock != null && db.Get(waitingBlock) is BlockNode block)
            OfferChoices(block, allowFallback: false);
    }

    // ---------------- Flow ----------------

    private void Goto(string id)
    {
        st.Current = id;
        if (id == null) st.Stack.Clear();
    }

    private void Step()
    {
        DialogueNode node = db.Get(st.Current) ?? throw new DialogueError("unknown node " + st.Current);
        st.Visits[node.Id] = st.Visits.GetValueOrDefault(node.Id) + 1;
        st.LastTurn[node.Id] = st.Turns;

        switch (node)
        {
            case BlockNode b:
                foreach (Line line in b.Lines) EmitLine(line, b.Id);
                if (!OfferChoices(b, allowFallback: true))
                {
                    if (b.Choices.Length == 0 && b.Includes.Length == 0) Goto(b.Next);
                    else Goto(null); // had choices, none available
                }
                break;
            case SetNode s:
                ApplySet(s);
                Goto(s.Next);
                break;
            case ConditionNode c:
                Goto(EvalCondition(c));
                break;
            case SwitchNode sw:
                Goto(EvalSwitch(sw));
                break;
            case CallNode call:
            {
                DialogueNode target = db.Get(call.Target) ?? throw new DialogueError("unknown node " + call.Target);
                Param[] ps = target is BlockNode tb ? tb.Params : Array.Empty<Param>();
                if (st.Stack.Count >= MaxDepth) throw new DialogueError("call depth exceeded");
                Frame frame = BindFrame(ps, call.Args);
                frame.ReturnTo = call.Next;
                // After the arguments are evaluated: they may still read the old values.
                ResetSceneVars(target.Id);
                st.Stack.Add(frame);
                st.Current = target.Id;
                break;
            }
            case ReturnNode:
                if (st.Stack.Count == 0) Goto(null);
                else
                {
                    Frame f = st.Stack[^1];
                    st.Stack.RemoveAt(st.Stack.Count - 1);
                    Goto(f.ReturnTo);
                }
                break;
            case JumpVarNode j:
            {
                Value v = Lookup(j.Var);
                Goto(v.Kind == ValueKind.Node ? v.S : null);
                break;
            }
            case EventNode ev:
                RunCommands(ev, 0);
                break;
            case RandomNode rn:
                Goto(PickRandom(rn));
                break;
            case WaitSignalNode ws:
                FlushHeld();
                waitingSignal = new WaitSignalEvent(ws.Signal, ws.Timeout, ws.Id);
                st.WaitingSignal = ws.Id;
                st.Current = ws.Id;
                break;
            default: // end, function
                Goto(null);
                break;
        }
    }

    /// <summary>Weights ≤ 0 or non-numeric count as 0, floats are truncated; a zero total takes the first branch.</summary>
    private string PickRandom(RandomNode rn)
    {
        if (rn.Branches.Length == 0) return null;
        var weights = new long[rn.Branches.Length];
        for (int i = 0; i < weights.Length; i++)
        {
            Value w = Eval(rn.Branches[i].Weight);
            weights[i] = w.Kind switch
            {
                ValueKind.Int => Math.Max(w.I, 0),
                ValueKind.Float => Math.Max(Value.SaturatingToLong(w.F), 0),
                _ => 0,
            };
        }
        if (rn.NoRepeat && st.LastRandom.TryGetValue(rn.Id, out int last) && last < weights.Length)
        {
            bool others = false;
            for (int i = 0; i < weights.Length; i++) if (i != last && weights[i] > 0) others = true;
            if (others) weights[last] = 0;
        }
        long total = 0;
        foreach (long w in weights) total = unchecked(total + w);
        int chosen;
        if (total <= 0) chosen = 0;
        else
        {
            long r = RandomRange(0, total - 1);
            chosen = weights.Length - 1;
            for (int i = 0; i < weights.Length; i++)
            {
                if (r < weights[i]) { chosen = i; break; }
                r -= weights[i];
            }
        }
        st.LastRandom[rn.Id] = chosen;
        return rn.Branches[chosen].To;
    }

    /// <summary>Queues the event node's commands from <paramref name="from"/> on; pauses at the first waiting one.</summary>
    private void RunCommands(EventNode node, int from)
    {
        for (int i = from; i < node.Commands.Length; i++)
        {
            FlushHeld(); // lines held by glue come before the event
            GameEventEvent ev = MakeEvent(node, node.Commands[i]);
            if (ev.Wait)
            {
                waitingEvent = ev;
                st.WaitingEvent = node.Id;
                st.WaitingEventIndex = i;
                st.Current = node.Id;
                return;
            }
            queue.Enqueue(ev);
        }
        Goto(node.Next);
    }

    private GameEventEvent MakeEvent(EventNode node, Command c) =>
        new(c.Name, c.Args.Select(Eval).ToArray(), c.Wait, node.Id);

    /// <summary>Collects choices; returns true if the flow is now waiting or a fallback was taken.</summary>
    private bool OfferChoices(BlockNode b, bool allowFallback)
    {
        var options = new List<PendingChoice>();
        foreach (Choice c in b.Choices) options.Add(new PendingChoice(b, c, b.Id));
        foreach (string inc in b.Includes)
        {
            BlockNode ib = db.Get(inc) as BlockNode ?? throw new DialogueError("unknown node " + inc);
            foreach (Choice c in ib.Choices) options.Add(new PendingChoice(ib, c, b.Id));
        }

        var available = options.Where(IsAvailable).ToList();
        var shown = available.Where(o => !o.Choice.Fallback).ToList();
        if (shown.Count > 0)
        {
            FlushHeld();
            var list = new List<ChoiceOption>();
            for (int i = 0; i < shown.Count; i++)
                list.Add(new ChoiceOption(i, EvalText(shown[i].Choice.Shown).Trim(), shown[i].Owner.Id, shown[i].Choice.Id));
            waiting = new ChoicesEvent(list, b.Id);
            waitingOptions = shown;
            st.WaitingBlock = b.Id;
            return true;
        }
        if (allowFallback)
        {
            PendingChoice fb = available.FirstOrDefault(o => o.Choice.Fallback);
            if (fb != null)
            {
                TakeChoice(fb, countTurn: false);
                return true;
            }
        }
        return false;
    }

    private bool IsAvailable(PendingChoice o)
    {
        Choice c = o.Choice;
        if (!c.Sticky && st.ChoiceCounts.GetValueOrDefault(ChoiceKey(o.Owner.Id, c.Id)) > 0) return false;
        return c.Cond == null || Eval(c.Cond).Truthy;
    }

    private static string ChoiceKey(string node, string choice) => node + "/" + choice;

    private void TakeChoice(PendingChoice pick, bool countTurn)
    {
        if (countTurn) st.Turns++;
        string key = ChoiceKey(pick.Owner.Id, pick.Choice.Id);
        st.ChoiceCounts[key] = st.ChoiceCounts.GetValueOrDefault(key) + 1;
        string after = EvalText(pick.Choice.After).Trim();
        if (after.Length > 0) queue.Enqueue(new LineEvent("", after, Array.Empty<Tag>(), pick.Owner.Id));
        Goto(pick.Choice.To == "@back" ? pick.DisplayBlock : pick.Choice.To);
    }

    private void EmitLine(Line line, string nodeId)
    {
        string text = EvalText(line.Text);
        if (held != null)
        {
            held.Text.Append(text);
            held.Tags.AddRange(line.Tags);
            if (!line.Glue) FlushHeld();
            return;
        }
        string speaker = ResolveSpeaker(line.Speaker);
        if (line.Glue)
        {
            held = new HeldLine { Speaker = speaker, NodeId = nodeId };
            held.Text.Append(text);
            held.Tags.AddRange(line.Tags);
            return;
        }
        string trimmed = text.Trim();
        if (trimmed.Length == 0) return;
        queue.Enqueue(new LineEvent(speaker, trimmed, line.Tags, nodeId));
    }

    private bool FlushHeld()
    {
        if (held == null) return false;
        HeldLine h = held;
        held = null;
        string t = h.Text.ToString().Trim();
        if (t.Length == 0) return false;
        queue.Enqueue(new LineEvent(h.Speaker, t, h.Tags, h.NodeId));
        return true;
    }

    private string ResolveSpeaker(Speaker s) => s.Kind switch
    {
        SpeakerKind.Char => s.Value,
        SpeakerKind.Var => db.Format(Lookup(s.Value)),
        _ => "",
    };

    private void ApplySet(SetNode s)
    {
        foreach (SetOp op in s.Ops)
        {
            Value v = Eval(op.Value);
            if (op.Op != "=")
                v = BinOp(op.Op.Substring(0, op.Op.Length - 1), Lookup(op.Target), v);
            Assign(op.Target, v);
        }
    }

    private string EvalCondition(ConditionNode c)
    {
        foreach (Branch b in c.Branches)
            if (Eval(b.Cond).Truthy) return b.To;
        return c.Else;
    }

    private string EvalSwitch(SwitchNode sw)
    {
        Value v = Eval(sw.Value);
        foreach (Case c in sw.Cases)
            if (Equal(v, Eval(c.Match))) return c.To;
        return sw.Default;
    }

    // ---------------- Variables ----------------

    private Frame CurrentFrame => fnFrames.Count > 0 ? fnFrames[^1] : (st.Stack.Count > 0 ? st.Stack[^1] : null);

    private Value Lookup(string name)
    {
        Frame f = CurrentFrame;
        if (f != null && f.Locals.TryGetValue(name, out Local local))
            return local.Ref != null ? LookupGlobal(local.Ref) : local.Value;
        return LookupGlobal(name);
    }

    private Value LookupGlobal(string name)
    {
        if (db.TryGetConst(name, out Value c)) return c;
        if (db.SceneVar(name) is VariableDef sv) return st.SceneVars.TryGetValue(name, out Value s) ? s : sv.Initial;
        if (vars.TryGet(name, out Value v)) return v;
        throw new DialogueError("unknown variable " + name);
    }

    private void Assign(string name, Value v)
    {
        Frame f = CurrentFrame;
        if (f != null && f.Locals.TryGetValue(name, out Local local))
        {
            if (local.Ref != null) AssignGlobal(local.Ref, v);
            else local.Value = v;
            return;
        }
        AssignGlobal(name, v);
    }

    private void AssignGlobal(string name, Value v)
    {
        if (db.SceneVar(name) != null) { st.SceneVars[name] = v; return; }
        if (db.IsConst(name)) return;
        vars.Set(name, v);
    }

    private Frame BindFrame(Param[] ps, Expr[] args)
    {
        var frame = new Frame();
        for (int i = 0; i < ps.Length; i++)
        {
            Expr arg = i < args.Length ? args[i] : null;
            if (ps[i].Ref && arg is VarExpr ve)
            {
                string refName = ResolveRefName(ve.Name);
                frame.Locals[ps[i].Name] = refName != null
                    ? new Local { Ref = refName }
                    : new Local { Value = Lookup(ve.Name) };
            }
            else
            {
                frame.Locals[ps[i].Name] = new Local { Value = arg == null ? Value.Zero : Eval(arg) };
            }
        }
        return frame;
    }

    /// <summary>Global name a variable reference points to, or null when it is a plain local.</summary>
    private string ResolveRefName(string name)
    {
        Frame f = CurrentFrame;
        if (f != null && f.Locals.TryGetValue(name, out Local local))
            return local.Ref;
        return name;
    }

    // ---------------- Expressions ----------------

    private string EvalText(Token[] tokens)
    {
        var sb = new StringBuilder();
        AppendTokens(sb, tokens);
        return sb.ToString();
    }

    private void AppendTokens(StringBuilder sb, Token[] tokens)
    {
        foreach (Token t in tokens)
        {
            switch (t)
            {
                case TextToken tt: sb.Append(tt.Text); break;
                case ExprToken et: sb.Append(db.Format(Eval(et.Expr))); break;
                case CondToken ct: AppendTokens(sb, Eval(ct.Cond).Truthy ? ct.Then : ct.Else); break;
                case VaryToken vt:
                {
                    int k = st.Vary.GetValueOrDefault(vt.Key);
                    st.Vary[vt.Key] = k + 1;
                    int n = vt.Items.Length;
                    if (n == 0) break;
                    int idx = vt.Kind switch
                    {
                        "cycle" => k % n,
                        "once" => k < n ? k : -1,
                        "shuffle" => (int)RandomRange(0, n - 1),
                        _ => Math.Min(k, n - 1),
                    };
                    if (idx >= 0) AppendTokens(sb, vt.Items[idx]);
                    break;
                }
            }
        }
    }

    public Value Eval(Expr e)
    {
        switch (e)
        {
            case null: return Value.Zero;
            case LitExpr l: return l.Value;
            case VarExpr v: return Lookup(v.Name);
            case UnExpr u:
            {
                Value a = Eval(u.A);
                if (u.Op == "not") return Value.Bool(!a.Truthy);
                return a.Kind switch
                {
                    ValueKind.Int => Value.Int(unchecked(-a.I)),
                    ValueKind.Float => Value.Float(-a.F),
                    ValueKind.Bool => Value.Int(a.B ? -1 : 0),
                    _ => throw new DialogueError("type error in neg"),
                };
            }
            case BinExpr b:
                if (b.Op == "and") return Value.Bool(Eval(b.A).Truthy && Eval(b.B).Truthy);
                if (b.Op == "or") return Value.Bool(Eval(b.A).Truthy || Eval(b.B).Truthy);
                return BinOp(b.Op, Eval(b.A), Eval(b.B));
            case FnExpr f: return Builtin(f);
            case VisitsExpr vi: return Value.Int(st.Visits.GetValueOrDefault(vi.Node));
            case TurnsSinceExpr ts:
                return Value.Int(st.LastTurn.TryGetValue(ts.Node, out int last) ? st.Turns - last : -1);
            case TurnsExpr: return Value.Int(st.Turns);
            case ChoiceCountExpr cc: return Value.Int(st.ChoiceCounts.GetValueOrDefault(ChoiceKey(cc.Node, cc.Choice)));
            case SignalCountExpr sc: return Value.Int(st.SignalCounts.GetValueOrDefault(sc.Signal));
            case CallExpr call:
            {
                FunctionNode fn = db.Get(call.Function) as FunctionNode ?? throw new DialogueError("unknown function " + call.Function);
                return RunFunction(fn, call.Args);
            }
            case GameCallExpr g:
            {
                Value[] args = g.Args.Select(Eval).ToArray();
                if (functions != null && functions.TryCall(g.Name, args, out Value r)) return r ?? Value.Zero;
                throw new DialogueError("unknown game function " + g.Name);
            }
        }
        throw new DialogueError("unknown expression");
    }

    private Value RunFunction(FunctionNode fn, Expr[] args)
    {
        if (fnFrames.Count >= MaxDepth) throw new DialogueError("call depth exceeded");
        Frame frame = BindFrame(fn.Params, args);
        fnFrames.Add(frame);
        try
        {
            string id = fn.Next;
            int steps = 0;
            while (true)
            {
                if (id == null) return Value.Zero;
                if (++steps > MaxSteps) throw new DialogueError("step limit exceeded");
                DialogueNode n = db.Get(id) ?? throw new DialogueError("unknown node " + id);
                switch (n)
                {
                    case SetNode s: ApplySet(s); id = s.Next; break;
                    case ConditionNode c: id = EvalCondition(c); break;
                    case SwitchNode sw: id = EvalSwitch(sw); break;
                    case ReturnNode r: return r.Value == null ? Value.Zero : Eval(r.Value);
                    default: throw new DialogueError("invalid node in function: " + n.Type);
                }
            }
        }
        finally
        {
            fnFrames.RemoveAt(fnFrames.Count - 1);
        }
    }

    private static Value AsNumber(Value v, string op) => v.Kind switch
    {
        ValueKind.Int or ValueKind.Float => v,
        ValueKind.Bool => Value.Int(v.B ? 1 : 0),
        _ => throw new DialogueError("type error in " + op),
    };

    private Value BinOp(string op, Value a, Value b)
    {
        switch (op)
        {
            case "+":
                if (a.Kind == ValueKind.Str || b.Kind == ValueKind.Str) return Value.Str(db.Format(a) + db.Format(b));
                if (a.Kind == ValueKind.List)
                {
                    if (b.Kind != ValueKind.List) throw new DialogueError("type error in +");
                    return Value.List(a.Items.Concat(b.Items));
                }
                return Arith(op, a, b);
            case "-":
                if (a.Kind == ValueKind.List)
                {
                    if (b.Kind != ValueKind.List) throw new DialogueError("type error in -");
                    return Value.List(a.Items.Where(i => !b.Items.Contains(i)));
                }
                return Arith(op, a, b);
            case "*": case "/": case "%":
                return Arith(op, a, b);
            case "==": return Value.Bool(Equal(a, b));
            case "!=": return Value.Bool(!Equal(a, b));
            case "<": case "<=": case ">": case ">=":
            {
                int? c = Compare(a, b);
                if (c == null) return Value.Bool(false);
                return Value.Bool(op switch { "<" => c < 0, "<=" => c <= 0, ">" => c > 0, _ => c >= 0 });
            }
            case "has": return Value.Bool(Has(a, b, op));
            case "hasnt": return Value.Bool(!Has(a, b, op));
        }
        throw new DialogueError("type error in " + op);
    }

    private static Value Arith(string op, Value a, Value b)
    {
        a = AsNumber(a, op);
        b = AsNumber(b, op);
        if (a.Kind == ValueKind.Int && b.Kind == ValueKind.Int)
        {
            long x = a.I, y = b.I;
            return Value.Int(op switch
            {
                "+" => unchecked(x + y),
                "-" => unchecked(x - y),
                "*" => unchecked(x * y),
                "/" => y == 0 ? 0 : (y == -1 ? unchecked(-x) : x / y),
                "%" => y == 0 || y == -1 ? 0 : x % y,
                _ => throw new DialogueError("type error in " + op),
            });
        }
        double p = a.AsDouble, q = b.AsDouble;
        return Value.Float(op switch
        {
            "+" => p + q,
            "-" => p - q,
            "*" => p * q,
            "/" => p / q,
            "%" => p % q,
            _ => throw new DialogueError("type error in " + op),
        });
    }

    private static bool Equal(Value a, Value b)
    {
        if (a.IsNumber && b.IsNumber)
            return a.Kind == ValueKind.Int && b.Kind == ValueKind.Int ? a.I == b.I : a.AsDouble == b.AsDouble;
        if (a.Kind != b.Kind) return false;
        return a.Kind switch
        {
            ValueKind.Str => string.Equals(a.S, b.S, StringComparison.Ordinal),
            ValueKind.Bool => a.B == b.B,
            ValueKind.Node => string.Equals(a.S, b.S, StringComparison.Ordinal),
            ValueKind.List => a.Items.SetEquals(b.Items),
            _ => false,
        };
    }

    private int? Compare(Value a, Value b)
    {
        if (a.IsNumber && b.IsNumber)
        {
            if (a.Kind == ValueKind.Int && b.Kind == ValueKind.Int) return a.I.CompareTo(b.I);
            double x = a.AsDouble, y = b.AsDouble;
            if (x < y) return -1;
            if (x > y) return 1;
            if (x == y) return 0;
            return null; // NaN
        }
        if (a.Kind == ValueKind.Str && b.Kind == ValueKind.Str)
            return Math.Sign(string.CompareOrdinal(a.S, b.S));
        if (a.Kind == ValueKind.List && b.Kind == ValueKind.List)
            return MaxOrdinal(a).CompareTo(MaxOrdinal(b));
        return null;
    }

    private int MaxOrdinal(Value list) => list.Items.Count == 0 ? 0 : list.Items.Max(db.Ordinal);

    private static bool Has(Value a, Value b, string op)
    {
        if (a.Kind == ValueKind.List && b.Kind == ValueKind.List) return b.Items.All(a.Items.Contains);
        if (a.Kind == ValueKind.Str && b.Kind == ValueKind.Str) return a.S.Contains(b.S, StringComparison.Ordinal);
        throw new DialogueError("type error in " + op);
    }

    private Value Builtin(FnExpr f)
    {
        Value Arg(int i) => i < f.Args.Length ? Eval(f.Args[i]) : Value.Zero;
        Value ListArg(int i)
        {
            Value v = Arg(i);
            if (v.Kind != ValueKind.List) throw new DialogueError("type error in " + f.Name);
            return v;
        }

        switch (f.Name)
        {
            case "count": return Value.Int(ListArg(0).Items.Count);
            case "min":
            {
                var items = db.SortItems(ListArg(0).Items).ToList();
                return Value.List(items.Count == 0 ? items : items.Take(1));
            }
            case "max":
            {
                var items = db.SortItems(ListArg(0).Items).ToList();
                return Value.List(items.Count == 0 ? items : items.Skip(items.Count - 1));
            }
            case "randomItem":
            {
                var items = db.SortItems(ListArg(0).Items).ToList();
                if (items.Count == 0) return Value.List(items);
                return Value.List(new[] { items[(int)RandomRange(0, items.Count - 1)] });
            }
            case "all":
            {
                var lists = ListArg(0).Items.Select(db.ListOf).Where(l => l != null).Distinct();
                return Value.List(lists.SelectMany(l => l.Items.Select(i => l.Name + "." + i)));
            }
            case "int":
            {
                Value v = AsNumber(Arg(0), f.Name);
                return v.Kind == ValueKind.Int ? v : Value.Int(Value.SaturatingToLong(v.F));
            }
            case "float": return Value.Float(AsNumber(Arg(0), f.Name).AsDouble);
            case "floor":
            {
                Value v = AsNumber(Arg(0), f.Name);
                return v.Kind == ValueKind.Int ? v : Value.Int(Value.SaturatingToLong(Math.Floor(v.F)));
            }
            case "ceil":
            {
                Value v = AsNumber(Arg(0), f.Name);
                return v.Kind == ValueKind.Int ? v : Value.Int(Value.SaturatingToLong(Math.Ceiling(v.F)));
            }
            case "abs":
            {
                Value v = AsNumber(Arg(0), f.Name);
                if (v.Kind == ValueKind.Int) return Value.Int(v.I == long.MinValue ? long.MinValue : Math.Abs(v.I));
                return Value.Float(Math.Abs(v.F));
            }
            case "minOf":
            case "maxOf":
            {
                Value a = AsNumber(Arg(0), f.Name), b = AsNumber(Arg(1), f.Name);
                bool min = f.Name == "minOf";
                if (a.Kind == ValueKind.Int && b.Kind == ValueKind.Int)
                    return Value.Int(min ? Math.Min(a.I, b.I) : Math.Max(a.I, b.I));
                double x = a.AsDouble, y = b.AsDouble;
                return Value.Float(min ? (x < y ? x : y) : (x > y ? x : y));
            }
            case "random":
            {
                Value a = AsNumber(Arg(0), f.Name), b = AsNumber(Arg(1), f.Name);
                long lo = a.Kind == ValueKind.Int ? a.I : Value.SaturatingToLong(a.F);
                long hi = b.Kind == ValueKind.Int ? b.I : Value.SaturatingToLong(b.F);
                return Value.Int(RandomRange(lo, hi));
            }
            case "next":
            case "prev":
            {
                var items = db.SortItems(ListArg(0).Items).ToList();
                if (items.Count == 0) return Value.List(items);
                string item = f.Name == "next" ? items[^1] : items[0];
                ListDef def = db.ListOf(item);
                if (def == null) return Value.List(new[] { item });
                int ord = db.Ordinal(item);
                int target = f.Name == "next" ? Math.Min(ord + 1, def.Items.Length) : Math.Max(ord - 1, 1);
                return Value.List(new[] { def.Name + "." + def.Items[target - 1] });
            }
        }
        throw new DialogueError("unknown function " + f.Name);
    }

    // ---------------- RNG (SplitMix64) ----------------

    private ulong NextU64()
    {
        unchecked
        {
            st.Rng += 0x9E3779B97F4A7C15UL;
            ulong z = st.Rng;
            z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9UL;
            z = (z ^ (z >> 27)) * 0x94D049BB133111EBUL;
            return z ^ (z >> 31);
        }
    }

    private long RandomRange(long min, long max)
    {
        if (max < min) return min;
        unchecked
        {
            ulong range = (ulong)(max - min) + 1UL;
            ulong r = NextU64();
            if (range == 0) return (long)r;
            return min + (long)(r % range);
        }
    }
}

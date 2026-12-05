using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;

namespace Intertext.Runtime;

// ---------------- Expressions ----------------

public abstract class Expr
{
    public static Expr Parse(JsonElement e)
    {
        if (e.ValueKind == JsonValueKind.Null) return null;
        if (e.TryGetProperty("lit", out JsonElement x)) return new LitExpr(Value.FromJson(x));
        if (e.TryGetProperty("var", out x)) return new VarExpr(x.GetString());
        if (e.TryGetProperty("un", out x)) return new UnExpr(x.GetString(), Parse(e.GetProperty("a")));
        if (e.TryGetProperty("bin", out x)) return new BinExpr(x.GetString(), Parse(e.GetProperty("a")), Parse(e.GetProperty("b")));
        if (e.TryGetProperty("fn", out x)) return new FnExpr(x.GetString(), ParseList(e, "args"));
        if (e.TryGetProperty("visits", out x)) return new VisitsExpr(x.GetString());
        if (e.TryGetProperty("turnsSince", out x)) return new TurnsSinceExpr(x.GetString());
        if (e.TryGetProperty("turns", out _)) return new TurnsExpr();
        if (e.TryGetProperty("choiceCount", out x))
            return new ChoiceCountExpr(x.GetProperty("node").GetString(), x.GetProperty("choice").GetString());
        if (e.TryGetProperty("call", out x)) return new CallExpr(x.GetString(), ParseList(e, "args"));
        if (e.TryGetProperty("gcall", out x)) return new GameCallExpr(x.GetString(), ParseList(e, "args"));
        if (e.TryGetProperty("signalCount", out x)) return new SignalCountExpr(x.GetString());
        throw new FormatException("unknown expression");
    }

    public static Expr[] ParseList(JsonElement owner, string name) =>
        owner.TryGetProperty(name, out JsonElement arr) && arr.ValueKind == JsonValueKind.Array
            ? arr.EnumerateArray().Select(Parse).ToArray()
            : Array.Empty<Expr>();
}

public sealed class LitExpr(Value value) : Expr { public readonly Value Value = value; }
public sealed class VarExpr(string name) : Expr { public readonly string Name = name; }
public sealed class UnExpr(string op, Expr a) : Expr { public readonly string Op = op; public readonly Expr A = a; }
public sealed class BinExpr(string op, Expr a, Expr b) : Expr { public readonly string Op = op; public readonly Expr A = a; public readonly Expr B = b; }
public sealed class FnExpr(string name, Expr[] args) : Expr { public readonly string Name = name; public readonly Expr[] Args = args; }
public sealed class VisitsExpr(string node) : Expr { public readonly string Node = node; }
public sealed class TurnsSinceExpr(string node) : Expr { public readonly string Node = node; }
public sealed class TurnsExpr : Expr { }
public sealed class ChoiceCountExpr(string node, string choice) : Expr { public readonly string Node = node; public readonly string Choice = choice; }
public sealed class CallExpr(string function, Expr[] args) : Expr { public readonly string Function = function; public readonly Expr[] Args = args; }
public sealed class GameCallExpr(string name, Expr[] args) : Expr { public readonly string Name = name; public readonly Expr[] Args = args; }
/// <summary>How many times the game sent a signal (<see cref="DialogueRunner.Signal"/>).</summary>
public sealed class SignalCountExpr(string signal) : Expr { public readonly string Signal = signal; }

// ---------------- Text tokens ----------------

public abstract class Token
{
    public static Token Parse(JsonElement e)
    {
        string t = e.GetProperty("t").GetString();
        return t switch
        {
            "text" => new TextToken(e.GetProperty("v").GetString()),
            "expr" => new ExprToken(Expr.Parse(e.GetProperty("e"))),
            "cond" => new CondToken(Expr.Parse(e.GetProperty("c")), ParseList(e, "then"), ParseList(e, "else")),
            "vary" => new VaryToken(e.GetProperty("kind").GetString(), e.GetProperty("key").GetString(),
                e.GetProperty("items").EnumerateArray().Select(ParseTokens).ToArray()),
            _ => throw new FormatException("unknown token " + t),
        };
    }

    public static Token[] ParseTokens(JsonElement arr) =>
        arr.ValueKind == JsonValueKind.Array ? arr.EnumerateArray().Select(Parse).ToArray() : Array.Empty<Token>();

    public static Token[] ParseList(JsonElement owner, string name) =>
        owner.TryGetProperty(name, out JsonElement arr) ? ParseTokens(arr) : Array.Empty<Token>();
}

public sealed class TextToken(string text) : Token { public readonly string Text = text; }
public sealed class ExprToken(Expr expr) : Token { public readonly Expr Expr = expr; }
public sealed class CondToken(Expr cond, Token[] then, Token[] @else) : Token { public readonly Expr Cond = cond; public readonly Token[] Then = then; public readonly Token[] Else = @else; }
public sealed class VaryToken(string kind, string key, Token[][] items) : Token { public readonly string Kind = kind; public readonly string Key = key; public readonly Token[][] Items = items; }

// ---------------- Nodes ----------------

public sealed record Param(string Name, bool Ref);

public enum SpeakerKind { None, Char, Var }

public sealed record Speaker(SpeakerKind Kind, string Value)
{
    public static readonly Speaker None = new(SpeakerKind.None, null);
}

public sealed class Line
{
    public Speaker Speaker = Speaker.None;
    public Token[] Text = Array.Empty<Token>();
    public Tag[] Tags = Array.Empty<Tag>();
    public bool Glue;
}

public sealed class Choice
{
    public string Id;
    public Token[] Shown = Array.Empty<Token>();
    public Token[] After = Array.Empty<Token>();
    public bool Sticky;
    public Expr Cond;
    public bool Fallback;
    /// <summary>Node id, "@back" or null.</summary>
    public string To;
}

public sealed record SetOp(string Target, string Op, Expr Value);
public sealed record Branch(Expr Cond, string To);
public sealed record Case(Expr Match, string To);

public abstract class DialogueNode
{
    public string Id;
    public string Name;
    public abstract string Type { get; }

    public static DialogueNode Parse(JsonElement e)
    {
        string type = e.GetProperty("type").GetString();
        DialogueNode n = type switch
        {
            "block" => new BlockNode
            {
                Lines = Arr(e, "lines").Select(ParseLine).ToArray(),
                Choices = Arr(e, "choices").Select(ParseChoice).ToArray(),
                Includes = Arr(e, "includes").Select(x => x.GetString()).ToArray(),
                Next = Str(e, "next"),
                Params = ParseParams(e),
            },
            "set" => new SetNode
            {
                Ops = Arr(e, "ops").Select(o => new SetOp(o.GetProperty("target").GetString(), o.GetProperty("op").GetString(), Expr.Parse(o.GetProperty("value")))).ToArray(),
                Next = Str(e, "next"),
            },
            "condition" => new ConditionNode
            {
                Branches = Arr(e, "branches").Select(b => new Branch(Expr.Parse(b.GetProperty("cond")), Str(b, "to"))).ToArray(),
                Else = Str(e, "else"),
            },
            "switch" => new SwitchNode
            {
                Value = Expr.Parse(e.GetProperty("value")),
                Cases = Arr(e, "cases").Select(c => new Case(Expr.Parse(c.GetProperty("match")), Str(c, "to"))).ToArray(),
                Default = Str(e, "default"),
            },
            "call" => new CallNode { Target = Str(e, "target"), Args = Expr.ParseList(e, "args"), Next = Str(e, "next") },
            "return" => new ReturnNode { Value = e.TryGetProperty("value", out JsonElement v) ? Expr.Parse(v) : null },
            "jumpVar" => new JumpVarNode { Var = Str(e, "var") },
            "end" => new EndNode(),
            "function" => new FunctionNode { Params = ParseParams(e), Next = Str(e, "next") },
            "event" => new EventNode
            {
                Commands = Arr(e, "commands").Select(c => new Command(
                    Str(c, "name") ?? "",
                    Expr.ParseList(c, "args"),
                    c.TryGetProperty("wait", out JsonElement w) && w.ValueKind == JsonValueKind.True)).ToArray(),
                Next = Str(e, "next"),
            },
            "random" => new RandomNode
            {
                Branches = Arr(e, "branches").Select(b => new RandomBranch(Expr.Parse(b.GetProperty("weight")), Str(b, "to"))).ToArray(),
                NoRepeat = e.TryGetProperty("noRepeat", out JsonElement nr) && nr.ValueKind == JsonValueKind.True,
            },
            "waitSignal" => new WaitSignalNode
            {
                Signal = Str(e, "signal") ?? "",
                Timeout = e.TryGetProperty("timeout", out JsonElement to) && to.ValueKind == JsonValueKind.Number ? to.GetDouble() : null,
                Next = Str(e, "next"),
                TimeoutNext = Str(e, "timeoutNext"),
            },
            _ => throw new FormatException("unknown node type " + type),
        };
        n.Id = e.GetProperty("id").GetString();
        n.Name = Str(e, "name") ?? n.Id;
        return n;
    }

    private static IEnumerable<JsonElement> Arr(JsonElement e, string name) =>
        e.TryGetProperty(name, out JsonElement a) && a.ValueKind == JsonValueKind.Array ? a.EnumerateArray() : Enumerable.Empty<JsonElement>();

    internal static string Str(JsonElement e, string name) =>
        e.TryGetProperty(name, out JsonElement s) && s.ValueKind == JsonValueKind.String ? s.GetString() : null;

    private static Param[] ParseParams(JsonElement e) =>
        Arr(e, "params").Select(p => new Param(p.GetProperty("name").GetString(), p.TryGetProperty("ref", out JsonElement r) && r.GetBoolean())).ToArray();

    private static Line ParseLine(JsonElement e)
    {
        var line = new Line();
        if (e.TryGetProperty("speaker", out JsonElement sp))
        {
            string kind = sp.GetProperty("kind").GetString();
            line.Speaker = kind switch
            {
                "char" => new Speaker(SpeakerKind.Char, sp.GetProperty("id").GetString()),
                "var" => new Speaker(SpeakerKind.Var, sp.GetProperty("name").GetString()),
                _ => Speaker.None,
            };
        }
        line.Text = Token.ParseList(e, "text");
        line.Tags = Arr(e, "tags").Select(t => new Tag(t.GetProperty("key").GetString(), Str(t, "value") ?? "")).ToArray();
        line.Glue = e.TryGetProperty("glue", out JsonElement g) && g.GetBoolean();
        return line;
    }

    private static Choice ParseChoice(JsonElement e) => new()
    {
        Id = e.GetProperty("id").GetString(),
        Shown = Token.ParseList(e, "shown"),
        After = Token.ParseList(e, "after"),
        Sticky = e.TryGetProperty("sticky", out JsonElement s) && s.GetBoolean(),
        Cond = e.TryGetProperty("cond", out JsonElement c) ? Expr.Parse(c) : null,
        Fallback = e.TryGetProperty("fallback", out JsonElement f) && f.GetBoolean(),
        To = Str(e, "to"),
    };
}

public sealed class BlockNode : DialogueNode
{
    public override string Type => "block";
    public Line[] Lines = Array.Empty<Line>();
    public Choice[] Choices = Array.Empty<Choice>();
    public string[] Includes = Array.Empty<string>();
    public string Next;
    public Param[] Params = Array.Empty<Param>();
}

public sealed class SetNode : DialogueNode { public override string Type => "set"; public SetOp[] Ops = Array.Empty<SetOp>(); public string Next; }
public sealed class ConditionNode : DialogueNode { public override string Type => "condition"; public Branch[] Branches = Array.Empty<Branch>(); public string Else; }
public sealed class SwitchNode : DialogueNode { public override string Type => "switch"; public Expr Value; public Case[] Cases = Array.Empty<Case>(); public string Default; }
public sealed class CallNode : DialogueNode { public override string Type => "call"; public string Target; public Expr[] Args = Array.Empty<Expr>(); public string Next; }
public sealed class ReturnNode : DialogueNode { public override string Type => "return"; public Expr Value; }
public sealed class JumpVarNode : DialogueNode { public override string Type => "jumpVar"; public string Var; }
public sealed class EndNode : DialogueNode { public override string Type => "end"; }
public sealed class FunctionNode : DialogueNode { public override string Type => "function"; public Param[] Params = Array.Empty<Param>(); public string Next; }

/// <summary>One command of a game event node: the game runs Name(Args); Wait pauses the dialogue until Resume().</summary>
public sealed record Command(string Name, Expr[] Args, bool Wait);

/// <summary>Game event node: commands the game runs, in order (cutscenes, sounds…).</summary>
public sealed class EventNode : DialogueNode { public override string Type => "event"; public Command[] Commands = Array.Empty<Command>(); public string Next; }

public sealed record RandomBranch(Expr Weight, string To);

/// <summary>Weighted random branch (story RNG). With NoRepeat the last pick is skipped while another branch can win.</summary>
public sealed class RandomNode : DialogueNode { public override string Type => "random"; public RandomBranch[] Branches = Array.Empty<RandomBranch>(); public bool NoRepeat; }

/// <summary>Pauses until the game sends <see cref="Signal"/>; the host counts <see cref="Timeout"/> seconds and calls Timeout().</summary>
public sealed class WaitSignalNode : DialogueNode
{
    public override string Type => "waitSignal";
    public string Signal = "";
    public double? Timeout;
    public string Next;
    public string TimeoutNext;
}

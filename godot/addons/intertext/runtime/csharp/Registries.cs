using System;
using System.Collections.Generic;
using System.Linq;
using System.Reflection;
using System.Threading.Tasks;
using Godot;

namespace Intertext.Runtime;

/// <summary>The game's <see cref="DialogueFunctionAttribute"/> methods, found by reflection.</summary>
public sealed class DialogueFunctionRegistry : IGameFunctions
{
    private readonly Dictionary<string, MethodInfo> _methods = Find<DialogueFunctionAttribute>(a => a.Name);

    public IEnumerable<string> Names => _methods.Keys;

    public bool TryCall(string name, Value[] args, out Value result)
    {
        result = null;
        if (!_methods.TryGetValue(name, out MethodInfo m))
            return false;
        object ret = m.Invoke(null, ConvertArgs(m, args));
        result = ToValue(ret);
        return true;
    }

    internal static Dictionary<string, MethodInfo> Find<TAttr>(Func<TAttr, string> nameOf) where TAttr : Attribute
    {
        var found = new Dictionary<string, MethodInfo>(StringComparer.Ordinal);
        foreach (Assembly assembly in AppDomain.CurrentDomain.GetAssemblies())
        {
            Type[] types;
            try { types = assembly.GetTypes(); }
            catch (ReflectionTypeLoadException e) { types = e.Types.Where(t => t != null).ToArray(); }
            foreach (Type t in types)
            {
                foreach (MethodInfo m in t.GetMethods(BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static))
                {
                    var attr = m.GetCustomAttribute<TAttr>();
                    if (attr == null)
                        continue;
                    string name = nameOf(attr) ?? m.Name;
                    if (!found.TryAdd(name, m))
                        GD.PushWarning($"Intertext: \"{name}\" is declared twice; {m.DeclaringType?.Name}.{m.Name} is ignored.");
                }
            }
        }
        return found;
    }

    internal static object[] ConvertArgs(MethodInfo m, Value[] args) =>
        m.GetParameters().Select((p, i) => Convert(i < args.Length ? args[i] : Value.Zero, p.ParameterType)).ToArray();

    internal static object Convert(Value v, Type t)
    {
        if (t == typeof(Value)) return v;
        if (t.IsEnum) return v.Kind == ValueKind.Str && Enum.TryParse(t, v.S, true, out object e) ? e : Activator.CreateInstance(t);
        if (t == typeof(long)) return v.Kind == ValueKind.Float ? Value.SaturatingToLong(v.F) : v.Kind == ValueKind.Int ? v.I : v.Truthy ? 1L : 0L;
        if (t == typeof(int)) return (int)(v.Kind == ValueKind.Float ? Value.SaturatingToLong(v.F) : v.Kind == ValueKind.Int ? v.I : v.Truthy ? 1 : 0);
        if (t == typeof(double)) return v.IsNumber ? v.AsDouble : 0.0;
        if (t == typeof(float)) return (float)(v.IsNumber ? v.AsDouble : 0.0);
        if (t == typeof(bool)) return v.Truthy;
        if (t == typeof(string)) return v.Kind is ValueKind.Str or ValueKind.Node ? v.S : "";
        return null;
    }

    private static Value ToValue(object o) => o switch
    {
        null => Value.Zero,
        Value v => v,
        long l => Value.Int(l),
        int i => Value.Int(i),
        short s => Value.Int(s),
        double d => Value.Float(d),
        float f => Value.Float(f),
        bool b => Value.Bool(b),
        string s => Value.Str(s),
        _ => Value.Str(o.ToString()),
    };
}

/// <summary>The game's <see cref="DialogueEventAttribute"/> methods, found by reflection.</summary>
public sealed class DialogueEventRegistry
{
    private readonly Dictionary<string, MethodInfo> _methods = DialogueFunctionRegistry.Find<DialogueEventAttribute>(a => a.Name);

    public IEnumerable<string> Names => _methods.Keys;

    /// <summary>Runs a command; the task completes when the game is done with it.</summary>
    public Task Run(string name, Value[] args)
    {
        if (!_methods.TryGetValue(name, out MethodInfo m))
        {
            GD.PushWarning($"Intertext: no C# method for game event \"{name}\" (mark one with [DialogueEvent(\"{name}\")]).");
            return Task.CompletedTask;
        }
        try
        {
            return m.Invoke(null, DialogueFunctionRegistry.ConvertArgs(m, args)) as Task ?? Task.CompletedTask;
        }
        catch (TargetInvocationException e)
        {
            GD.PushError($"Intertext: game event \"{name}\" failed: {e.InnerException?.Message ?? e.Message}");
            return Task.CompletedTask;
        }
    }
}

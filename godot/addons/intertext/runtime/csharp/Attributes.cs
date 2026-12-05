using System;

namespace Intertext.Runtime;

/// <summary>A static method the story can call in expressions (Intertext finds it and lists it).</summary>
[AttributeUsage(AttributeTargets.Method)]
public sealed class DialogueFunctionAttribute(string name = null) : Attribute
{
    public string Name { get; } = name;
}

/// <summary>A static method the story can run from a Game event node (sounds, cutscenes, waits…).
/// Methods returning a <c>Task</c> wait by default; <see cref="Wait"/> overrides that.</summary>
[AttributeUsage(AttributeTargets.Method)]
public sealed class DialogueEventAttribute(string name = null) : Attribute
{
    public string Name { get; } = name;
    /// <summary>Whether the dialogue waits until the command is done.</summary>
    public bool Wait { get; set; }
}

/// <summary>A game event parameter that is a file: Intertext offers the files in <see cref="Folder"/>.</summary>
[AttributeUsage(AttributeTargets.Parameter)]
public sealed class DialogueAssetAttribute(string folder, string pattern = "*") : Attribute
{
    public string Folder { get; } = folder;
    public string Pattern { get; } = pattern;
}

/// <summary>A <c>const string</c> signal name the game can send to the story (<see cref="DialogueSystem.SendSignal"/>).</summary>
[AttributeUsage(AttributeTargets.Field)]
public sealed class DialogueSignalAttribute : Attribute { }

/// <summary>A list of names a story variable can take; Intertext offers them as a picker.</summary>
[AttributeUsage(AttributeTargets.Field)]
public sealed class DialogueChoicesAttribute(string variable) : Attribute
{
    public string Variable { get; } = variable;
}

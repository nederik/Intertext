# Intertext addon for Godot

Write branching dialogue in the Intertext editor and play it in your game. Godot 4.4 or later, GDScript or C#,
Windows and Linux.

1. Enable the plugin in **Project → Project Settings → Plugins**. This adds the `Dialogue` autoload (C# for
   projects with a `.csproj`, GDScript otherwise).
2. Open the **Intertext** tab (next to 2D, 3D, Script and AssetLib).
3. The first time, press **Download the Intertext app**. The addon fetches the app for your system from its
   GitHub release (https://github.com/nederik/Intertext/releases), checks it against the release's SHA-256 list
   and keeps it in Godot's editor data folder, not in your project. It also finds an app you installed yourself,
   or one in `bin/` (the addon zip from the Releases page has it there). You can choose another one in Editor
   Settings: `intertext/app_path`.

On Windows the editor appears inside the tab; **Use its own window** (or Editor Settings:
`intertext/show_inside_editor`) makes it a separate window. On Linux it opens as its own window; it needs
WebKitGTK (`sudo apt install libwebkit2gtk-4.1-0`).

Then, in a game script:

```gdscript
Dialogue.start("my_scene")
var ev := Dialogue.next_event()   # "line", "choices", "game", "wait_signal" or "end"
```

Mark game code with `## @dialogue_function`, `## @dialogue_event`, `## @dialogue_signal` and
`## @dialogue_choices` tags (GDScript) or the matching attributes in `Intertext.Runtime` (C#). Everything else:
https://github.com/nederik/Intertext (MIT license).

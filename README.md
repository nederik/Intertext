![Intertext: visual branching dialogue for Godot](docs/images/banner.png)

# Intertext

**A visual editor for branching dialogue in Godot games.**

Write your story on one large canvas that lays itself out, test any branch right away, and press Ctrl+S to send it
to your Godot project, where the Intertext addon plays it in GDScript or C#. I use Intertext for writing my own crpg game.

![The Intertext editor: a dialogue block selected on the canvas, its lines and choices in the Inspector](docs/images/editor.png)

- **No scripting language to learn.** Lines, choices, conditions and variables are built with buttons and lists.
  Variables, characters and your game's functions are picked from lists, so their names can't be mistyped.
- **What you test is what the game plays.** The editor's playtest and the game's runtime follow the same rules,
  checked by a shared set of test cases.
- **Mistakes never reach the game.** Every save checks the whole story first; problems are listed and the
  nodes in question turn red.
- **Big stories stay readable.** The layout is automatic, and you can zoom from single lines out to the whole
  story map.
- **Works with your game code.** Functions, events and signals you mark in GDScript or C# show up in the editor,
  ready to use.

## Get started

Intertext works on Windows and Linux (Ubuntu 22.04 or newer) with Godot 4.4 or later. Everything is on the
[Releases page](https://github.com/nederik/Intertext/releases).

### In Godot: the addon

**From the Asset Store** (Godot 4.7 or later): open the **Asset Store** tab in the editor, search for
*Intertext*, and install it. Or download `Intertext-<version>-godot-addon.zip` from the Releases page and unzip it
into your project, so that you have `res://addons/intertext/`.

1. Enable it in **Project → Project Settings → Plugins**. This adds the `Dialogue` autoload that plays the story
   (GDScript, or C# if your project has a `.csproj`).
2. Open the **Intertext** tab at the top of the editor, next to 2D, 3D, Script and AssetLib.
3. The first time, the tab offers **Download the Intertext app**. It fetches the app for your system from this
   addon's release on GitHub, checks it against the release's published checksums, and keeps it in Godot's editor
   data folder (not in your project). If you installed the app yourself, the tab finds it, and the zip from the
   Releases page already has it inside.

On Windows the editor then appears right inside the tab, just as Godot shows a running game in its Game tab.
If you'd rather have it as a separate window, press **Use its own window**, or turn off
**Show Intertext inside this tab** (also in Editor Settings, *intertext/show_inside_editor*). On Linux it always
opens in its own window.

### On its own: the app

- **Windows:** the installer (`Intertext-<version>-windows-setup.exe`) or the portable zip. The app isn't signed
  yet, so Windows may show a SmartScreen warning the first time: choose **More info → Run anyway**.
- **Ubuntu and Debian:** `sudo apt install ./Intertext-<version>-linux-amd64.deb`. This also installs WebKitGTK,
  which the app needs; with the plain `linux-x86_64.zip`, install it with
  `sudo apt install libwebkit2gtk-4.1-0`.

Start Intertext and choose your Godot project's folder. Your game still needs the addon to play the dialogue.

### Try the demo

`Intertext-<version>-demo.zip` is a small Godot project with an original story, *Lighthouse in a storm*: a
lighthouse keeper, a stranded courier, and a lamp that goes out at the worst moment. Open it in Godot and press
**Play**, or open the **Intertext** tab to see how it's built. It uses most of what Intertext can do, from dice
checks to a scene the game starts with a signal.

## Writing a story

![The demo story on the canvas: dialogue blocks, conditions, random branches and game events, with notes beside them](docs/images/story-map.png)

A story is a graph of nodes. **Dialogue** blocks hold lines and the player's choices; other nodes set variables,
branch on conditions, pick at random, call a character's conversation and come back, wait for a signal from the
game, or run a game event such as a sound or a cutscene.

- Right-click the empty canvas to start a scene, a character conversation or a story function.
- Select a node to edit it in the Inspector on the right; that's also where you say what comes next.
- Text can show variable values, change on each visit, or depend on a condition, all added with buttons.
- Lists (like an inventory), visit counts, once-only choices and RPG-style skill checks with dice are built in.

## Testing as you write

![The playtest under the canvas: the conversation so far, the next choices, and the story's variables](docs/images/playtest.png)

Press **▶ Play** to play from the start, or from any node. The canvas follows along. You can step back, change
variables on the fly, give game functions stand-in values, and pretend the game sent a signal. Breakpoints (F9)
pause the playtest at a node. While your game runs from Godot, the **Game** panel shows where its dialogue is,
live.

## Playing the dialogue in your game

The addon's `Dialogue` autoload loads what Intertext exported and hands you one event at a time:

```gdscript
func _ready() -> void:
	Dialogue.event_finished.connect(_advance)  # a game event the dialogue waited for is done
	Dialogue.wait_finished.connect(_advance)   # the awaited signal arrived, or its time ran out
	Dialogue.start("storm")                    # a scene by name
	_advance()

func _advance() -> void:
	while true:
		var ev := Dialogue.next_event()
		match ev["type"]:
			"line":
				show_line(Dialogue.speaker_name(ev["speaker"]), ev["text"])
			"choices":
				show_choices(ev["options"])  # then call Dialogue.choose(index)
				return
			"game", "wait_signal":
				return                       # the signals above say when to go on
			"end":
				close_dialogue_box()
				return
```

Story variables are available to your code through a generated class, for example
`DialogueVars.Story.trust()` and `DialogueVars.Story.set_trust(3)`. `Dialogue.save_game()` and `load_game()`
store variables, visit counts and a conversation in progress.

In C#, the same autoload is `Intertext.Runtime.DialogueSystem`: `Start()`, `Continue()`, `Choose()`,
`SendSignal()`, `SaveGame()` and `LoadGame()`, with `DialogueVars.Story.Trust` for variables.

## Connecting your game code

Mark what the story may use, and Intertext lists it in the editor. In GDScript, put a tag in a `##` comment right
above the declaration:

```gdscript
## @dialogue_function roll_2d6
static func roll_2d6() -> int:              # usable in conditions and calculations
	return randi_range(1, 6) + randi_range(1, 6)

## @dialogue_event play_sound
static func play_sound(sound: Sound) -> void:   # run by a Game event node; enums become a list of choices
	...

## @dialogue_event wait_seconds wait
static func wait_seconds(seconds: float) -> void:   # "wait": the dialogue waits until it returns
	await Engine.get_main_loop().create_timer(seconds).timeout

## @dialogue_signal
const LAMP_RELIT := "lamp_relit"            # send it with Dialogue.send_signal(LAMP_RELIT)
```

`## @dialogue_asset <parameter> <folder> <pattern>` lets the writer pick a file (a sound, say), and
`## @dialogue_choices <variable>` above a list of strings offers those values for a story variable.

In C#, use the attributes from `Intertext.Runtime`: `[DialogueFunction]`, `[DialogueEvent]` (with `Wait = true`
for commands to wait for), `[DialogueAsset]`, `[DialogueSignal]` and `[DialogueChoices]`.

## Where things go in your project

| | |
|---|---|
| `narrative/story.intertext` | The story itself, as you edit it |
| `dialogues/` | What the game plays, written on every save |
| `scripts/dialogue/generated/` | `dialogue_vars.gd` or `DialogueVars.cs` |
| `data/characters/<id>.tres` | Characters, created and edited from Intertext's Characters panel |
| `addons/intertext/` | The addon: the runtime, the editor tab and the app |

If the project folder is a git repository of its own, each save also commits and pushes these files with a short
summary of what changed.

## Writing with an AI assistant

Intertext also works as an MCP server (`intertext.exe --mcp`), so Claude or another MCP client can read, write,
playtest and check the story using the same rules as the editor. Changes appear on the canvas as they're made,
and each one can be undone with Ctrl+Z. Setup and details: [docs/llm-guide.md](docs/llm-guide.md).

## Building from source

You need Node.js, Rust, the Visual Studio C++ Build Tools (on Windows) and the WebAssembly tools:
`rustup target add wasm32-unknown-unknown` and `cargo install wasm-bindgen-cli --version 0.2.130`.

```
npm install
npm run app:dev       # run with live reload
npm run app:build     # target/release/intertext.exe
npm test              # the Rust tests
```

On Windows, `Intertext Start.bat` builds the app the first time and starts it. The story rules live in Rust
(`core/`) and run in the window as WebAssembly; the interface is React with a PixiJS canvas (`src/`); the desktop
shell is Tauri (`src-tauri/`); the addon and the demo are in `godot/`. The format the game reads is described in
[docs/runtime-format.md](docs/runtime-format.md).

The C# and GDScript runtimes are tested against the same cases as the editor:
`dotnet run --project tests/csharp-conformance`, and in Godot,
`godot --headless --path godot --script res://tests/conformance.gd`.

## License

[MIT](LICENSE)

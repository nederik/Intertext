# Demo: Lighthouse in a storm

A small Godot project (4.4 or later) with an original demo story, and the home of the Intertext addon
(`addons/intertext`). Open it in Godot and press **Play** to play the story in a plain dialogue box; open the
**Intertext** tab (next to 2D, 3D, Script and AssetLib) to edit the story right inside Godot.

The story: at midnight, during a storm, lighthouse keeper Edda hears someone pounding on the door. It is Rook,
a courier caught by the sea. Then the great lamp goes out.

| What | Where |
|---|---|
| Story (source) | `narrative/story.intertext` (rebuilt by `tools/demo/build-demo.mjs` in the repository root) |
| Dialogue the game plays | `dialogues/*.json`, written by Intertext when the story is saved |
| Characters | `data/characters/edda.tres`, `rook.tres` |
| Game function `roll_2d6`, game events `play_sound` and `wait_seconds`, signals `lamp_relit` and `storm_eased` | `scripts/story_api.gd` |
| Typed variables for game code | `scripts/dialogue/generated/dialogue_vars.gd` |
| The dialogue box | `demo/demo.gd` |
| Tests | `tests/` (not part of the addon) |

Things to try:

- Look through the window first: a **skill check** (Perception against Medium). Its result changes what you
  can ask Rook later.
- Pretend nobody is home: a **Random** node picks what happens.
- Climb to the lamp: a game event that **waits** (`wait_seconds`), then a **Wait for signal** node: press the
  button that sends `lamp_relit`, or let the 20 seconds run out.
- At the end, send `storm_eased`: it starts the **After the storm** scene.
- In Intertext, set a breakpoint (F9) on a node and play there to step through it.

Saving (Ctrl+S) in Intertext rewrites `dialogues/` and `dialogue_vars.gd`; a game running from the Godot editor
picks the change up at once. Because this folder is inside the Intertext repository, nothing is committed.

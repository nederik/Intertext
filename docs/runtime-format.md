# Intertext runtime format (schema 1)

This is the contract between Intertext (writer + Rust playtest runtime) and the runtime in the game.
Every runtime MUST produce identical transcripts for every case in `conformance/`. The runtimes: Rust
(`core/src/runner.rs`, the editor's playtest), GDScript (`godot/addons/intertext/runtime/runner.gd`) and C#
(`godot/addons/intertext/runtime/csharp/Core/`).

## Files written to `res://dialogues/`

| File | Content |
|---|---|
| `manifest.json` | `{ generator, schema, start, variables, lists, gameFunctions, gameEvents, signals, triggers, files }` |
| `main.json`, `characters/<id>.json`, `functions.json` | `{ generator, schema, nodes: [...] }` |

Every file has `"generator": "Intertext"` and `"schema": 1`. A loader must reject other schema numbers.

A **bundle** (used by tests and the playtest) is `{ "manifest": {...}, "nodes": [...] }` — all node files merged.

### manifest
```json
{
  "generator": "Intertext", "schema": 1,
  "start": "n_start" ,
  "variables": [ { "name": "trust", "value": {"int": 0}, "const": false },
                 { "name": "haggles", "value": {"int": 0}, "scene": "n_shop" } ],
  "lists": [ { "name": "inventory", "items": ["key","lantern","map","ticket"], "initial": ["map","ticket"] } ],
  "gameFunctions": [ { "name": "roll_2d6", "params": [], "returns": "int",
                     "script": "res://scripts/story_api.gd", "method": "roll_2d6" } ],
  "gameEvents": [ { "name": "play_sound", "params": [ { "name": "sound", "type": "str", "enum": "Sound" } ], "wait": false,
                  "script": "res://scripts/story_api.gd", "method": "play_sound" } ],
  "signals": ["door_opened", "item_picked"],
  "triggers": [ { "signal": "door_opened", "node": "n_door_scene" } ],
  "files": ["main.json", "characters/rook.json", "functions.json"]
}
```
`start` may be `null`.

- **Scene-local variables** have `"scene": <root node id>` (a dialogue scene or a character conversation entry).
  They are not globals: the runner keeps them in its own state (`sceneVars`), never in the variable store, and
  they go back to their start value when that root is started: by `Start(id)` with exactly that root id, or by a
  `call` node whose target is that root (after its args are evaluated). Plain arrows back to the root do not reset
  them. Lookup order: locals, constants,
  scene-local variables, globals. Assigning one writes `sceneVars`.
- **gameFunctions** / **gameEvents**: `script` and `method` are only present for GDScript game code: the static
  method the GDScript runtime calls. C# runtimes find their methods by attribute instead. An event parameter with
  `enum` is an enum of that script; the story passes the member name and the GDScript runtime turns it into the
  enum's value.
- **signals**: signal names the game can send (`## @dialogue_signal` in GDScript, `[DialogueSignal]` in C#). **triggers**: scenes the host starts when
  a signal arrives (from a scene block's editor field `trigger`). The runtime only exposes both; the host decides
  when to start a triggered scene (for example: immediately when no dialogue runs, otherwise queued without duplicates).

## Values
Tagged JSON objects:

| JSON | Meaning |
|---|---|
| `{"int": 5}` | 64-bit signed integer |
| `{"float": 0.5}` | IEEE double |
| `{"bool": true}` | boolean |
| `{"str": "x"}` | string |
| `{"node": "n_id"}` | node reference (`null` id = empty) |
| `{"list": ["inventory.map"]}` | list value: set of qualified items `<list>.<item>` |

### Printing values into text
- int: decimal (`-3`).
- float: shortest round-trip representation, invariant culture (`0.75`, `1`, `0.30000000000000004`).
- bool: `true` / `false` (lowercase).
- string: as is.
- node: the node's `name` (empty string when null).
- list: item names (without list prefix) sorted by (list declaration order, item ordinal), joined with `, `.

### Truthiness
bool → itself; int/float → `!= 0`; string → non-empty; list → non-empty; node → not null.

## Expressions (AST)
```
{"lit": Value}
{"var": "name"}                       local first, then global
{"un": "not"|"neg", "a": E}
{"bin": op, "a": E, "b": E}
{"fn": name, "args": [E...]}          built-ins, see below
{"visits": "n_id"}                    times node was entered
{"turnsSince": "n_id"}                turns since last entry, -1 if never
{"turns": true}                       number of choices made so far
{"choiceCount": {"node": "n_id", "choice": "c_id"}}
{"call": "n_function_id", "args": [E...]}   visual function
{"gcall": "roll_2d6", "args": [E...]}         game (C#) function
{"signalCount": "door_opened"}        int: how many times the game sent that signal (0 if never)
```

### Binary operators
- Arithmetic `+ - * / %`: int∘int → int (division and remainder truncate toward zero, like C#/Rust); any float → float.
  Division or remainder by integer zero → value `{"int":0}` (no error).
  `+` with any string operand → string concatenation of printed values.
  `+` / `-` with list left operand → union / difference (right may be list).
- Comparison `== != < <= > >=`: numbers compare numerically across int/float; strings compare ordinal;
  `==`/`!=` on lists compare as sets, on nodes by id, on bools by value. Mismatched types: `==` false, `!=` true, ordering false.
  List ordering (`< <= > >=`) compares the highest item ordinal of each side (ordinal = 1-based index in its list, empty list = 0).
- Arithmetic on bools treats them as int 0/1. Any other non-number operand → error `type error in <op>`.
- Logic `and`, `or`: short-circuit, result is bool.
- `has` / `hasnt`: list ⊇ list (right side all items) / negation; string contains substring.

### Built-ins (`fn`)
| name | args | result |
|---|---|---|
| `count` | list | int |
| `min`, `max` | list | list with the lowest/highest item (empty if empty) |
| `randomItem` | list | list with one random item (uses RNG) |
| `all` | list | every item of every list that appears in the argument |
| `int`, `float` | number | conversion (int truncates toward zero) |
| `floor`, `ceil` | number | int |
| `abs` | number | same type |
| `minOf`, `maxOf` | number, number | number |
| `random` | int min, int max | int in [min, max] inclusive (uses RNG) |
| `next`, `prev` | list (single item) | the next/previous item in the same list (clamped at ends) |

## Text tokens
```
{"t": "text", "v": "..."}
{"t": "expr", "e": E}                                  prints the value
{"t": "cond", "c": E, "then": [tok], "else": [tok]}
{"t": "vary", "kind": "sequence"|"cycle"|"once"|"shuffle", "key": "v_id", "items": [[tok], ...]}
```
Variation counter `k` is per `key`, starts at 0 and is incremented every time the token is evaluated.
- sequence: item `min(k, n-1)`
- cycle: item `k mod n`
- once: item `k` if `k < n`, otherwise nothing
- shuffle: item `random(0, n-1)` (RNG)

A line's final text is the concatenation of its tokens, then trimmed of leading/trailing whitespace.

## Nodes
Every node: `{ "id": "n_xxx", "name": "slug", "type": "..." , ... }`.

| type | fields |
|---|---|
| `block` | `lines: [Line]`, `choices: [Choice]`, `includes: ["n_block"...]`, `next: id|null`, `params: [Param]` |
| `set` | `ops: [{ "target": "name", "op": "="|"+="|"-="|"*="|"/="|"%=", "value": E }]`, `next` |
| `condition` | `branches: [{ "cond": E, "to": id|null }]`, `else: id|null` |
| `switch` | `value: E`, `cases: [{ "match": E, "to": id|null }]`, `default: id|null` |
| `call` | `target: id`, `args: [E]`, `next: id|null` |
| `return` | `value: E|null` |
| `jumpVar` | `var: "name"` (jumps to the node held in the variable) |
| `end` | — ends the whole dialogue |
| `function` | `params: [Param]`, `next: id` (first body node) |
| `event` | `commands: [{ "name": "play_sound", "args": [E], "wait": false }]`, `next: id|null` (game event: commands the game runs) |
| `random` | `branches: [{ "weight": E, "to": id|null }]`, `noRepeat: false` (weighted random branch) |
| `waitSignal` | `signal: "name"`, `timeout: seconds|null`, `next: id|null`, `timeoutNext: id|null` (pause until the game sends a signal) |

`Param = { "name": "x", "ref": false }`.

Line:
```
{ "speaker": {"kind":"none"} | {"kind":"char","id":"rook"} | {"kind":"var","name":"last_speaker"},
  "text": [tok], "tags": [{"key":"sound","value":"rain"}], "glue": false }
```
Choice:
```
{ "id": "c_xxx", "shown": [tok], "after": [tok], "sticky": false, "cond": E|null, "fallback": false,
  "to": "n_id" | "@back" | null }
```
`"@back"` = return to the block that *included* this choice (or the owner block if not included).

## Execution model
State: globals, call stack of frames `{ returnTo, locals }`, visit counts, last-visit turn per node,
choice counts, variation counters, turn counter, current node, pending events, RNG state, signal counts,
last pick per Random node, scene-local values, the Wait for signal node being waited on.

`Continue()` returns the next event: `Line`, `Choices`, `GameEvent`, `WaitSignal` or `End`. `Choose(i)` picks from the last `Choices`.
`Resume()` continues after a waiting `GameEvent` (returns false if nothing was waiting).
`Signal(name)` always increments `signalCounts[name]`; if the runner waits on a `waitSignal` node for that name it goes
to the node's `next` and returns true (any other signal: false, still waiting). `Timeout()` (called by the host once
the node's `timeout` seconds have passed — or whenever it likes) goes to `timeoutNext` and returns true; false if nothing waits.

1. If there are queued events, return the first one.
2. If waiting for a choice, a waiting game event or a signal, return the same `Choices` / `GameEvent` / `WaitSignal`
   again (the host runs a game event once, however often it is returned).
3. If there is no current node, flush glue and return `End`.
4. Enter the current node: `visits[node] += 1`, `lastTurn[node] = turns`. Then by type:
   - **block**: evaluate and queue each line (see glue). Collect choices: own choices, then choices of each
     `includes` block in order (their lines are NOT played). A choice is *available* if `cond` is null or truthy
     and (sticky or its count is 0). Non-fallback available choices are shown.
     - if at least one is shown → queue `Choices`, wait.
     - else if an available fallback exists → take the first one as if chosen (counts, `after`, target) without a `Choices` event and without incrementing turns.
     - else if the block has no choices and no includes → go to `next`.
     - else → current = none (dialogue ends).
   - **set**: apply ops in order, go to `next`. `+=`/`-=` on a list target are union/difference.
     Assigning to a const is ignored.
   - **condition**: first truthy branch's `to`, else `else`.
   - **switch**: first case where `value == match`, else `default`.
   - **call**: evaluate args, reset the target's scene-local variables, push frame `{ returnTo: next, locals: params of target }`, go to `target`.
     `ref` params bind to the global named by the arg's `var`.
   - **return**: pop frame and go to its `returnTo`; with an empty stack the dialogue ends.
   - **jumpVar**: go to the node referenced by the variable (none → end).
   - **end**: clear stack, current = none.
   - **function**: not reachable in a flow; treated like `end`.
   - **event**: for each command in order: flush glue, evaluate `args`, queue `GameEvent { name, args (values), wait, node }`.
     If `wait` is true the dialogue pauses on that event (state `waitingEvent = node + command index`); `Resume()` then
     runs the remaining commands of the node and goes to `next`. Without waiting commands it goes straight to `next`.
     `Choose()` while paused is `invalid choice`. Saved state keeps `waitingEvent`; hot reload keeps the pause when
     the node still has that command, otherwise it resets like a missing node.
   - **random**: evaluate every `weight`. Int → itself, float → truncated toward zero (saturating), anything else → 0;
     negative → 0. With `noRepeat`, the branch picked last time at this node (`lastRandom[node]`) gets weight 0 if
     another branch still has a weight > 0. `total` = sum (wrapping). No branches → end. `total <= 0` → the first
     branch (no RNG used). Otherwise `r = random(0, total - 1)`; walk the branches in order, taking the first with
     `r < weight` (else `r -= weight`). Record `lastRandom[node]` and go to that branch's `to`.
   - **waitSignal**: flush glue, then pause with `WaitSignal { signal, timeout, node }` (state `waitingSignal = node`).
     `Choose()` while paused is `invalid choice`. Saved state keeps `waitingSignal`; hot reload keeps the pause while
     the node is still a `waitSignal`, otherwise it resets like a missing node.
   Going to `null` means the dialogue ends.
5. Loop until an event is queued.

**Glue:** a line with `glue: true` is not emitted; it is held and the next line's text is appended to it
(speaker and tags of the held line are kept, tags of the next line appended; the resulting glue flag is the next line's).
A held line is flushed (emitted) before `Choices`, a `GameEvent` or `End`. Empty lines (after trim) are skipped unless held by glue.

**Choose(i):** `turns += 1`, `choiceCount += 1`; if `after` is non-empty, queue it as a narration line;
go to `to` (`@back` → the including/owner block; `null` → end).

**Visual functions** (`call` expr) run only `set`, `condition`, `switch`, `return` nodes (an `event` node is `invalid node in function: event`), starting at the
function node's `next`, in a new frame. `return.value` is the result (`{"int":0}` if null). Max depth 256,
max 100000 steps per call; exceeding either is a runtime error.

**Errors** end the dialogue and report a message; both runtimes print `ERROR <message>` in transcripts.
Exact messages:
`unknown node <id>`, `unknown variable <name>`, `unknown function <id>`, `unknown game function <name>`,
`step limit exceeded`, `call depth exceeded`, `invalid node in function: <type>`, `type error in <op>`,
`invalid choice <index>`.

Integer arithmetic wraps on overflow. Float → int conversions truncate toward zero and saturate
(NaN → 0). Floats are printed without exponent notation; infinities print `inf` / `-inf`, NaN prints `NaN`.

## RNG
SplitMix64, seeded with a 64-bit seed.
`next_u64`: `state += 0x9E3779B97F4A7C15; z = state; z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9; z = (z ^ (z >> 27)) * 0x94D049BB133111EB; return z ^ (z >> 31)` (wrapping).
`random(min, max)` = `min + (next_u64 % (max - min + 1))` (as unsigned; returns `min` if `max < min`).

## Transcript format (conformance)
```
LINE rook|<text>|sound:rain,light:warm        (speaker id; empty for narration; tags optional)
CHOICES <text1>|<text2>
PICK <index>
EVENT <name>|<arg1>,<arg2>         (non-waiting game event; args formatted like text values)
EVENT <name>|<args>|wait           (waiting game event; the runner then logs RESUME and calls Resume())
RESUME
WAIT <signal>|<timeout>            (WaitSignal; timeout printed like a float value, empty when null)
SIGNAL <name>                      (the runner calls Signal(name))
TIMEOUT                            (the runner calls Timeout())
START <start>                      (multi-run cases: before each run)
END
ERROR <message>
```
Conformance case folder: `bundle.json`, `run.json`, `expected.txt`.
`run.json` is `{ "seed": 1, "start": "name or id", "picks": [0, 1], "signals": ["door_opened", "timeout"] }`, or
`{ "seed": 1, "runs": [ { "start", "picks", "signals" }, ... ] }` to start several times in one runner (state such as
visits, globals and signal counts carries over). Picks are consumed whenever `Choices` is returned and signals whenever
`WaitSignal` is returned (`"timeout"` means `Timeout()`); running out of either ends that run with `END`. A start that
does not exist logs `ERROR unknown node <start>` and stops the case.

class_name IntertextDialogue
extends Node
## The "Dialogue" autoload (added by the Intertext addon). Loads the dialogue Intertext exports to
## res://dialogues and plays it; keeps the story's variables, visit counts and once-only choices for the
## whole game.
##
## ```gdscript
## Dialogue.start("storm")                 # a scene by name; no name = the story's start
## var ev := Dialogue.next_event()         # {"type": "line" | "choices" | "game" | "wait_signal" | "end", …}
## Dialogue.choose(1)                      # after a "choices" event
## Dialogue.send_signal("lamp_relit")      # the game tells the story something happened
## ```
##
## Game events run by themselves: functions marked `## @dialogue_event` are called when the story reaches
## them. A waiting one is handed out as a "game" event once; when it is done `event_finished` is emitted and
## the dialogue box asks for the next event again. In debug runs the dialogue reloads when Intertext saves,
## and the running game reports to Intertext's Live game panel.

## The dialogue files were (re)loaded. A running conversation goes on from a safe point.
signal reloaded
## A waiting game event finished: call next_event() again.
signal event_finished
## The awaited game signal arrived or its time ran out: call next_event() again.
signal wait_finished
## A game signal started a scene ("Starts on signal"): open the dialogue box and call next_event().
signal scene_triggered(node: String)

## The running instance (generated DialogueVars uses it).
static var instance: IntertextDialogue

## Where Intertext exports the dialogue.
var folder := "res://dialogues"
var database: IntertextDatabase
var runner: IntertextRunner
## Why the dialogue could not be loaded, or "".
var load_error := ""
## Global story variables: name → IntertextValue.
var variables: Dictionary = {}

var _active := false
var _running = null
var _in_next := false
var _queued_scenes: Array[String] = []
var _waiting_for = null
var _wait_elapsed := 0.0
var _scripts: Dictionary = {}
var _shown = null
var _manifest_time := 0
var _reload_check := 0.0
var _live_in := 0.0
var _live_request: HTTPRequest
var _project_path := ""

const _AppPaths := preload("res://addons/intertext/runtime/app_paths.gd")
const _RELOAD_EVERY := 0.5
const _LIVE_DEBOUNCE := 0.1
const _LIVE_HEARTBEAT := 4.0


func _enter_tree() -> void:
	instance = self


func _exit_tree() -> void:
	if instance == self:
		instance = null


func _ready() -> void:
	folder = str(ProjectSettings.get_setting("intertext/dialogues_folder", folder))
	_load()
	if OS.is_debug_build():
		_project_path = ProjectSettings.globalize_path("res://")
		_live_request = HTTPRequest.new()
		_live_request.timeout = 2.0
		add_child(_live_request)


func _process(delta: float) -> void:
	_tick_timeout(delta)
	if OS.is_debug_build():
		_reload_check -= delta
		if _reload_check <= 0.0:
			_reload_check = _RELOAD_EVERY
			var t := FileAccess.get_modified_time(folder.path_join("manifest.json"))
			if t != 0 and t != _manifest_time:
				_load()
		_tick_live(delta)


## Starts a conversation at a node name or id; null = the story's start node.
func start(node = null) -> bool:
	_running = null
	_waiting_for = null
	_shown = null
	_active = runner != null and runner.start(node)
	_report_live()
	return _active


## True from start() until the "end" event.
func is_active() -> bool:
	return _active


## The next event: {"type": "line", "speaker": id, "text", "tags": [{key, value}], "node"},
## {"type": "choices", "options": [{index, text}], …}, {"type": "game", "name", "args", "wait"} (only waiting
## game events reach you), {"type": "wait_signal", "signal", "timeout"} or {"type": "end", "error"}.
func next_event() -> Dictionary:
	_shown = _next()
	_report_live()
	return _shown


func _next() -> Dictionary:
	if runner == null:
		return {"type": "end", "error": load_error if load_error != "" else "no dialogue loaded"}
	while true:
		var ev := runner.next_event()
		match ev["type"]:
			"wait_signal":
				if not is_same(ev, _waiting_for):
					_waiting_for = ev
					_wait_elapsed = 0.0
				return ev
			"end":
				_active = false
				_waiting_for = null
				if not _queued_scenes.is_empty():
					var next_scene: String = _queued_scenes.pop_front()
					_start_triggered.call_deferred(next_scene)
				return ev
			"game":
				if is_same(ev, _running):
					return ev # still running
				if not ev["wait"]:
					_call_event(ev)
					continue
				_running = ev
				_in_next = true
				_run_waiting(ev)
				_in_next = false
				if _running == null:
					continue # finished at once
				return ev
		return ev
	return {}


## Picks option `index` of the last "choices" event.
func choose(index: int) -> void:
	if runner != null:
		runner.choose(index)
		_report_live()


## The game sends a signal (constants marked `## @dialogue_signal`). It is always counted. If the dialogue
## waits for it, it goes on (wait_finished). Otherwise a scene that starts on it starts now, or after the
## running conversation.
func send_signal(name: String) -> void:
	if runner == null or name == "":
		return
	_report_live()
	if runner.send_signal(name):
		_waiting_for = null
		wait_finished.emit()
		return
	for t in database.triggers:
		if t["signal"] == name:
			if _active:
				if not _queued_scenes.has(t["node"]):
					_queued_scenes.append(t["node"])
			else:
				_start_triggered(t["node"])
			return


func _start_triggered(node: String) -> void:
	if start(node):
		scene_triggered.emit(node)


func _tick_timeout(delta: float) -> void:
	if _waiting_for == null or _waiting_for["timeout"] == null or runner == null:
		return
	if not runner.is_waiting_for_signal() or runner.current_node_id() != _waiting_for["node"]:
		_waiting_for = null
		return
	_wait_elapsed += delta
	if _wait_elapsed < float(_waiting_for["timeout"]):
		return
	_waiting_for = null
	runner.timeout()
	wait_finished.emit()


# ---------------- game functions and events ----------------

func _script(path: String) -> Script:
	if not _scripts.has(path):
		_scripts[path] = load(path)
	return _scripts[path]


## Arguments as plain values; enum parameters arrive as member names and become the enum's value.
func _event_args(decl, args: Array) -> Array:
	var out := []
	for i in args.size():
		var v = args[i].to_variant()
		if decl != null and i < decl.get("params", []).size():
			var enum_name = decl["params"][i].get("enum")
			if enum_name != null and v is String and decl.has("script"):
				var enums = _script(decl["script"]).get_script_constant_map().get(enum_name)
				if enums is Dictionary and enums.has(v):
					v = enums[v]
		out.append(v)
	return out


func _call_game_function(name: String, args: Array) -> Array:
	var decl = database.game_functions.get(name)
	if decl == null or not decl.has("script"):
		return [false, null]
	var plain := []
	for a in args:
		plain.append(a.to_variant())
	var result = _script(decl["script"]).callv(decl["method"], plain)
	return [true, IntertextValue.from_variant(result)]


func _call_event(ev: Dictionary) -> Variant:
	var decl = database.game_events.get(ev["name"])
	if decl == null or not decl.has("script"):
		push_warning("Intertext: no GDScript function for game event \"%s\" (mark one with ## @dialogue_event)" % ev["name"])
		return null
	return _script(decl["script"]).callv(decl["method"], _event_args(decl, ev["args"]))


func _run_waiting(ev: Dictionary) -> void:
	var decl = database.game_events.get(ev["name"])
	if decl != null and decl.has("script"):
		await _script(decl["script"]).callv(decl["method"], _event_args(decl, ev["args"]))
	else:
		push_warning("Intertext: no GDScript function for game event \"%s\"" % ev["name"])
	if not is_same(_running, ev):
		return # the conversation was restarted meanwhile
	_running = null
	runner.resume()
	if not _in_next:
		event_finished.emit()


# ---------------- variables for game code ----------------

## A story variable as a plain value (lists: Array[String] of "list.item"); null if unknown.
func get_variable(name: String) -> Variant:
	var v = variables.get(name)
	if v == null and database != null:
		v = database.get_const(name)
	return null if v == null else v.to_variant()


func set_variable(name: String, value: Variant) -> void:
	variables[name] = IntertextValue.from_variant(value)
	_report_live()


func get_list(name: String) -> Array[String]:
	var v = variables.get(name)
	var out: Array[String] = []
	if v != null and v.kind == IntertextValue.Kind.LIST:
		for item in v.items:
			out.append(item)
	out.sort()
	return out


func list_has(name: String, item: String) -> bool:
	var v = variables.get(name)
	return v != null and v.kind == IntertextValue.Kind.LIST and v.items.has(item)


func list_add(name: String, item: String) -> void:
	var items := get_list(name)
	if not items.has(item):
		items.append(item)
	variables[name] = IntertextValue.of_list(items)
	_report_live()


func list_remove(name: String, item: String) -> void:
	var items := get_list(name)
	items.erase(item)
	variables[name] = IntertextValue.of_list(items)
	_report_live()


# ---------------- new game, saving ----------------

## A new game: variables back to their start values, counters to zero.
func new_game() -> void:
	if database == null:
		return
	variables.clear()
	_running = null
	_waiting_for = null
	_active = false
	_shown = null
	_queued_scenes.clear()
	runner = IntertextRunner.new(database, variables, _call_game_function, _seed())
	_report_live()


## Everything to save with the game (JSON-friendly).
func save_game() -> Dictionary:
	var vars := {}
	for k in variables:
		vars[k] = variables[k].to_json()
	return {"variables": vars, "runner": runner.get_state() if runner != null else {}}


func load_game(data: Dictionary) -> void:
	if runner == null:
		return
	variables.clear()
	for k in data.get("variables", {}):
		variables[k] = IntertextValue.from_json(data["variables"][k])
	runner.store = variables
	_running = null
	_waiting_for = null
	_shown = null
	runner.restore_state(data.get("runner", {}))
	_active = runner.current_node_id() != null
	_report_live()


## The character resource for a speaker id (data/characters/<id>.tres), or null.
func character(id: String) -> Resource:
	var path := "res://data/characters/%s.tres" % id
	return load(path) if id != "" and ResourceLoader.exists(path) else null


## The name to show for a speaker id ("" for narration).
func speaker_name(id: String) -> String:
	var c := character(id)
	if c != null and "display_name" in c:
		return c.display_name
	return id


static func _seed() -> int:
	return (randi() << 32) | randi()


func _load() -> void:
	_manifest_time = FileAccess.get_modified_time(folder.path_join("manifest.json"))
	if not FileAccess.file_exists(folder.path_join("manifest.json")):
		load_error = "No dialogue yet: save in Intertext (Ctrl+S) to export it."
		return
	var db := IntertextDatabase.load_folder(folder)
	if db == null:
		load_error = "The dialogue in %s could not be loaded (see the errors above)." % folder
		return
	load_error = ""
	database = db
	if runner == null:
		runner = IntertextRunner.new(db, variables, _call_game_function, _seed())
	else:
		runner.reload(db)
		print("Intertext: dialogue reloaded")
	reloaded.emit()


# ---------------- live link (debug runs): Intertext's Live game panel ----------------

func _report_live() -> void:
	_live_in = minf(_live_in, _LIVE_DEBOUNCE)


func _tick_live(delta: float) -> void:
	if _live_request == null or runner == null:
		return
	_live_in -= delta
	if _live_in > 0.0:
		return
	_live_in = _LIVE_HEARTBEAT
	if _live_request.get_http_client_status() != HTTPClient.STATUS_DISCONNECTED:
		_live_in = _LIVE_DEBOUNCE
		return
	var info = _control_info()
	if info == null:
		return
	var payload := {"token": info["token"], "cmd": "game_state", "payload": _snapshot()}
	_live_request.request("http://127.0.0.1:%d/control" % int(info["port"]), ["Content-Type: application/json"], HTTPClient.METHOD_POST, JSON.stringify(payload))


## Where the open Intertext window listens (written by the app), or null.
static func _control_info() -> Variant:
	return _AppPaths.control_info()


func _snapshot() -> Dictionary:
	var kind := "running"
	var node = runner.current_node_id()
	if _shown is Dictionary:
		kind = {"line": "line", "choices": "choices", "game": "game", "wait_signal": "waitSignal", "end": "end"}.get(_shown["type"], "running")
		node = _shown.get("node")
	var vars := {}
	for k in variables:
		vars[k] = variables[k].to_json()
	var scene := {}
	for v in database.variables:
		if v["scene"] != "":
			var value = runner.scene_vars.get(v["name"], v["initial"])
			scene[v["name"]] = value.to_json()
	return {"project": _project_path, "event": kind, "node": node, "variables": vars, "sceneVariables": scene, "visits": runner.visits}

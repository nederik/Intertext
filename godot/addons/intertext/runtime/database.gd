class_name IntertextDatabase
extends RefCounted
## All dialogue nodes and declarations, loaded from the files Intertext exports (res://dialogues).
## Nodes stay the dictionaries of the exported JSON; see docs/runtime-format.md.

const SCHEMA := 1

var start = null
## Declared variables: [{name, initial: IntertextValue, const: bool, scene: String ("" = global)}]
var variables: Array = []
## [{name, items: Array[String], initial: Array[String]}]
var lists: Array = []
## Game functions and events by name: the manifest entries (GDScript ones have "script" and "method").
var game_functions: Dictionary = {}
var game_events: Dictionary = {}
var signals: Array = []
## [{signal, node}]: scenes the game starts with a signal.
var triggers: Array = []

var _by_id: Dictionary = {}
var _by_name: Dictionary = {}
## "list.item" → [list index, 1-based ordinal]
var _item_order: Dictionary = {}
var _consts: Dictionary = {}
var _scene_vars: Dictionary = {}


## Loads manifest.json and every file it lists from `folder` (e.g. "res://dialogues"). Returns null on errors.
static func load_folder(folder: String) -> IntertextDatabase:
	var manifest = _read(folder.path_join("manifest.json"))
	if not manifest is Dictionary:
		return null
	var db := IntertextDatabase.new()
	if not db._read_manifest(manifest):
		return null
	for f in manifest.get("files", []):
		var file = _read(folder.path_join(str(f)))
		if not file is Dictionary or int(file.get("schema", 0)) != SCHEMA:
			push_error("Intertext: %s: unsupported schema (expected %d)" % [f, SCHEMA])
			return null
		db._read_nodes(file.get("nodes", []))
	return db


## Loads a bundle {"manifest": {...}, "nodes": [...]} (used by the conformance tests).
static func load_bundle(bundle: Dictionary) -> IntertextDatabase:
	var db := IntertextDatabase.new()
	if not db._read_manifest(bundle["manifest"]):
		return null
	db._read_nodes(bundle["nodes"])
	return db


static func _read(path: String) -> Variant:
	if not FileAccess.file_exists(path):
		push_error("Intertext: %s not found" % path)
		return null
	return IntertextJson.parse(FileAccess.get_file_as_string(path))


func _read_manifest(m: Dictionary) -> bool:
	if int(m.get("schema", 0)) != SCHEMA:
		push_error("Intertext: manifest: unsupported schema (expected %d)" % SCHEMA)
		return false
	start = m.get("start")
	for v in m.get("variables", []):
		var scene = v.get("scene")
		var def := {
			"name": str(v["name"]),
			"initial": IntertextValue.from_json(v["value"]),
			"const": bool(v.get("const", false)),
			"scene": str(scene) if scene is String else "",
		}
		variables.append(def)
		if def["const"]:
			_consts[def["name"]] = def
		if def["scene"] != "":
			_scene_vars[def["name"]] = def
	for l in m.get("lists", []):
		lists.append({"name": str(l["name"]), "items": l["items"], "initial": l["initial"]})
	for li in lists.size():
		var items: Array = lists[li]["items"]
		for ii in items.size():
			_item_order[lists[li]["name"] + "." + str(items[ii])] = [li, ii + 1]
	for g in m.get("gameFunctions", []):
		game_functions[str(g["name"])] = g
	for g in m.get("gameEvents", []):
		game_events[str(g["name"])] = g
	signals = m.get("signals", [])
	triggers = m.get("triggers", [])
	return true


func _read_nodes(nodes: Array) -> void:
	for n in nodes:
		var id := str(n["id"])
		_by_id[id] = n
		var name := str(n.get("name", id))
		if not _by_name.has(name):
			_by_name[name] = n


func node_count() -> int:
	return _by_id.size()


## The node with this id, or null.
func get_node(id) -> Variant:
	if id == null:
		return null
	return _by_id.get(id)


## Find by id first, then by name.
func find(id_or_name) -> Variant:
	if id_or_name == null:
		return null
	var n = _by_id.get(id_or_name)
	return n if n != null else _by_name.get(id_or_name)


func get_const(name: String) -> Variant:
	var v = _consts.get(name)
	return null if v == null else v["initial"]


func is_const(name: String) -> bool:
	return _consts.has(name)


## The scene-local variable named `name`, or null.
func scene_var(name: String) -> Variant:
	return _scene_vars.get(name)


## Scene-local variables reset when node `id` starts.
func scene_vars_of(id: String) -> Array:
	return variables.filter(func(v): return v["scene"] == id)


## Initial values of every non-const, non-scene variable and list: [[name, IntertextValue], …]
func initial_globals() -> Array:
	var out := []
	for v in variables:
		if not v["const"] and v["scene"] == "":
			out.append([v["name"], v["initial"]])
	for l in lists:
		var items := []
		for i in l["initial"]:
			items.append(l["name"] + "." + str(i))
		out.append([l["name"], IntertextValue.of_list(items)])
	return out


## 1-based ordinal of a qualified item in its list (0 if unknown).
func ordinal(item: String) -> int:
	var o = _item_order.get(item)
	return 0 if o == null else o[1]


## Items in list order (lists in declaration order, unknown items last, by name).
func sort_items(items) -> Array:
	var arr: Array = Array(items)
	arr.sort_custom(func(a, b):
		var oa = _item_order.get(a, [1 << 62, 0])
		var ob = _item_order.get(b, [1 << 62, 0])
		if oa[0] != ob[0]:
			return oa[0] < ob[0]
		if oa[1] != ob[1]:
			return oa[1] < ob[1]
		return a < b)
	return arr


## The list declaration an item belongs to, or null.
func list_of(item: String) -> Variant:
	var o = _item_order.get(item)
	return null if o == null else lists[o[0]]


## How a value is printed into text.
func format(v: IntertextValue) -> String:
	match v.kind:
		IntertextValue.Kind.INT: return str(v.i)
		IntertextValue.Kind.FLOAT: return IntertextValue.format_float(v.f)
		IntertextValue.Kind.BOOL: return "true" if v.b else "false"
		IntertextValue.Kind.STR: return v.s
		IntertextValue.Kind.NODE:
			if v.s == "":
				return ""
			var n = get_node(v.s)
			return v.s if n == null else str(n.get("name", v.s))
	var names := []
	for item in sort_items(v.items.keys()):
		var dot: int = item.find(".")
		names.append(item if dot < 0 else item.substr(dot + 1))
	return ", ".join(names)

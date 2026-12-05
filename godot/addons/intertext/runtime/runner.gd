class_name IntertextRunner
extends RefCounted
## Plays Intertext dialogue graphs. The rules are in docs/runtime-format.md and must stay identical to the
## editor's playtest (Rust) and the C# runtime: the conformance tests check all three.
##
## Events are dictionaries with a "type":
## - "line": speaker (character id, "" for narration), text, tags ([{key, value}]), node
## - "choices": options ([{index, text, node, choice}]), node
## - "game": name, args (Array of IntertextValue), wait, node — a game event command
## - "wait_signal": signal, timeout (seconds or null), node
## - "end": error (null on a normal end)

const MAX_DEPTH := 256
const MAX_STEPS := 100000

var db: IntertextDatabase
## Global variables: name → IntertextValue. Shared with whoever owns the game's state.
var store: Dictionary
## Calls a game function: func(name: String, args: Array) -> Array [found: bool, IntertextValue].
var game_functions: Callable

# ---- state (saved and restored) ----
var visits: Dictionary = {}
var last_turn: Dictionary = {}
var choice_counts: Dictionary = {}
var vary: Dictionary = {}
var turns: int = 0
var current = null
var waiting_block = null
var waiting_event_node = null
var waiting_event_index: int = 0
var waiting_signal_node = null
var signal_counts: Dictionary = {}
var last_random: Dictionary = {}
## Scene-local variable values (missing = start value). Not in the store.
var scene_vars: Dictionary = {}
## Call stack: [{return_to, locals: {name: {value: IntertextValue} or {ref: String}}}]
var stack: Array = []
var rng: int = 0

# ---- flow ----
var _queue: Array = []
var _fn_frames: Array = []
var _held = null
var _waiting = null
var _waiting_options: Array = []
var _waiting_event = null
var _waiting_signal = null
var _err := ""


func _init(database: IntertextDatabase, variables: Dictionary, functions: Callable = Callable(), seed: int = 0) -> void:
	db = database
	store = variables
	game_functions = functions
	rng = seed
	_ensure_defaults()


func _ensure_defaults() -> void:
	for kv in db.initial_globals():
		if not store.has(kv[0]):
			store[kv[0]] = kv[1]


## Node being run or waited on (for highlighting and the live link).
func current_node_id() -> Variant:
	if waiting_event_node != null:
		return waiting_event_node
	if waiting_signal_node != null:
		return waiting_signal_node
	return waiting_block if _waiting != null else current


func is_waiting_for_choice() -> bool:
	return _waiting != null and _queue.is_empty()


func is_waiting_for_event() -> bool:
	return _waiting_event != null


func is_waiting_for_signal() -> bool:
	return _waiting_signal != null


## Starts (or restarts) at a node id or name; null = the start node. Visits and variables persist.
func start(id_or_name = null) -> bool:
	var node = db.find(id_or_name if id_or_name != null else db.start)
	_reset_flow()
	if node == null:
		return false
	_reset_scene_vars(node["id"])
	current = node["id"]
	return true


func _reset_scene_vars(root: String) -> void:
	for v in db.scene_vars_of(root):
		scene_vars.erase(v["name"])


func _reset_flow() -> void:
	_queue.clear()
	_fn_frames.clear()
	stack.clear()
	_held = null
	_waiting = null
	_waiting_options = []
	waiting_block = null
	_waiting_event = null
	waiting_event_node = null
	waiting_event_index = 0
	_waiting_signal = null
	waiting_signal_node = null
	current = null


## The game sent a signal. It is always counted; a Wait for signal node waiting for it goes on.
## Returns true when the dialogue resumed.
func send_signal(name: String) -> bool:
	signal_counts[name] = int(signal_counts.get(name, 0)) + 1
	if waiting_signal_node == null:
		return false
	var node = db.get_node(waiting_signal_node)
	if node == null or node["type"] != "waitSignal" or str(node.get("signal", "")) != name:
		return false
	_waiting_signal = null
	waiting_signal_node = null
	_goto(node.get("next"))
	return true


## The host's timer for the waiting signal ran out: take the time-out exit.
func timeout() -> bool:
	if waiting_signal_node == null:
		return false
	var node = db.get_node(waiting_signal_node)
	_waiting_signal = null
	waiting_signal_node = null
	_goto(null if node == null or node["type"] != "waitSignal" else node.get("timeoutNext"))
	return true


## The game finished a waiting game event: run the node's remaining commands, then go on.
func resume() -> bool:
	if waiting_event_node == null:
		return false
	var id = waiting_event_node
	var index := waiting_event_index
	_waiting_event = null
	waiting_event_node = null
	waiting_event_index = 0
	var node = db.get_node(id)
	if node == null or node["type"] != "event":
		_fail("unknown node " + str(id))
	else:
		_run_commands(node, index + 1)
	if _err != "":
		_end_with_error()
	return true


## The next event.
func next_event() -> Dictionary:
	var steps := 0
	while true:
		if not _queue.is_empty():
			return _queue.pop_front()
		if _waiting_event != null:
			return _waiting_event
		if _waiting_signal != null:
			return _waiting_signal
		if _waiting != null:
			return _waiting
		if current == null:
			if _flush_held():
				continue
			return {"type": "end", "error": null}
		steps += 1
		if steps > MAX_STEPS:
			_fail("step limit exceeded")
		else:
			_step()
		if _err != "":
			var message := _err
			_err = ""
			_reset_flow()
			return {"type": "end", "error": message}
	return {"type": "end", "error": null}


## Picks choice `index` of the last "choices" event.
func choose(index: int) -> void:
	if _waiting == null or not _queue.is_empty() or index < 0 or index >= _waiting_options.size():
		_fail("invalid choice " + str(index))
	else:
		var pick = _waiting_options[index]
		_waiting = null
		_waiting_options = []
		waiting_block = null
		_take_choice(pick, true)
	if _err != "":
		_end_with_error()


func _end_with_error() -> void:
	var message := _err
	_err = ""
	_reset_flow()
	_queue.append({"type": "end", "error": message})


## Hot reload: swap the database and continue from a safe point.
func reload(new_db: IntertextDatabase) -> void:
	db = new_db
	_ensure_defaults()
	if waiting_signal_node != null:
		var n = db.get_node(waiting_signal_node)
		if n == null or n["type"] != "waitSignal":
			_reset_flow()
	elif waiting_event_node != null:
		var n = db.get_node(waiting_event_node)
		if n == null or n["type"] != "event" or waiting_event_index >= n.get("commands", []).size():
			_reset_flow()
	elif _waiting != null:
		var block_id = waiting_block
		_waiting = null
		_waiting_options = []
		waiting_block = null
		var block = db.get_node(block_id)
		if block != null and block["type"] == "block":
			_offer_choices(block, false)
			if _err != "":
				_err = ""
				_reset_flow()
			if _waiting == null:
				_reset_flow()
		else:
			_reset_flow()
	elif current != null and db.get_node(current) == null:
		_reset_flow()


# ---------------- flow ----------------

func _fail(message: String) -> void:
	if _err == "":
		_err = message


func _goto(id) -> void:
	current = id
	if id == null:
		stack.clear()


func _step() -> void:
	var node = db.get_node(current)
	if node == null:
		_fail("unknown node " + str(current))
		return
	var id: String = node["id"]
	visits[id] = int(visits.get(id, 0)) + 1
	last_turn[id] = turns
	match str(node["type"]):
		"block":
			for line in node.get("lines", []):
				_emit_line(line, id)
				if _err != "":
					return
			if not _offer_choices(node, true):
				if _err != "":
					return
				if node.get("choices", []).is_empty() and node.get("includes", []).is_empty():
					_goto(node.get("next"))
				else:
					_goto(null) # had choices, none available
		"set":
			_apply_set(node)
			_goto(node.get("next"))
		"condition":
			_goto(_eval_condition(node))
		"switch":
			_goto(_eval_switch(node))
		"call":
			var target = db.get_node(node.get("target"))
			if target == null:
				_fail("unknown node " + str(node.get("target")))
				return
			var params: Array = target.get("params", []) if target["type"] == "block" else []
			if stack.size() >= MAX_DEPTH:
				_fail("call depth exceeded")
				return
			var frame := _bind_frame(params, node.get("args", []))
			if _err != "":
				return
			frame["return_to"] = node.get("next")
			# After the arguments are evaluated: they may still read the old values.
			_reset_scene_vars(target["id"])
			stack.append(frame)
			current = target["id"]
		"return":
			if stack.is_empty():
				_goto(null)
			else:
				var f: Dictionary = stack.pop_back()
				_goto(f["return_to"])
		"jumpVar":
			var v := _lookup(str(node.get("var", "")))
			if _err != "":
				return
			_goto(v.s if v.kind == IntertextValue.Kind.NODE and v.s != "" else null)
		"event":
			_run_commands(node, 0)
		"random":
			_goto(_pick_random(node))
		"waitSignal":
			_flush_held()
			_waiting_signal = {"type": "wait_signal", "signal": str(node.get("signal", "")), "timeout": node.get("timeout"), "node": id}
			waiting_signal_node = id
			current = id
		_: # end, function
			_goto(null)


## Weights ≤ 0 or non-numeric count as 0, floats are truncated; a zero total takes the first branch.
func _pick_random(node: Dictionary) -> Variant:
	var branches: Array = node.get("branches", [])
	if branches.is_empty():
		return null
	var weights: Array[int] = []
	for b in branches:
		var w := _eval(b.get("weight"))
		if _err != "":
			return null
		match w.kind:
			IntertextValue.Kind.INT: weights.append(maxi(w.i, 0))
			IntertextValue.Kind.FLOAT: weights.append(maxi(IntertextValue.saturating_to_int(w.f), 0))
			_: weights.append(0)
	var id: String = node["id"]
	if bool(node.get("noRepeat", false)) and last_random.has(id) and int(last_random[id]) < weights.size():
		var last := int(last_random[id])
		var others := false
		for i in weights.size():
			if i != last and weights[i] > 0:
				others = true
		if others:
			weights[last] = 0
	var total := 0
	for w in weights:
		total += w
	var chosen := 0
	if total > 0:
		var r := _random_range(0, total - 1)
		chosen = weights.size() - 1
		for i in weights.size():
			if r < weights[i]:
				chosen = i
				break
			r -= weights[i]
	last_random[id] = chosen
	return branches[chosen].get("to")


## Queues the event node's commands from `from` on; pauses at the first waiting one.
func _run_commands(node: Dictionary, from: int) -> void:
	var commands: Array = node.get("commands", [])
	for i in range(from, commands.size()):
		_flush_held() # lines held by glue come before the event
		var ev := _make_event(node, commands[i])
		if _err != "":
			return
		if ev["wait"]:
			_waiting_event = ev
			waiting_event_node = node["id"]
			waiting_event_index = i
			current = node["id"]
			return
		_queue.append(ev)
	_goto(node.get("next"))


func _make_event(node: Dictionary, c: Dictionary) -> Dictionary:
	var args := []
	for a in c.get("args", []):
		args.append(_eval(a))
	return {"type": "game", "name": str(c.get("name", "")), "args": args, "wait": c.get("wait") == true, "node": node["id"]}


## Collects choices; returns true if the flow is now waiting or a fallback was taken.
func _offer_choices(b: Dictionary, allow_fallback: bool) -> bool:
	var options := []
	for c in b.get("choices", []):
		options.append({"owner": b, "choice": c, "display": b["id"]})
	for inc in b.get("includes", []):
		var ib = db.get_node(inc)
		if ib == null or ib["type"] != "block":
			_fail("unknown node " + str(inc))
			return false
		for c in ib.get("choices", []):
			options.append({"owner": ib, "choice": c, "display": b["id"]})
	var available := []
	for o in options:
		var ok := _is_available(o)
		if _err != "":
			return false
		if ok:
			available.append(o)
	var shown := available.filter(func(o): return o["choice"].get("fallback") != true)
	if not shown.is_empty():
		_flush_held()
		var list := []
		for i in shown.size():
			var text := _eval_text(shown[i]["choice"].get("shown", [])).strip_edges()
			if _err != "":
				return false
			list.append({"index": i, "text": text, "node": shown[i]["owner"]["id"], "choice": shown[i]["choice"]["id"]})
		_waiting = {"type": "choices", "options": list, "node": b["id"]}
		_waiting_options = shown
		waiting_block = b["id"]
		return true
	if allow_fallback:
		for o in available:
			if o["choice"].get("fallback") == true:
				_take_choice(o, false)
				return true
	return false


func _is_available(o: Dictionary) -> bool:
	var c: Dictionary = o["choice"]
	if c.get("sticky") != true and int(choice_counts.get(_choice_key(o["owner"]["id"], c["id"]), 0)) > 0:
		return false
	return c.get("cond") == null or _eval(c["cond"]).truthy()


static func _choice_key(node: String, choice: String) -> String:
	return node + "/" + choice


func _take_choice(pick: Dictionary, count_turn: bool) -> void:
	if count_turn:
		turns += 1
	var key := _choice_key(pick["owner"]["id"], pick["choice"]["id"])
	choice_counts[key] = int(choice_counts.get(key, 0)) + 1
	var after := _eval_text(pick["choice"].get("after", [])).strip_edges()
	if _err != "":
		return
	if after != "":
		_queue.append(_line_event("", after, [], pick["owner"]["id"]))
	var to = pick["choice"].get("to")
	_goto(pick["display"] if to == "@back" else to)


static func _line_event(speaker: String, text: String, tags: Array, node) -> Dictionary:
	return {"type": "line", "speaker": speaker, "text": text, "tags": tags, "node": node}


func _emit_line(line: Dictionary, node_id: String) -> void:
	var text := _eval_text(line.get("text", []))
	if _err != "":
		return
	var tags: Array = line.get("tags", [])
	var glue: bool = line.get("glue") == true
	if _held != null:
		_held["text"] += text
		_held["tags"].append_array(tags)
		if not glue:
			_flush_held()
		return
	var speaker := _resolve_speaker(line.get("speaker"))
	if _err != "":
		return
	if glue:
		_held = {"speaker": speaker, "text": text, "tags": tags.duplicate(), "node": node_id}
		return
	var trimmed := text.strip_edges()
	if trimmed == "":
		return
	_queue.append(_line_event(speaker, trimmed, tags, node_id))


func _flush_held() -> bool:
	if _held == null:
		return false
	var h: Dictionary = _held
	_held = null
	var t: String = h["text"].strip_edges()
	if t == "":
		return false
	_queue.append(_line_event(h["speaker"], t, h["tags"], h["node"]))
	return true


func _resolve_speaker(s) -> String:
	if not s is Dictionary:
		return ""
	match str(s.get("kind", "none")):
		"char": return str(s.get("id", ""))
		"var": return db.format(_lookup(str(s.get("name", ""))))
	return ""


func _apply_set(node: Dictionary) -> void:
	for op in node.get("ops", []):
		var v := _eval(op.get("value"))
		if _err != "":
			return
		var o := str(op["op"])
		if o != "=":
			v = _bin_op(o.left(o.length() - 1), _lookup(op["target"]), v)
			if _err != "":
				return
		_assign(op["target"], v)


func _eval_condition(node: Dictionary) -> Variant:
	for b in node.get("branches", []):
		var ok := _eval(b.get("cond")).truthy()
		if _err != "":
			return null
		if ok:
			return b.get("to")
	return node.get("else")


func _eval_switch(node: Dictionary) -> Variant:
	var v := _eval(node.get("value"))
	for c in node.get("cases", []):
		var m := _eval(c.get("match"))
		if _err != "":
			return null
		if _equal(v, m):
			return c.get("to")
	return node.get("default")


# ---------------- variables ----------------

func _current_frame() -> Variant:
	if not _fn_frames.is_empty():
		return _fn_frames.back()
	if not stack.is_empty():
		return stack.back()
	return null


func _lookup(name: String) -> IntertextValue:
	var f = _current_frame()
	if f != null and f["locals"].has(name):
		var local: Dictionary = f["locals"][name]
		return _lookup_global(local["ref"]) if local.has("ref") else local["value"]
	return _lookup_global(name)


func _lookup_global(name: String) -> IntertextValue:
	var c = db.get_const(name)
	if c != null:
		return c
	var sv = db.scene_var(name)
	if sv != null:
		return scene_vars.get(name, sv["initial"])
	if store.has(name):
		return store[name]
	_fail("unknown variable " + name)
	return IntertextValue.ZERO


func _assign(name: String, v: IntertextValue) -> void:
	var f = _current_frame()
	if f != null and f["locals"].has(name):
		var local: Dictionary = f["locals"][name]
		if local.has("ref"):
			_assign_global(local["ref"], v)
		else:
			local["value"] = v
		return
	_assign_global(name, v)


func _assign_global(name: String, v: IntertextValue) -> void:
	if db.scene_var(name) != null:
		scene_vars[name] = v
		return
	if db.is_const(name):
		return
	store[name] = v


func _bind_frame(params: Array, args: Array) -> Dictionary:
	var frame := {"return_to": null, "locals": {}}
	for i in params.size():
		var p: Dictionary = params[i]
		var arg = args[i] if i < args.size() else null
		var pname := str(p["name"])
		if p.get("ref") == true and arg is Dictionary and arg.has("var"):
			var ref_name = _resolve_ref_name(str(arg["var"]))
			frame["locals"][pname] = {"ref": ref_name} if ref_name != null else {"value": _lookup(str(arg["var"]))}
		else:
			frame["locals"][pname] = {"value": IntertextValue.ZERO if arg == null else _eval(arg)}
		if _err != "":
			return frame
	return frame


## The global a variable reference points to, or null when it is a plain local.
func _resolve_ref_name(name: String) -> Variant:
	var f = _current_frame()
	if f != null and f["locals"].has(name):
		return f["locals"][name].get("ref")
	return name


# ---------------- expressions ----------------

func _eval_text(tokens: Array) -> String:
	var parts := PackedStringArray()
	_append_tokens(parts, tokens)
	return "".join(parts)


func _append_tokens(parts: PackedStringArray, tokens: Array) -> void:
	for t in tokens:
		if _err != "":
			return
		match str(t["t"]):
			"text":
				parts.append(str(t["v"]))
			"expr":
				var v := _eval(t["e"])
				parts.append(db.format(v))
			"cond":
				var ok := _eval(t["c"]).truthy()
				if _err != "":
					return
				_append_tokens(parts, t.get("then", []) if ok else t.get("else", []))
			"vary":
				var key := str(t["key"])
				var k := int(vary.get(key, 0))
				vary[key] = k + 1
				var items: Array = t.get("items", [])
				var n := items.size()
				if n == 0:
					continue
				var idx: int
				match str(t["kind"]):
					"cycle": idx = k % n
					"once": idx = k if k < n else -1
					"shuffle": idx = _random_range(0, n - 1)
					_: idx = mini(k, n - 1)
				if idx >= 0:
					_append_tokens(parts, items[idx])


## Evaluates an expression (the exported JSON form). Errors end the dialogue at the next step.
func evaluate(e) -> IntertextValue:
	return _eval(e)


func _eval(e) -> IntertextValue:
	if _err != "" or e == null:
		return IntertextValue.ZERO
	if e.has("lit"):
		if not e.has("_v"):
			e["_v"] = IntertextValue.from_json(e["lit"])
		return e["_v"]
	if e.has("var"):
		return _lookup(str(e["var"]))
	if e.has("un"):
		var a := _eval(e["a"])
		if e["un"] == "not":
			return IntertextValue.of_bool(not a.truthy())
		match a.kind:
			IntertextValue.Kind.INT: return IntertextValue.of_int(-a.i)
			IntertextValue.Kind.FLOAT: return IntertextValue.of_float(-a.f)
			IntertextValue.Kind.BOOL: return IntertextValue.of_int(-1 if a.b else 0)
		_fail("type error in neg")
		return IntertextValue.ZERO
	if e.has("bin"):
		var op := str(e["bin"])
		if op == "and":
			return IntertextValue.of_bool(_eval(e["a"]).truthy() and _eval(e["b"]).truthy())
		if op == "or":
			return IntertextValue.of_bool(_eval(e["a"]).truthy() or _eval(e["b"]).truthy())
		var x := _eval(e["a"])
		var y := _eval(e["b"])
		if _err != "":
			return IntertextValue.ZERO
		return _bin_op(op, x, y)
	if e.has("fn"):
		return _builtin(str(e["fn"]), e.get("args", []))
	if e.has("visits"):
		return IntertextValue.of_int(int(visits.get(e["visits"], 0)))
	if e.has("turnsSince"):
		return IntertextValue.of_int(turns - int(last_turn[e["turnsSince"]]) if last_turn.has(e["turnsSince"]) else -1)
	if e.has("turns"):
		return IntertextValue.of_int(turns)
	if e.has("choiceCount"):
		var cc: Dictionary = e["choiceCount"]
		return IntertextValue.of_int(int(choice_counts.get(_choice_key(str(cc["node"]), str(cc["choice"])), 0)))
	if e.has("call"):
		var fn = db.get_node(e["call"])
		if fn == null or fn["type"] != "function":
			_fail("unknown function " + str(e["call"]))
			return IntertextValue.ZERO
		return _run_function(fn, e.get("args", []))
	if e.has("gcall"):
		var args := []
		for a in e.get("args", []):
			args.append(_eval(a))
		if _err != "":
			return IntertextValue.ZERO
		if game_functions.is_valid():
			var r: Array = game_functions.call(str(e["gcall"]), args)
			if r[0]:
				return r[1] if r[1] != null else IntertextValue.ZERO
		_fail("unknown game function " + str(e["gcall"]))
		return IntertextValue.ZERO
	if e.has("signalCount"):
		return IntertextValue.of_int(int(signal_counts.get(e["signalCount"], 0)))
	_fail("unknown expression")
	return IntertextValue.ZERO


func _run_function(fn: Dictionary, args: Array) -> IntertextValue:
	if _fn_frames.size() >= MAX_DEPTH:
		_fail("call depth exceeded")
		return IntertextValue.ZERO
	var frame := _bind_frame(fn.get("params", []), args)
	if _err != "":
		return IntertextValue.ZERO
	_fn_frames.append(frame)
	var result := _run_body(fn.get("next"))
	_fn_frames.pop_back()
	return result


func _run_body(id) -> IntertextValue:
	var steps := 0
	while true:
		if _err != "" or id == null:
			return IntertextValue.ZERO
		steps += 1
		if steps > MAX_STEPS:
			_fail("step limit exceeded")
			return IntertextValue.ZERO
		var n = db.get_node(id)
		if n == null:
			_fail("unknown node " + str(id))
			return IntertextValue.ZERO
		match str(n["type"]):
			"set":
				_apply_set(n)
				id = n.get("next")
			"condition":
				id = _eval_condition(n)
			"switch":
				id = _eval_switch(n)
			"return":
				return IntertextValue.ZERO if n.get("value") == null else _eval(n["value"])
			_:
				_fail("invalid node in function: " + str(n["type"]))
				return IntertextValue.ZERO
	return IntertextValue.ZERO


func _as_number(v: IntertextValue, op: String) -> IntertextValue:
	match v.kind:
		IntertextValue.Kind.INT, IntertextValue.Kind.FLOAT: return v
		IntertextValue.Kind.BOOL: return IntertextValue.of_int(1 if v.b else 0)
	_fail("type error in " + op)
	return IntertextValue.ZERO


func _bin_op(op: String, a: IntertextValue, b: IntertextValue) -> IntertextValue:
	const LIST := IntertextValue.Kind.LIST
	match op:
		"+":
			if a.kind == IntertextValue.Kind.STR or b.kind == IntertextValue.Kind.STR:
				return IntertextValue.of_str(db.format(a) + db.format(b))
			if a.kind == LIST:
				if b.kind != LIST:
					_fail("type error in +")
					return IntertextValue.ZERO
				return IntertextValue.of_list(a.items.keys() + b.items.keys())
			return _arith(op, a, b)
		"-":
			if a.kind == LIST:
				if b.kind != LIST:
					_fail("type error in -")
					return IntertextValue.ZERO
				return IntertextValue.of_list(a.items.keys().filter(func(i): return not b.items.has(i)))
			return _arith(op, a, b)
		"*", "/", "%":
			return _arith(op, a, b)
		"==":
			return IntertextValue.of_bool(_equal(a, b))
		"!=":
			return IntertextValue.of_bool(not _equal(a, b))
		"<", "<=", ">", ">=":
			var c = _compare(a, b)
			if c == null:
				return IntertextValue.of_bool(false)
			match op:
				"<": return IntertextValue.of_bool(c < 0)
				"<=": return IntertextValue.of_bool(c <= 0)
				">": return IntertextValue.of_bool(c > 0)
			return IntertextValue.of_bool(c >= 0)
		"has":
			return IntertextValue.of_bool(_has(a, b, op))
		"hasnt":
			var h := _has(a, b, op)
			return IntertextValue.of_bool(not h)
	_fail("type error in " + op)
	return IntertextValue.ZERO


func _arith(op: String, a: IntertextValue, b: IntertextValue) -> IntertextValue:
	a = _as_number(a, op)
	b = _as_number(b, op)
	if _err != "":
		return IntertextValue.ZERO
	if a.kind == IntertextValue.Kind.INT and b.kind == IntertextValue.Kind.INT:
		var x := a.i
		var y := b.i
		match op:
			"+": return IntertextValue.of_int(x + y)
			"-": return IntertextValue.of_int(x - y)
			"*": return IntertextValue.of_int(x * y)
			"/":
				if y == 0:
					return IntertextValue.of_int(0)
				return IntertextValue.of_int(-x if y == -1 else x / y)
			"%":
				return IntertextValue.of_int(0 if y == 0 or y == -1 else x % y)
	var p := a.as_float()
	var q := b.as_float()
	match op:
		"+": return IntertextValue.of_float(p + q)
		"-": return IntertextValue.of_float(p - q)
		"*": return IntertextValue.of_float(p * q)
		"/": return IntertextValue.of_float(p / q)
		"%": return IntertextValue.of_float(fmod(p, q))
	_fail("type error in " + op)
	return IntertextValue.ZERO


func _equal(a: IntertextValue, b: IntertextValue) -> bool:
	if a.is_number() and b.is_number():
		if a.kind == IntertextValue.Kind.INT and b.kind == IntertextValue.Kind.INT:
			return a.i == b.i
		return a.as_float() == b.as_float()
	if a.kind != b.kind:
		return false
	match a.kind:
		IntertextValue.Kind.STR, IntertextValue.Kind.NODE: return a.s == b.s
		IntertextValue.Kind.BOOL: return a.b == b.b
		IntertextValue.Kind.LIST:
			if a.items.size() != b.items.size():
				return false
			for item in a.items:
				if not b.items.has(item):
					return false
			return true
	return false


func _compare(a: IntertextValue, b: IntertextValue) -> Variant:
	if a.is_number() and b.is_number():
		if a.kind == IntertextValue.Kind.INT and b.kind == IntertextValue.Kind.INT:
			return -1 if a.i < b.i else (1 if a.i > b.i else 0)
		var x := a.as_float()
		var y := b.as_float()
		if x < y:
			return -1
		if x > y:
			return 1
		if x == y:
			return 0
		return null # NaN
	if a.kind == IntertextValue.Kind.STR and b.kind == IntertextValue.Kind.STR:
		return -1 if a.s < b.s else (1 if a.s > b.s else 0)
	if a.kind == IntertextValue.Kind.LIST and b.kind == IntertextValue.Kind.LIST:
		var x := _max_ordinal(a)
		var y := _max_ordinal(b)
		return -1 if x < y else (1 if x > y else 0)
	return null


func _max_ordinal(list: IntertextValue) -> int:
	var m := 0
	for item in list.items:
		m = maxi(m, db.ordinal(item))
	return m


func _has(a: IntertextValue, b: IntertextValue, op: String) -> bool:
	if a.kind == IntertextValue.Kind.LIST and b.kind == IntertextValue.Kind.LIST:
		for item in b.items:
			if not a.items.has(item):
				return false
		return true
	if a.kind == IntertextValue.Kind.STR and b.kind == IntertextValue.Kind.STR:
		return a.s.contains(b.s)
	_fail("type error in " + op)
	return false


func _builtin(name: String, args: Array) -> IntertextValue:
	var arg := func(i: int) -> IntertextValue: return _eval(args[i]) if i < args.size() else IntertextValue.ZERO
	var list_arg := func(i: int) -> IntertextValue:
		var v: IntertextValue = arg.call(i)
		if v.kind != IntertextValue.Kind.LIST:
			_fail("type error in " + name)
		return v
	match name:
		"count":
			return IntertextValue.of_int(list_arg.call(0).items.size())
		"min", "max", "randomItem":
			var items := db.sort_items(list_arg.call(0).items.keys())
			if _err != "" or items.is_empty():
				return IntertextValue.of_list([])
			if name == "min":
				return IntertextValue.of_list([items[0]])
			if name == "max":
				return IntertextValue.of_list([items[items.size() - 1]])
			return IntertextValue.of_list([items[_random_range(0, items.size() - 1)]])
		"all":
			var out := []
			var seen := {}
			for item in list_arg.call(0).items:
				var def = db.list_of(item)
				if def == null or seen.has(def["name"]):
					continue
				seen[def["name"]] = true
				for i in def["items"]:
					out.append(def["name"] + "." + str(i))
			return IntertextValue.of_list(out)
		"int", "floor", "ceil":
			var v := _as_number(arg.call(0), name)
			if v.kind == IntertextValue.Kind.INT:
				return v
			var x := v.f if name == "int" else (floor(v.f) if name == "floor" else ceil(v.f))
			return IntertextValue.of_int(IntertextValue.saturating_to_int(x))
		"float":
			return IntertextValue.of_float(_as_number(arg.call(0), name).as_float())
		"abs":
			var v := _as_number(arg.call(0), name)
			if v.kind == IntertextValue.Kind.INT:
				return IntertextValue.of_int(v.i if v.i >= 0 else -v.i)
			return IntertextValue.of_float(absf(v.f))
		"minOf", "maxOf":
			var a := _as_number(arg.call(0), name)
			var b := _as_number(arg.call(1), name)
			var is_min := name == "minOf"
			if a.kind == IntertextValue.Kind.INT and b.kind == IntertextValue.Kind.INT:
				return IntertextValue.of_int(mini(a.i, b.i) if is_min else maxi(a.i, b.i))
			var x := a.as_float()
			var y := b.as_float()
			if is_min:
				return IntertextValue.of_float(x if x < y else y)
			return IntertextValue.of_float(x if x > y else y)
		"random":
			var a := _as_number(arg.call(0), name)
			var b := _as_number(arg.call(1), name)
			if _err != "":
				return IntertextValue.ZERO
			var lo := a.i if a.kind == IntertextValue.Kind.INT else IntertextValue.saturating_to_int(a.f)
			var hi := b.i if b.kind == IntertextValue.Kind.INT else IntertextValue.saturating_to_int(b.f)
			return IntertextValue.of_int(_random_range(lo, hi))
		"next", "prev":
			var items := db.sort_items(list_arg.call(0).items.keys())
			if _err != "" or items.is_empty():
				return IntertextValue.of_list([])
			var item: String = items[items.size() - 1] if name == "next" else items[0]
			var def = db.list_of(item)
			if def == null:
				return IntertextValue.of_list([item])
			var ord := db.ordinal(item)
			var count: int = def["items"].size()
			var target := mini(ord + 1, count) if name == "next" else maxi(ord - 1, 1)
			return IntertextValue.of_list([def["name"] + "." + str(def["items"][target - 1])])
	_fail("unknown function " + name)
	return IntertextValue.ZERO


# ---------------- RNG (SplitMix64, on 64-bit ints with unsigned shifts) ----------------

static func _lsr(x: int, n: int) -> int:
	return (x >> n) & ((1 << (64 - n)) - 1)


## Unsigned "a < b" for 64-bit values stored in signed ints.
static func _ult(a: int, b: int) -> bool:
	return (a ^ (1 << 63)) < (b ^ (1 << 63))


func _next_u64() -> int:
	rng += -7046029254386353131 # 0x9E3779B97F4A7C15
	var z := rng
	z = (z ^ _lsr(z, 30)) * -4658895280553007687 # 0xBF58476D1CE4E5B9
	z = (z ^ _lsr(z, 27)) * -7723592293110705685 # 0x94D049BB133111EB
	return z ^ _lsr(z, 31)


## r mod m with both read as unsigned.
static func _umod(r: int, m: int) -> int:
	if m < 0: # m ≥ 2^63: r is below 2m
		return r if _ult(r, m) else r - m
	if r >= 0:
		return r % m
	var t := _lsr(r, 1) % m
	t = t + t + (r & 1) # below 2m + 1
	while not _ult(t, m):
		t -= m
	return t


func _random_range(lo: int, hi: int) -> int:
	if hi < lo:
		return lo
	var span := (hi - lo) + 1
	var r := _next_u64()
	if span == 0:
		return r
	return lo + _umod(r, span)


# ---------------- saving ----------------

## Everything needed to continue later (globals live in the store). JSON-friendly.
func get_state() -> Dictionary:
	var sv := {}
	for k in scene_vars:
		sv[k] = scene_vars[k].to_json()
	var frames := []
	for f in stack:
		var locals := {}
		for k in f["locals"]:
			var l: Dictionary = f["locals"][k]
			locals[k] = {"ref": l["ref"]} if l.has("ref") else {"value": l["value"].to_json()}
		frames.append({"returnTo": f["return_to"], "locals": locals})
	return {
		"visits": visits.duplicate(), "lastTurn": last_turn.duplicate(), "choiceCounts": choice_counts.duplicate(),
		"vary": vary.duplicate(), "turns": turns, "current": current, "waitingBlock": waiting_block,
		"waitingEvent": waiting_event_node, "waitingEventIndex": waiting_event_index, "waitingSignal": waiting_signal_node,
		"signalCounts": signal_counts.duplicate(), "lastRandom": last_random.duplicate(), "sceneVars": sv,
		"rng": str(rng), "stack": frames,
	}


## Restores a saved state. If it was waiting for a choice, the choices are offered again.
func restore_state(d: Dictionary) -> void:
	_reset_flow()
	var ints := func(m) -> Dictionary:
		var out := {}
		if m is Dictionary:
			for k in m:
				out[k] = int(m[k])
		return out
	visits = ints.call(d.get("visits"))
	last_turn = ints.call(d.get("lastTurn"))
	choice_counts = ints.call(d.get("choiceCounts"))
	vary = ints.call(d.get("vary"))
	turns = int(d.get("turns", 0))
	current = d.get("current")
	waiting_event_node = d.get("waitingEvent")
	waiting_event_index = int(d.get("waitingEventIndex", 0))
	waiting_signal_node = d.get("waitingSignal")
	signal_counts = ints.call(d.get("signalCounts"))
	last_random = ints.call(d.get("lastRandom"))
	rng = str(d.get("rng", "0")).to_int()
	scene_vars = {}
	var sv = d.get("sceneVars", {})
	for k in sv:
		scene_vars[k] = IntertextValue.from_json(sv[k])
	stack = []
	for f in d.get("stack", []):
		var locals := {}
		for k in f.get("locals", {}):
			var l: Dictionary = f["locals"][k]
			locals[k] = {"ref": l["ref"]} if l.has("ref") else {"value": IntertextValue.from_json(l["value"])}
		stack.append({"return_to": f.get("returnTo"), "locals": locals})
	var block_id = d.get("waitingBlock")
	if waiting_signal_node != null:
		var n = db.get_node(waiting_signal_node)
		if n != null and n["type"] == "waitSignal":
			_waiting_signal = {"type": "wait_signal", "signal": str(n.get("signal", "")), "timeout": n.get("timeout"), "node": n["id"]}
		else:
			waiting_signal_node = null
	elif waiting_event_node != null:
		var n = db.get_node(waiting_event_node)
		if n != null and n["type"] == "event" and waiting_event_index < n.get("commands", []).size():
			# Paused on a game event: offer the same event again (the game runs it anew after loading).
			_waiting_event = _make_event(n, n["commands"][waiting_event_index])
		else:
			waiting_event_node = null
			waiting_event_index = 0
	elif block_id != null:
		var block = db.get_node(block_id)
		if block != null and block["type"] == "block":
			_offer_choices(block, false)
			_err = ""

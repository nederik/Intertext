extends SceneTree
## Plays every case in the repository's conformance folder with the GDScript runtime and compares the
## transcript with expected.txt, like the Rust and C# runtimes do.
## Usage (from the repository root):
##   godot --headless --path godot --script res://tests/conformance.gd [-- <conformance folder>]


func _init() -> void:
	var args := OS.get_cmdline_user_args()
	var dir: String = args[0] if args.size() > 0 else ProjectSettings.globalize_path("res://").path_join("../conformance").simplify_path()
	var names := DirAccess.get_directories_at(dir)
	if names.is_empty():
		printerr("Conformance folder not found: " + dir)
		quit(2)
		return
	names.sort()
	var failed := 0
	for name in names:
		var case_dir := dir.path_join(name)
		var expected := FileAccess.get_file_as_string(case_dir.path_join("expected.txt")).replace("\r\n", "\n").strip_edges(false, true)
		var actual := run_case(case_dir)
		if actual == expected:
			print("PASS " + name)
		else:
			failed += 1
			print("FAIL " + name)
			print("--- expected\n" + expected + "\n--- actual\n" + actual + "\n---")
	print("%d/%d passed" % [names.size() - failed, names.size()])
	quit(0 if failed == 0 else 1)


static func run_case(case_dir: String) -> String:
	var bundle = IntertextJson.parse(FileAccess.get_file_as_string(case_dir.path_join("bundle.json")))
	var r = IntertextJson.parse(FileAccess.get_file_as_string(case_dir.path_join("run.json")))
	var db := IntertextDatabase.load_bundle(bundle)
	var fixed := {}
	for k in r.get("gameFunctions", {}):
		fixed[k] = IntertextValue.from_json(r["gameFunctions"][k])
	var functions := func(name: String, _args: Array) -> Array:
		return [fixed.has(name), fixed.get(name)]
	var runner := IntertextRunner.new(db, {}, functions, int(r.get("seed", 0)))
	var log := PackedStringArray()
	if r.has("runs"):
		for one in r["runs"]:
			log.append("START " + str(one.get("start", "")))
			if not one_run(runner, db, one, log):
				break
	else:
		one_run(runner, db, r, log)
	return "\n".join(log)


## Plays one start until the end (or until picks/signals run out). False if the start failed.
static func one_run(runner: IntertextRunner, db: IntertextDatabase, r: Dictionary, log: PackedStringArray) -> bool:
	var start := str(r.get("start", ""))
	var picks: Array = r.get("picks", []).duplicate()
	var signals: Array = r.get("signals", []).duplicate()
	if not runner.start(start):
		log.append("ERROR unknown node " + start)
		return false
	for guard in 10000:
		var ev := runner.next_event()
		match ev["type"]:
			"line":
				var tags := PackedStringArray()
				for t in ev["tags"]:
					tags.append(str(t["key"]) + ":" + str(t.get("value", "")))
				log.append("LINE %s|%s%s" % [ev["speaker"], ev["text"], "" if tags.is_empty() else "|" + ",".join(tags)])
			"choices":
				var texts := PackedStringArray()
				for o in ev["options"]:
					texts.append(o["text"])
				log.append("CHOICES " + "|".join(texts))
				if picks.is_empty():
					log.append("END")
					return true
				var pick := int(picks.pop_front())
				log.append("PICK " + str(pick))
				runner.choose(pick)
			"game":
				var args := PackedStringArray()
				for a in ev["args"]:
					args.append(db.format(a))
				log.append("EVENT %s|%s%s" % [ev["name"], ",".join(args), "|wait" if ev["wait"] else ""])
				if ev["wait"]:
					log.append("RESUME")
					runner.resume()
			"wait_signal":
				var t = ev["timeout"]
				log.append("WAIT %s|%s" % [ev["signal"], "" if t == null else db.format(IntertextValue.of_float(float(t)))])
				if signals.is_empty():
					log.append("END")
					return true
				var s := str(signals.pop_front())
				if s == "timeout":
					log.append("TIMEOUT")
					runner.timeout()
				else:
					log.append("SIGNAL " + s)
					runner.send_signal(s)
			"end":
				log.append("END" if ev["error"] == null else "ERROR " + str(ev["error"]))
				return true
	log.append("ERROR transcript too long")
	return true

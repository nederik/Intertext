extends Node
## Plays the demo story through the Dialogue autoload, the way a game does, and checks the result.
## Usage: godot --headless --path godot res://tests/demo_test.tscn


func _ready() -> void:
	var log := PackedStringArray()
	var sounds := []
	StoryApi.on_sound = func(s): sounds.append(s)
	assert(Dialogue.load_error == "", Dialogue.load_error)
	Dialogue.new_game()
	Dialogue.start()
	# Picks by text: open the door, ask who she is, give the rope, go to the stove, climb with the oil.
	var plan := ["Open the door.", "Who are you?", "Hand her the spare rope", "Sit by the stove", "Climb up with the oil can."]
	var done := false
	while not done:
		var ev := Dialogue.next_event()
		match ev["type"]:
			"line":
				log.append("%s: %s" % [ev["speaker"], ev["text"]])
			"choices":
				var picked := -1
				for o in ev["options"]:
					if picked < 0 and not plan.is_empty() and o["text"].begins_with(plan[0]):
						picked = o["index"]
				assert(picked >= 0, "no option for %s in %s" % [plan, ev["options"]])
				log.append("> " + plan.pop_front())
				Dialogue.choose(picked)
			"game":
				log.append("(waiting for %s)" % ev["name"])
				await Dialogue.event_finished
			"wait_signal":
				log.append("(waiting for signal %s)" % ev["signal"])
				Dialogue.send_signal(StoryApi.LAMP_RELIT)
			"end":
				log.append("END " + str(ev["error"]))
				done = true
	Dialogue.send_signal(StoryApi.STORM_EASED)
	var after := Dialogue.next_event()
	log.append("after storm_eased: " + str(after.get("text")))
	print("\n".join(log))
	var ok := true
	ok = check(sounds == [StoryApi.Sound.THUNDER], "play_sound got the enum value: %s" % [sounds]) and ok
	ok = check(DialogueVars.Story.trust() >= 3, "trust via DialogueVars: %d" % DialogueVars.Story.trust()) and ok
	ok = check(not DialogueVars.Story.Supplies.has(DialogueVars.Story.Supplies.ROPE), "rope was given away") and ok
	ok = check(log[-2] == "END <null>", "the story ended normally") and ok
	ok = check(str(after.get("text")).begins_with("The wind drops"), "storm_eased started After the storm") and ok
	var saved := Dialogue.save_game()
	Dialogue.load_game(JSON.parse_string(JSON.stringify(saved)))
	ok = check(DialogueVars.Story.trust() == int(saved["variables"]["trust"]["int"]), "save and load keep variables") and ok
	print("DEMO TEST " + ("PASSED" if ok else "FAILED"))
	StoryApi.on_sound = Callable()
	get_tree().quit(0 if ok else 1)


func check(cond: bool, what: String) -> bool:
	print(("ok   " if cond else "FAIL ") + what)
	return cond

extends Control
## A small dialogue box for the demo story, and an example of using the Dialogue autoload:
## start a scene, read events with next_event(), answer choices, send game signals.

const BG := Color(0.07, 0.09, 0.14)
const TEXT := Color(0.85, 0.87, 0.9)
const MUTED := Color(0.55, 0.6, 0.66)

var _log: RichTextLabel
var _choices: VBoxContainer
var _status: Label
var _bg: ColorRect
var _wait_left := 0.0


func _ready() -> void:
	_build()
	StoryApi.on_sound = _show_sound
	Dialogue.event_finished.connect(_advance)
	Dialogue.wait_finished.connect(_advance)
	Dialogue.scene_triggered.connect(func(_node): _advance())
	if Dialogue.load_error != "":
		_say("", "[color=#e07070]%s[/color]" % Dialogue.load_error)
		return
	_play()


func _exit_tree() -> void:
	StoryApi.on_sound = Callable() # a static Callable left set crashes Godot on quit


func _process(delta: float) -> void:
	if _wait_left > 0.0:
		_wait_left = maxf(_wait_left - delta, 0.0)
		_status.text = "The game waits for lamp_relit… %d s left" % ceili(_wait_left)


func _play() -> void:
	_log.clear()
	Dialogue.new_game()
	Dialogue.start()
	_advance()


## Shows events until the player has to do something.
func _advance() -> void:
	_clear_choices()
	_status.text = ""
	_wait_left = 0.0
	while true:
		var ev := Dialogue.next_event()
		match ev["type"]:
			"line":
				_say(ev["speaker"], ev["text"])
			"choices":
				for o in ev["options"]:
					_button("%d. %s" % [o["index"] + 1, o["text"]], _choose.bind(o["index"], o["text"]))
				return
			"game":
				# A waiting game event (wait_seconds): the dialogue goes on by itself (event_finished).
				_status.text = "…"
				return
			"wait_signal":
				_wait_left = 0.0 if ev["timeout"] == null else float(ev["timeout"])
				_button("Relight the lamp (send %s)" % ev["signal"], func(): Dialogue.send_signal(ev["signal"]))
				return
			"end":
				if ev["error"] != null:
					_say("", "[color=#e07070]Error: %s[/color]" % ev["error"])
				_say("", "[color=#8a94a0]— The end —[/color]")
				_button("Play again", _play)
				_button("The storm passes (send %s)" % StoryApi.STORM_EASED, func(): Dialogue.send_signal(StoryApi.STORM_EASED))
				return


func _choose(index: int, text: String) -> void:
	_say("", "[color=#8a94a0]> %s[/color]" % text)
	Dialogue.choose(index)
	_advance()


func _say(speaker: String, text: String) -> void:
	if speaker == "":
		_log.append_text(text + "\n\n")
		return
	var c = Dialogue.character(speaker)
	var color: Color = c.color if c != null else TEXT
	_log.append_text("[b][color=#%s]%s[/color][/b]  %s\n\n" % [color.to_html(false), Dialogue.speaker_name(speaker).to_upper(), text])


func _show_sound(sound: StoryApi.Sound) -> void:
	_say("", "[i][color=#8a94a0](%s)[/color][/i]" % StoryApi.Sound.keys()[sound].to_lower())
	if sound == StoryApi.Sound.THUNDER:
		var t := create_tween()
		_bg.color = Color(0.55, 0.6, 0.7)
		t.tween_property(_bg, "color", BG, 0.6)


func _button(text: String, action: Callable) -> void:
	var b := Button.new()
	b.text = text
	b.alignment = HORIZONTAL_ALIGNMENT_LEFT
	b.pressed.connect(action)
	_choices.add_child(b)


func _clear_choices() -> void:
	for c in _choices.get_children():
		c.queue_free()


func _build() -> void:
	_bg = ColorRect.new()
	_bg.color = BG
	_bg.set_anchors_preset(Control.PRESET_FULL_RECT)
	add_child(_bg)
	var margin := MarginContainer.new()
	margin.set_anchors_preset(Control.PRESET_FULL_RECT)
	for side in ["left", "right", "top", "bottom"]:
		margin.add_theme_constant_override("margin_" + side, 40)
	add_child(margin)
	var box := VBoxContainer.new()
	box.add_theme_constant_override("separation", 14)
	margin.add_child(box)
	var title := Label.new()
	title.text = "LIGHTHOUSE IN A STORM  ·  an Intertext demo"
	title.add_theme_color_override("font_color", MUTED)
	box.add_child(title)
	_log = RichTextLabel.new()
	_log.bbcode_enabled = true
	_log.scroll_following = true
	_log.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_log.add_theme_color_override("default_color", TEXT)
	_log.add_theme_font_size_override("normal_font_size", 18)
	_log.add_theme_font_size_override("bold_font_size", 18)
	_log.add_theme_font_size_override("italics_font_size", 18)
	box.add_child(_log)
	_status = Label.new()
	_status.add_theme_color_override("font_color", MUTED)
	box.add_child(_status)
	_choices = VBoxContainer.new()
	box.add_child(_choices)

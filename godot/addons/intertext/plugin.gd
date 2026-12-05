@tool
extends EditorPlugin
## The Intertext addon in the Godot editor:
## - an "Intertext" tab next to 2D, 3D, Script and AssetLib. The Intertext app is shown right inside it on Windows
##   (its window becomes part of the editor's window, the way Godot shows a running game in its Game tab) or opened
##   in its own window, as the writer prefers (Editor Settings: intertext/show_inside_editor). On Linux and macOS
##   it always gets its own window;
## - the "Dialogue" autoload that plays the exported dialogue (C# for projects with a .csproj, GDScript otherwise).
##
## The app itself is not part of the addon in the Asset Store. The tab finds an installed copy, one chosen in
## Editor Settings (intertext/app_path), the copy in bin/ of the GitHub release zip, or downloads this version's
## build from the GitHub release when the writer asks (checked against the release's SHA-256 list).

const AppPaths := preload("res://addons/intertext/runtime/app_paths.gd")
const AUTOLOAD := "Dialogue"
const GD_RUNTIME := "res://addons/intertext/runtime/dialogue.gd"
const CS_RUNTIME := "res://addons/intertext/runtime/csharp/DialogueSystem.cs"
const BIN := "res://addons/intertext/bin"
const APP_SETTING := "intertext/app_path"
const INSIDE_SETTING := "intertext/show_inside_editor"
const RELEASES := "https://github.com/nederik/Intertext/releases"
const STORY := "res://narrative/story.intertext"
const MANIFEST := "res://dialogues/manifest.json"
## Seconds to wait for a freshly started app to answer.
const START_TIMEOUT := 20.0

var _screen: VBoxContainer
var _bar_status: Label
var _detach_button: Button
## Where the app's window sits while it is shown in the tab.
var _host: Control
var _message: Label
var _message_buttons: HBoxContainer
var _status: RichTextLabel
var _app_row: HBoxContainer
var _download_button: Button
var _progress: Label
var _inside_check: CheckBox
var _http: HTTPRequest
var _http_embed: HTTPRequest
var _http_download: HTTPRequest
var _picker: EditorFileDialog

## The app's window is inside the tab (or being put there).
var _attached := false
var _starting := false
var _downloading := false
var _last_rect := Rect2()
var _last_visible := false
var _resend_in := 0.0
var _embed_pending := false


func _has_main_screen() -> bool:
	return true


func _get_plugin_name() -> String:
	return "Intertext"


func _get_plugin_icon() -> Texture2D:
	var path := "res://addons/intertext/icon.svg"
	if not ResourceLoader.exists(path):
		return null
	var image := Image.new()
	if image.load_svg_from_string(FileAccess.get_file_as_string(path), 0.16 * EditorInterface.get_editor_scale()) != OK:
		return null
	return ImageTexture.create_from_image(image)


func _enter_tree() -> void:
	var settings := EditorInterface.get_editor_settings()
	if not settings.has_setting(INSIDE_SETTING):
		settings.set_setting(INSIDE_SETTING, true)
	settings.set_initial_value(INSIDE_SETTING, true, false)
	settings.add_property_info({"name": INSIDE_SETTING, "type": TYPE_BOOL})
	if not settings.has_setting(APP_SETTING):
		settings.set_setting(APP_SETTING, "")
	settings.set_initial_value(APP_SETTING, "", false)
	settings.add_property_info({"name": APP_SETTING, "type": TYPE_STRING, "hint": PROPERTY_HINT_GLOBAL_FILE})

	_http = HTTPRequest.new()
	_http.timeout = 1.5
	add_child(_http)
	_http_embed = HTTPRequest.new()
	_http_embed.timeout = 4.0
	_http_embed.request_completed.connect(_on_embed_done)
	add_child(_http_embed)
	_http_download = HTTPRequest.new()
	_http_download.use_threads = true
	_http_download.download_chunk_size = 262144
	add_child(_http_download)
	_screen = _build_screen()
	_screen.hide()
	EditorInterface.get_editor_main_screen().add_child(_screen)
	EditorInterface.get_resource_filesystem().filesystem_changed.connect(_refresh)


func _exit_tree() -> void:
	# The editor is quitting or the plugin goes away: give the app its own window back (it closes itself if
	# nothing is unsaved), so it is never lost with the editor's window.
	if _attached:
		var info = _control_info()
		if info != null:
			_request_now(info, "release", {"closeIfSaved": true})
	var fs := EditorInterface.get_resource_filesystem()
	if fs.filesystem_changed.is_connected(_refresh):
		fs.filesystem_changed.disconnect(_refresh)
	for n in [_screen, _http, _http_embed, _http_download, _picker]:
		if n != null:
			n.queue_free()


func _make_visible(visible: bool) -> void:
	if _screen == null:
		return
	_screen.visible = visible
	if visible:
		_refresh()
		if _inside() and _app_path() != "" and not _attached:
			_attach()
	elif _attached:
		_send_embed(false)


func _enable_plugin() -> void:
	if not ProjectSettings.has_setting("autoload/" + AUTOLOAD):
		add_autoload_singleton(AUTOLOAD, CS_RUNTIME if _is_csharp_project() else GD_RUNTIME)


func _disable_plugin() -> void:
	if ProjectSettings.has_setting("autoload/" + AUTOLOAD):
		remove_autoload_singleton(AUTOLOAD)


static func _is_csharp_project() -> bool:
	for f in DirAccess.get_files_at("res://"):
		if f.get_extension() == "csproj":
			return true
	return false


## Show the app inside the tab: the writer's choice, and possible on Windows only.
func _inside() -> bool:
	return OS.get_name() == "Windows" and bool(EditorInterface.get_editor_settings().get_setting(INSIDE_SETTING))


func _set_inside(value: bool) -> void:
	EditorInterface.get_editor_settings().set_setting(INSIDE_SETTING, value)


# ---------------- the tab ----------------

func _build_screen() -> VBoxContainer:
	var scale := EditorInterface.get_editor_scale()
	var root := VBoxContainer.new()
	root.size_flags_vertical = Control.SIZE_EXPAND_FILL
	root.add_theme_constant_override("separation", 0)

	# A thin bar above the app: what is in place, and a way to have the app in its own window.
	var bar := HBoxContainer.new()
	bar.add_theme_constant_override("separation", int(8 * scale))
	var pad := MarginContainer.new()
	for side in ["left", "right"]:
		pad.add_theme_constant_override("margin_" + side, int(8 * scale))
	for side in ["top", "bottom"]:
		pad.add_theme_constant_override("margin_" + side, int(3 * scale))
	pad.add_child(bar)
	root.add_child(pad)
	_bar_status = Label.new()
	_bar_status.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_bar_status.modulate = Color(1, 1, 1, 0.7)
	_bar_status.clip_text = true
	bar.add_child(_bar_status)
	_detach_button = Button.new()
	_detach_button.flat = true
	_detach_button.text = "Use its own window"
	_detach_button.tooltip_text = "Show Intertext as a separate window from now on, instead of inside this tab"
	_detach_button.pressed.connect(_detach)
	bar.add_child(_detach_button)

	# The area the app's window covers; it shows a message and the setup while the app is not here.
	_host = PanelContainer.new()
	_host.size_flags_vertical = Control.SIZE_EXPAND_FILL
	root.add_child(_host)
	var scroll := ScrollContainer.new()
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_host.add_child(scroll)
	var center := CenterContainer.new()
	center.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	center.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.add_child(center)
	var box := VBoxContainer.new()
	box.custom_minimum_size.x = 600 * scale
	box.add_theme_constant_override("separation", int(14 * scale))
	center.add_child(box)

	var title := Label.new()
	title.text = "Intertext"
	title.add_theme_font_size_override("font_size", int(28 * scale))
	box.add_child(title)
	_message = Label.new()
	_message.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_message.modulate = Color(1, 1, 1, 0.8)
	box.add_child(_message)
	_message_buttons = HBoxContainer.new()
	_message_buttons.add_theme_constant_override("separation", int(8 * scale))
	box.add_child(_message_buttons)

	_app_row = HBoxContainer.new()
	_app_row.add_theme_constant_override("separation", int(8 * scale))
	_download_button = Button.new()
	_download_button.pressed.connect(_download)
	_app_row.add_child(_download_button)
	var choose := Button.new()
	choose.text = "Choose the app…"
	choose.pressed.connect(_choose_app)
	_app_row.add_child(choose)
	var page := Button.new()
	page.text = "Releases page"
	page.pressed.connect(func(): OS.shell_open(RELEASES))
	_app_row.add_child(page)
	box.add_child(_app_row)
	_progress = Label.new()
	_progress.modulate = Color(1, 1, 1, 0.7)
	box.add_child(_progress)

	_inside_check = CheckBox.new()
	_inside_check.text = "Show Intertext inside this tab (otherwise in its own window)"
	_inside_check.visible = OS.get_name() == "Windows"
	_inside_check.toggled.connect(func(on: bool):
		_set_inside(on)
		_refresh()
		if on and _screen.is_visible_in_tree() and _app_path() != "":
			_attach())
	box.add_child(_inside_check)

	_status = RichTextLabel.new()
	_status.bbcode_enabled = true
	_status.fit_content = true
	_status.scroll_active = false
	_status.selection_enabled = true
	box.add_child(_status)
	return root


func _set_message(text: String, buttons: Array = []) -> void:
	_message.text = text
	for c in _message_buttons.get_children():
		c.queue_free()
	for b in buttons:
		var button := Button.new()
		button.text = b[0]
		button.pressed.connect(b[1])
		_message_buttons.add_child(button)


func _refresh() -> void:
	if _status == null:
		return
	var app := _app_path()
	var asset := _platform_asset()
	_app_row.visible = app == ""
	_download_button.visible = asset != "" and not _downloading
	_download_button.text = "Download the Intertext app (%s)" % _version()
	_inside_check.set_pressed_no_signal(_inside())
	var story := FileAccess.file_exists(STORY)
	var exported := FileAccess.file_exists(MANIFEST)
	var autoload := ProjectSettings.has_setting("autoload/" + AUTOLOAD)
	var bits := PackedStringArray()
	bits.append("Story ✓" if story else "No story yet")
	bits.append("Exported ✓" if exported else "Not exported yet")
	bits.append("Dialogue autoload ✓" if autoload else "No Dialogue autoload")
	_bar_status.text = "   ·   ".join(bits)
	_detach_button.visible = _attached

	var lines := PackedStringArray()
	var ok := "[color=#8fd18f]✓[/color] "
	var todo := "[color=#e0b060]•[/color] "
	if app != "":
		lines.append(ok + "App: " + app)
	elif asset != "":
		lines.append(todo + "The Intertext app is not installed yet. Download it here (from this addon's GitHub release, about 12 MB, kept in Godot's editor data folder), install it from the Releases page, or choose where it is.")
	else:
		lines.append(todo + "The Intertext app was not found. On this system, build it from the source (npm run app:build) and choose it.")
	lines.append((ok + "Story: narrative/story.intertext") if story else (todo + "No story yet: Intertext creates narrative/story.intertext when you open it."))
	lines.append((ok + "Exported dialogue: dialogues/") if exported else (todo + "Nothing exported yet: save in Intertext (Ctrl+S)."))
	if autoload:
		lines.append(ok + "Autoload \"Dialogue\": " + str(ProjectSettings.get_setting("autoload/" + AUTOLOAD)).trim_prefix("*"))
	else:
		lines.append(todo + "No \"Dialogue\" autoload: disable and enable the Intertext plugin to add it.")
	lines.append("")
	lines.append("[color=#9aa3ad]In a game script:  [code]Dialogue.start(\"scene_name\")[/code], then [code]Dialogue.next_event()[/code] and [code]Dialogue.choose(i)[/code].")
	lines.append("Mark game code with [code]## @dialogue_function[/code], [code]## @dialogue_event[/code] and [code]## @dialogue_signal[/code] (GDScript) or the [code][Dialogue…][/code] attributes (C#).[/color]")
	_status.text = "\n".join(lines)

	if _attached or _starting or _downloading:
		return
	var about := "Write this project's dialogue in Intertext. Saving there (Ctrl+S) exports it to dialogues/, and the Dialogue autoload plays it in the game."
	if app == "":
		_set_message(about)
	elif _inside():
		_set_message(about, [["Open Intertext here", _attach]])
	else:
		_set_message(about, [["Open Intertext", _open_separately]])


# ---------------- the app inside the tab (Windows) ----------------

func _attach() -> void:
	if _starting or _attached:
		return
	var info = _control_info()
	if info != null and await _call(info, "ping", null):
		_call(info, "show_project", {"path": _project_path()}) # it may ask about unsaved work: don't wait
		_start_embedding()
		return
	var app := _app_path()
	if app == "":
		_refresh()
		return
	_starting = true
	_set_message("Starting Intertext…")
	if OS.create_process(app, ["--project", _project_path(), "--embedded"]) <= 0:
		_starting = false
		push_error("Intertext: could not start " + app)
		_refresh()
		return
	var waited := 0.0
	while waited < START_TIMEOUT:
		await get_tree().create_timer(0.3).timeout
		waited += 0.3
		info = _control_info()
		if info != null and await _call(info, "ping", null):
			_starting = false
			_start_embedding()
			return
	_starting = false
	_set_message("Intertext did not start. Try again, or use its own window.", [["Try again", _attach], ["Use its own window", _detach]])


func _start_embedding() -> void:
	_attached = true
	_last_rect = Rect2()
	_last_visible = false
	_set_message("")
	_refresh()


func _process(delta: float) -> void:
	if _downloading and _progress != null:
		var total := _http_download.get_body_size()
		var got := _http_download.get_downloaded_bytes()
		_progress.text = "Downloading… %.1f MB%s" % [got / 1048576.0, "" if total <= 0 else " of %.1f MB" % (total / 1048576.0)]
	if not _attached or _screen == null:
		return
	var visible := _screen.is_visible_in_tree()
	_resend_in -= delta
	var rect := _host.get_global_rect()
	if rect != _last_rect or visible != _last_visible or _resend_in <= 0.0:
		_send_embed(visible)


## Places the app's window over the tab's area (or hides it).
func _send_embed(visible: bool) -> void:
	if _http_embed.get_http_client_status() != HTTPClient.STATUS_DISCONNECTED:
		_embed_pending = true
		return
	var info = _control_info()
	if info == null:
		_lost()
		return
	var rect := _host.get_global_rect()
	_last_rect = rect
	_last_visible = visible
	_resend_in = 1.0
	var parent := DisplayServer.window_get_native_handle(DisplayServer.WINDOW_HANDLE, _screen.get_window().get_window_id())
	var payload := {"parent": parent, "x": rect.position.x, "y": rect.position.y, "w": rect.size.x, "h": rect.size.y, "visible": visible}
	var body := JSON.stringify({"token": info["token"], "cmd": "embed", "payload": payload})
	if _http_embed.request("http://127.0.0.1:%d/control" % int(info["port"]), ["Content-Type: application/json"], HTTPClient.METHOD_POST, body) != OK:
		_lost()


func _on_embed_done(result: int, _code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	var answer = JSON.parse_string(body.get_string_from_utf8()) if result == HTTPRequest.RESULT_SUCCESS else null
	if not (answer is Dictionary and answer.get("ok") == true):
		_lost()
		return
	if _embed_pending:
		_embed_pending = false
		_send_embed(_screen.is_visible_in_tree())


## The app closed or stopped answering.
func _lost() -> void:
	if not _attached:
		return
	_attached = false
	_embed_pending = false
	_refresh()


## "Use its own window": from now on the app opens as a separate window; the open one becomes one now.
func _detach() -> void:
	_set_inside(false)
	var info = _control_info()
	_attached = false
	if info != null:
		_call(info, "release", {"closeIfSaved": false})
	_refresh()


# ---------------- the app in its own window ----------------

func _project_path() -> String:
	return ProjectSettings.globalize_path("res://").trim_suffix("/").trim_suffix("\\")


func _open_separately() -> void:
	# An open Intertext window answers on 127.0.0.1; ask it to show this project.
	var info = _control_info()
	if info != null and await _call(info, "ping", null):
		_call(info, "show_project", {"path": _project_path()})
		return
	var app := _app_path()
	if app == "":
		_refresh()
		return
	var pid := OS.create_process(app, ["--project", _project_path()])
	if pid <= 0:
		push_error("Intertext: could not start " + app)
		return
	# A program that cannot start (e.g. a missing system library) ends at once.
	await get_tree().create_timer(3.0).timeout
	if not OS.is_process_running(pid) and _control_info() == null:
		var hint := "Intertext closed right after starting."
		if OS.get_name() == "Linux":
			hint += " On Ubuntu and Debian it needs WebKitGTK: sudo apt install libwebkit2gtk-4.1-0 (installing the .deb from the Releases page does this for you)."
		_set_message(hint, [["Try again", _open_separately]])


# ---------------- finding and downloading the app ----------------

func _version() -> String:
	var cfg := ConfigFile.new()
	if cfg.load("res://addons/intertext/plugin.cfg") != OK:
		return "0.0.0"
	return str(cfg.get_value("plugin", "version", "0.0.0"))


## The release file with the app for this system, or "" if there is none.
func _platform_asset() -> String:
	if Engine.get_architecture_name() != "x86_64":
		return ""
	match OS.get_name():
		"Windows": return "Intertext-%s-windows-portable.zip" % _version()
		"Linux": return "Intertext-%s-linux-x86_64.zip" % _version()
	return ""


static func _exe_name() -> String:
	return "intertext.exe" if OS.get_name() == "Windows" else "intertext"


func _download_dir() -> String:
	return EditorInterface.get_editor_paths().get_data_dir().path_join("intertext").path_join(_version())


## The Intertext app: chosen in Editor Settings, downloaded by this tab, in the addon's bin/ (release zip), or
## installed (Windows installer, Linux .deb).
func _app_path() -> String:
	var candidates: Array[String] = []
	var chosen := str(EditorInterface.get_editor_settings().get_setting(APP_SETTING))
	if chosen != "":
		candidates.append(chosen)
	candidates.append(_download_dir().path_join(_exe_name()))
	candidates.append(ProjectSettings.globalize_path(BIN.path_join(_exe_name())))
	match OS.get_name():
		"Windows":
			candidates.append(OS.get_environment("LOCALAPPDATA").path_join("Intertext").path_join("intertext.exe"))
		"Linux":
			candidates.append_array(["/usr/bin/intertext", "/usr/local/bin/intertext"])
	for path in candidates:
		if path != "" and FileAccess.file_exists(path):
			_make_runnable(path)
			return path
	return ""


## Files written by Godot (unzipped addon, download) lose the executable bit on Linux and macOS.
static func _make_runnable(path: String) -> void:
	if OS.get_name() == "Windows" or path.begins_with("/usr/"):
		return
	if FileAccess.get_unix_permissions(path) & 73 == 0: # no execute bit (octal 111)
		OS.execute("chmod", ["+x", path])


func _download() -> void:
	var asset := _platform_asset()
	if asset == "" or _downloading:
		return
	_downloading = true
	_set_message("Downloading the Intertext app from " + RELEASES + " …")
	_refresh()
	var error := await _fetch_app(asset)
	_downloading = false
	_progress.text = ""
	if error != "":
		_set_message("The download did not work: " + error, [["Try again", _download], ["Open the Releases page", func(): OS.shell_open(RELEASES)]])
		_refresh()
		return
	_refresh()
	if _screen.is_visible_in_tree():
		if _inside():
			_attach()
		else:
			_open_separately()


## Downloads and unpacks this version's app; "" when it worked, else what went wrong.
func _fetch_app(asset: String) -> String:
	var base := "%s/download/v%s/" % [RELEASES, _version()]
	var dir := _download_dir()
	DirAccess.make_dir_recursive_absolute(dir)

	# The checksums the release lists for its files.
	_http_download.download_file = ""
	if _http_download.request(base + "SHA256SUMS.txt") != OK:
		return "could not reach GitHub"
	var res: Array = await _http_download.request_completed
	if res[0] != HTTPRequest.RESULT_SUCCESS or res[1] != 200:
		return "no release %s was found on GitHub (HTTP %s)" % [_version(), res[1]]
	var expected := ""
	for line in res[3].get_string_from_utf8().split("\n"):
		var parts: PackedStringArray = str(line).strip_edges().split(" ", false)
		if parts.size() >= 2 and parts[parts.size() - 1].trim_prefix("*") == asset:
			expected = parts[0].to_lower()
	if expected == "":
		return "the release does not list " + asset

	var zip := dir.path_join(asset)
	_http_download.download_file = zip
	if _http_download.request(base + asset) != OK:
		return "could not start the download"
	res = await _http_download.request_completed
	_http_download.download_file = ""
	if res[0] != HTTPRequest.RESULT_SUCCESS or res[1] != 200:
		return "the download failed (HTTP %s)" % res[1]
	if FileAccess.get_sha256(zip) != expected:
		DirAccess.remove_absolute(zip)
		return "the downloaded file does not match the release's checksum, so it was deleted"

	var reader := ZIPReader.new()
	if reader.open(zip) != OK:
		return "the downloaded file could not be opened"
	for name: String in reader.get_files():
		if name.ends_with("/"):
			continue
		var target: String = dir.path_join(name)
		DirAccess.make_dir_recursive_absolute(target.get_base_dir())
		var f := FileAccess.open(target, FileAccess.WRITE)
		if f == null:
			reader.close()
			return "could not write " + target
		f.store_buffer(reader.read_file(name))
		f.close()
	reader.close()
	DirAccess.remove_absolute(zip)
	var exe := dir.path_join(_exe_name())
	if not FileAccess.file_exists(exe):
		return "the download did not contain " + _exe_name()
	_make_runnable(exe)
	return ""


# ---------------- talking to the app ----------------

## Sends one request to the open Intertext window; true if it answered "ok".
func _call(info: Dictionary, cmd: String, payload) -> bool:
	if _http.get_http_client_status() != HTTPClient.STATUS_DISCONNECTED:
		_http.cancel_request()
	var body := JSON.stringify({"token": info["token"], "cmd": cmd, "payload": payload})
	if _http.request("http://127.0.0.1:%d/control" % int(info["port"]), ["Content-Type: application/json"], HTTPClient.METHOD_POST, body) != OK:
		return false
	var res: Array = await _http.request_completed
	if res[0] != HTTPRequest.RESULT_SUCCESS:
		return false
	var answer = JSON.parse_string(res[3].get_string_from_utf8())
	return answer is Dictionary and answer.get("ok") == true


## The same, waiting for the answer (for when the editor is quitting and nothing runs afterwards).
static func _request_now(info: Dictionary, cmd: String, payload) -> bool:
	var client := HTTPClient.new()
	if client.connect_to_host("127.0.0.1", int(info["port"])) != OK:
		return false
	var deadline := Time.get_ticks_msec() + 3000
	while client.get_status() in [HTTPClient.STATUS_CONNECTING, HTTPClient.STATUS_RESOLVING]:
		client.poll()
		if Time.get_ticks_msec() > deadline:
			return false
		OS.delay_msec(2)
	if client.get_status() != HTTPClient.STATUS_CONNECTED:
		return false
	var body := JSON.stringify({"token": info["token"], "cmd": cmd, "payload": payload})
	if client.request(HTTPClient.METHOD_POST, "/control", ["Content-Type: application/json"], body) != OK:
		return false
	var response := PackedByteArray()
	while Time.get_ticks_msec() < deadline:
		client.poll()
		var status := client.get_status()
		if status == HTTPClient.STATUS_BODY:
			response.append_array(client.read_response_body_chunk())
		elif status != HTTPClient.STATUS_REQUESTING:
			break
		OS.delay_msec(2)
	var answer = JSON.parse_string(response.get_string_from_utf8())
	return answer is Dictionary and answer.get("ok") == true


## Where the open Intertext window listens (written by the app), or null.
static func _control_info() -> Variant:
	return AppPaths.control_info()


func _choose_app() -> void:
	if _picker == null:
		_picker = EditorFileDialog.new()
		_picker.file_mode = EditorFileDialog.FILE_MODE_OPEN_FILE
		_picker.access = EditorFileDialog.ACCESS_FILESYSTEM
		_picker.title = "Choose the Intertext app"
		if OS.get_name() == "Windows":
			_picker.add_filter("*.exe", "Programs")
		_picker.file_selected.connect(func(path: String):
			EditorInterface.get_editor_settings().set_setting(APP_SETTING, path)
			_refresh())
		EditorInterface.get_base_control().add_child(_picker)
	_picker.popup_file_dialog()

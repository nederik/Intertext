extends RefCounted
## Where the Intertext app keeps its settings and control.json, the same place the app itself uses:
## INTERTEXT_DATA_DIR if set (e.g. for tests), %APPDATA%\Intertext on Windows,
## ~/Library/Application Support/Intertext on macOS, $XDG_CONFIG_HOME/intertext (usually ~/.config/intertext)
## elsewhere. Used by the editor plugin and the Dialogue autoload (no class names: it loads before they exist).


static func app_data_dir() -> String:
	if OS.get_environment("INTERTEXT_DATA_DIR") != "":
		return OS.get_environment("INTERTEXT_DATA_DIR")
	match OS.get_name():
		"Windows":
			return OS.get_environment("APPDATA").path_join("Intertext")
		"macOS":
			return OS.get_environment("HOME").path_join("Library/Application Support/Intertext")
	var base := OS.get_environment("XDG_CONFIG_HOME")
	if base == "":
		base = OS.get_environment("HOME").path_join(".config")
	return base.path_join("intertext")


## Where the open Intertext window listens ({port, token, pid}), or null.
static func control_info() -> Variant:
	var path := app_data_dir().path_join("control.json")
	if not FileAccess.file_exists(path):
		return null
	var info = JSON.parse_string(FileAccess.get_file_as_string(path))
	return info if info is Dictionary and info.has("port") and info.has("token") else null

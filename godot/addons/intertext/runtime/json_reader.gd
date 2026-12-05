class_name IntertextJson
extends RefCounted
## A JSON reader that keeps integers exact. Godot's own JSON parser turns every number into a float, which
## would lose 64-bit integers; dialogue values must stay identical to the editor's playtest.

var _t: String
var _p: int
var _error: String


## Parses `text`. On a syntax error returns null and reports it with push_error.
static func parse(text: String) -> Variant:
	var r := IntertextJson.new()
	r._t = text
	r._p = 0
	r._skip()
	var v: Variant = r._value()
	r._skip()
	if r._error == "" and r._p < text.length():
		r._error = "unexpected text"
	if r._error != "":
		push_error("Intertext: JSON error at %d: %s" % [r._p, r._error])
		return null
	return v


func _skip() -> void:
	while _p < _t.length():
		var c := _t.unicode_at(_p)
		if c == 32 or c == 9 or c == 10 or c == 13:
			_p += 1
		else:
			return


func _value() -> Variant:
	if _error != "" or _p >= _t.length():
		_error = "unexpected end"
		return null
	var c := _t[_p]
	match c:
		"{": return _object()
		"[": return _array()
		"\"": return _string()
		"t":
			return _word("true", true)
		"f":
			return _word("false", false)
		"n":
			return _word("null", null)
	return _number()


func _word(w: String, v: Variant) -> Variant:
	if _t.substr(_p, w.length()) != w:
		_error = "bad literal"
		return null
	_p += w.length()
	return v


func _object() -> Dictionary:
	var d := {}
	_p += 1
	_skip()
	if _p < _t.length() and _t[_p] == "}":
		_p += 1
		return d
	while _error == "":
		_skip()
		if _p >= _t.length() or _t[_p] != "\"":
			_error = "expected a key"
			break
		var k := _string()
		_skip()
		if _p >= _t.length() or _t[_p] != ":":
			_error = "expected ':'"
			break
		_p += 1
		_skip()
		d[k] = _value()
		_skip()
		if _p < _t.length() and _t[_p] == ",":
			_p += 1
			continue
		if _p < _t.length() and _t[_p] == "}":
			_p += 1
			break
		_error = "expected ',' or '}'"
	return d


func _array() -> Array:
	var a := []
	_p += 1
	_skip()
	if _p < _t.length() and _t[_p] == "]":
		_p += 1
		return a
	while _error == "":
		_skip()
		a.append(_value())
		_skip()
		if _p < _t.length() and _t[_p] == ",":
			_p += 1
			continue
		if _p < _t.length() and _t[_p] == "]":
			_p += 1
			break
		_error = "expected ',' or ']'"
	return a


func _string() -> String:
	_p += 1
	var out := ""
	var start := _p
	while _p < _t.length():
		var c := _t[_p]
		if c == "\"":
			out += _t.substr(start, _p - start)
			_p += 1
			return out
		if c == "\\":
			out += _t.substr(start, _p - start)
			_p += 1
			var e := _t[_p]
			match e:
				"n": out += "\n"
				"t": out += "\t"
				"r": out += "\r"
				"b": out += char(8)
				"f": out += char(12)
				"u":
					var code := _t.substr(_p + 1, 4).hex_to_int()
					_p += 4
					# Surrogate pair.
					if code >= 0xD800 and code <= 0xDBFF and _t.substr(_p + 1, 2) == "\\u":
						var low := _t.substr(_p + 3, 4).hex_to_int()
						code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00)
						_p += 6
					out += char(code)
				_: out += e
			_p += 1
			start = _p
			continue
		_p += 1
	_error = "unterminated string"
	return out


func _number() -> Variant:
	var start := _p
	var is_float := false
	while _p < _t.length():
		var c := _t[_p]
		if c in "0123456789-+":
			_p += 1
		elif c in ".eE":
			is_float = true
			_p += 1
		else:
			break
	var text := _t.substr(start, _p - start)
	if text == "":
		_error = "unexpected character"
		return null
	return text.to_float() if is_float else text.to_int()

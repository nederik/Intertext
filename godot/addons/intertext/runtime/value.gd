class_name IntertextValue
extends RefCounted
## An immutable dialogue value: int, float, bool, string, node reference or list (a set of qualified
## items "list.item"). Mirrors the C# and Rust runtimes; see docs/runtime-format.md "Values".

enum Kind { INT, FLOAT, BOOL, STR, NODE, LIST }

var kind: Kind = Kind.INT
var i: int = 0
var f: float = 0.0
var b: bool = false
## String value, or the node id for NODE ("" = empty node).
var s: String = ""
## Qualified items for LIST, as dictionary keys.
var items: Dictionary = {}

static var ZERO := IntertextValue.of_int(0)


static func of_int(v: int) -> IntertextValue:
	var x := IntertextValue.new()
	x.kind = Kind.INT
	x.i = v
	return x


static func of_float(v: float) -> IntertextValue:
	var x := IntertextValue.new()
	x.kind = Kind.FLOAT
	x.f = v
	return x


static func of_bool(v: bool) -> IntertextValue:
	var x := IntertextValue.new()
	x.kind = Kind.BOOL
	x.b = v
	return x


static func of_str(v: String) -> IntertextValue:
	var x := IntertextValue.new()
	x.kind = Kind.STR
	x.s = v
	return x


static func of_node(id: String) -> IntertextValue:
	var x := IntertextValue.new()
	x.kind = Kind.NODE
	x.s = id
	return x


static func of_list(list_items) -> IntertextValue:
	var x := IntertextValue.new()
	x.kind = Kind.LIST
	for item in list_items:
		x.items[item] = true
	return x


func is_number() -> bool:
	return kind == Kind.INT or kind == Kind.FLOAT


func as_float() -> float:
	return float(i) if kind == Kind.INT else f


func truthy() -> bool:
	match kind:
		Kind.BOOL: return b
		Kind.INT: return i != 0
		Kind.FLOAT: return f != 0.0
		Kind.STR: return s.length() > 0
		Kind.LIST: return items.size() > 0
		Kind.NODE: return s != ""
	return false


## From the tagged JSON form, e.g. {"int": 5} (parsed by IntertextJson, so ints stay ints).
static func from_json(d: Dictionary) -> IntertextValue:
	if d.has("int"):
		return of_int(int(d["int"]))
	if d.has("float"):
		return of_float(float(d["float"]))
	if d.has("bool"):
		return of_bool(bool(d["bool"]))
	if d.has("str"):
		return of_str(str(d["str"]))
	if d.has("node"):
		return of_node("" if d["node"] == null else str(d["node"]))
	if d.has("list"):
		return of_list(d["list"])
	push_error("Intertext: unknown value " + str(d))
	return ZERO


## The tagged JSON form (for saving).
func to_json() -> Dictionary:
	match kind:
		Kind.INT: return {"int": i}
		Kind.FLOAT: return {"float": f}
		Kind.BOOL: return {"bool": b}
		Kind.STR: return {"str": s}
		Kind.NODE: return {"node": null if s == "" else s}
	var list := items.keys()
	list.sort()
	return {"list": list}


## A plain GDScript value for game code: int, float, bool, String (node: its id), or Array[String] (list items).
func to_variant() -> Variant:
	match kind:
		Kind.INT: return i
		Kind.FLOAT: return f
		Kind.BOOL: return b
		Kind.STR, Kind.NODE: return s
	var list: Array[String] = []
	for item in items.keys():
		list.append(item)
	list.sort()
	return list


## The dialogue value for a plain GDScript value (the result of a game function, or a value set by game code).
static func from_variant(v: Variant) -> IntertextValue:
	match typeof(v):
		TYPE_NIL: return ZERO
		TYPE_INT: return of_int(v)
		TYPE_FLOAT: return of_float(v)
		TYPE_BOOL: return of_bool(v)
		TYPE_STRING, TYPE_STRING_NAME: return of_str(str(v))
		TYPE_ARRAY, TYPE_PACKED_STRING_ARRAY: return of_list(v)
		TYPE_OBJECT:
			if v is IntertextValue:
				return v
	return of_str(str(v))


## Truncate toward zero and saturate, NaN → 0 (like Rust `as i64`).
static func saturating_to_int(d: float) -> int:
	if is_nan(d):
		return 0
	if d >= 9223372036854775807.0:
		return 9223372036854775807
	if d <= -9223372036854775808.0:
		return -9223372036854775807 - 1
	return int(d)


## Shortest decimal that reads back as `d`, without exponent (like Rust `{}` for f64): 0.1 → "0.1",
## 6.0 → "6", 1e21 → "1000000000000000000000", 1e-7 → "0.0000001".
static func format_float(d: float) -> String:
	if is_nan(d):
		return "NaN"
	if is_inf(d):
		return "inf" if d > 0 else "-inf"
	if d == 0.0:
		return "-0" if 1.0 / d < 0 else "0"
	var negative := d < 0
	# 17 significant digits (positional in Godot 4.4, scientific like "1e+21" in newer versions): find the
	# digits and where the point goes.
	var full := JSON.stringify(absf(d), "", true, true).to_lower()
	var shift := 0
	var e_at := full.find("e")
	if e_at >= 0:
		shift = full.substr(e_at + 1).to_int()
		full = full.substr(0, e_at)
	var point := full.find(".")
	var int_part := full if point < 0 else full.substr(0, point)
	var frac_part := "" if point < 0 else full.substr(point + 1)
	var digits := (int_part + frac_part).lstrip("0")
	if digits == "":
		return ("-" if negative else "") + str(absf(d))
	# Decimal exponent of the first significant digit.
	var exp10: int
	if int_part.lstrip("0") != "":
		exp10 = int_part.lstrip("0").length() - 1
	else:
		exp10 = -(frac_part.length() - frac_part.lstrip("0").length()) - 1
	exp10 += shift
	digits = digits.rstrip("0")
	for p in range(1, digits.length() + 1):
		var cand := _round_digits(digits, p)
		var e := exp10 + (1 if cand.length() > p else 0)
		var text := _place(cand.substr(0, p) if cand.length() > p else cand, e)
		if text.to_float() == absf(d):
			return ("-" if negative else "") + text
	return ("-" if negative else "") + _place(digits, exp10)


## The first `p` digits of `digits`, rounded half up (may carry into one more digit: "999" → "1000").
static func _round_digits(digits: String, p: int) -> String:
	if p >= digits.length():
		return digits
	var head := digits.substr(0, p)
	if digits.unicode_at(p) < 53: # below '5'
		return head
	var out := ""
	var carry := 1
	for k in range(p - 1, -1, -1):
		var v := head.unicode_at(k) - 48 + carry
		carry = 1 if v == 10 else 0
		out = str(v % 10) + out
	if carry == 1:
		out = "1" + out
	return out


## Digits d1d2d3… with the first one at 10^exp10, written positionally.
static func _place(digits: String, exp10: int) -> String:
	digits = digits.rstrip("0")
	if digits == "":
		return "0"
	if exp10 < 0:
		return "0." + "0".repeat(-exp10 - 1) + digits
	if exp10 + 1 >= digits.length():
		return digits + "0".repeat(exp10 + 1 - digits.length())
	return digits.substr(0, exp10 + 1) + "." + digits.substr(exp10 + 1)

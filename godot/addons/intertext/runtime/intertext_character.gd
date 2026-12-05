@tool
class_name IntertextCharacter
extends Resource
## A character of the story, kept in data/characters/<id>.tres. Intertext reads these files and writes new
## ones from its Characters panel. Get one in game code with `Dialogue.character(id)`.

## The id used in the story (lowercase, no spaces).
@export var id := ""
## The name shown in the dialogue box.
@export var display_name := ""
## The player character.
@export var is_main := false
## Colour of the name in the dialogue box.
@export var color := Color.WHITE
## Optional portrait.
@export var portrait: Texture2D

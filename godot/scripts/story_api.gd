class_name StoryApi
extends RefCounted
## What the story can use from the game. Intertext finds these by the `## @dialogue_…` tags when it opens the
## project: game functions return values to the story, game events are commands the story sends to the game,
## and game signals are sent by the game to the story.

enum Sound { THUNDER, WAVES, GULLS }

## Set by the demo scene: shows a sound (the demo has no audio files).
static var on_sound: Callable


## Two six-sided dice, for skill checks.
## @dialogue_function roll_2d6
static func roll_2d6() -> int:
	return randi_range(1, 6) + randi_range(1, 6)


## Plays a sound effect; the dialogue goes on at once.
## @dialogue_event play_sound
static func play_sound(sound: Sound) -> void:
	if on_sound.is_valid():
		on_sound.call(sound)


## Pauses the dialogue for a moment.
## @dialogue_event wait_seconds wait
static func wait_seconds(seconds: float) -> void:
	await Engine.get_main_loop().create_timer(seconds).timeout


## The player relit the lamp.
## @dialogue_signal
const LAMP_RELIT := "lamp_relit"

## The storm is over; starts the "After the storm" scene.
## @dialogue_signal
const STORM_EASED := "storm_eased"

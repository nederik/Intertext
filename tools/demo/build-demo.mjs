// Builds the demo story "Lighthouse in a storm" into godot/narrative/story.intertext.
// Usage: node tools/demo/build-demo.mjs
// Re-running replaces the story file; hand placements (node.ui) made in Intertext are kept.
//
// What the demo shows: dialogue scenes and choices, a character conversation (call and return),
// variables and a list, text that changes on each visit, a game event that plays a sound, a game event
// that waits, a Wait for signal node with a time limit, a Random node, a skill check with dice, a story
// function, a scene started by a signal, and an ending picked by a condition.

import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const output = join(here, '..', '..', 'godot', 'narrative', 'story.intertext')
const previous = existsSync(output) ? JSON.parse(readFileSync(output, 'utf8')) : null
const keptUi = new Map((previous?.nodes ?? []).filter((n) => n.ui).map((n) => [n.id, n.ui]))

// ---------- tiny builders ----------
const T = (v) => ({ t: 'text', v })
const X = (e) => ({ t: 'expr', e })
const IF = (c, then, els = []) => ({ t: 'cond', c, then, else: els })
const VARY = (kind, key, items) => ({ t: 'vary', kind, key, items: items.map((i) => (typeof i === 'string' ? [T(i)] : i)) })
const v = (name) => ({ var: name })
const i = (n) => ({ lit: { int: n } })
const s = (x) => ({ lit: { str: x } })
const b = (x) => ({ lit: { bool: x } })
const f = (x) => ({ lit: { float: x } })
const items = (...xs) => ({ lit: { list: xs } })
const bin = (op, a, c) => ({ bin: op, a, b: c })
const call = (fn, ...args) => ({ call: fn, args })
const tags = (...kv) => kv.map((x) => ({ key: x.split(':')[0], value: x.split(':')[1] }))
const text = (t) => (Array.isArray(t) ? t : [T(t)])
const say = (who, t, extra = {}) => ({ speaker: who ? { kind: 'char', id: who } : { kind: 'none' }, text: text(t), tags: [], ...extra })
const narr = (t, extra = {}) => say(null, t, extra)
const ch = (id, shown, to, extra = {}) => ({ id, shown: text(shown), after: [], sticky: false, cond: null, fallback: false, to, ...extra })
const block = (id, title, lines, o = {}) => ({
  id, name: o.name ?? id, title, type: 'block', lines, choices: o.choices ?? [], includes: o.includes ?? [], next: o.next ?? null, params: [],
  ...(o.note ? { note: o.note } : {}), ...(o.character ? { character: o.character } : {}), ...(o.trigger ? { trigger: o.trigger } : {}),
})
const set = (id, title, ops, next, note) => ({ id, name: id, title, type: 'set', ops: ops.map(([target, op, value]) => ({ target, op, value })), next, ...(note ? { note } : {}) })
const cond = (id, title, branches, els, note) => ({ id, name: id, title, type: 'condition', branches: branches.map(([c, to]) => ({ cond: c, to })), else: els, ...(note ? { note } : {}) })
const event = (id, title, commands, next, note) => ({ id, name: id, title, type: 'event', commands, next, ...(note ? { note } : {}) })

const nodes = []
const add = (...n) => nodes.push(...n)

// ---------- characters (also in data/characters/*.tres, which Intertext reads) ----------
const characters = [
  { id: 'edda', displayName: 'Edda', isMain: true, color: [0.55, 0.85, 0.72, 1], portrait: null },
  { id: 'rook', displayName: 'Rook', isMain: false, color: [0.94, 0.72, 0.4, 1], portrait: null },
]

// ---------- variables and lists ----------
// Folders (category) appear in the Variables panel. Skills, Difficulty and the Checks variables are what the
// editor's skill checks are built from: a choice tagged "[Perception · Medium]" throws the dice for it.
const variables = [
  { name: 'trust', value: { int: 0 }, note: 'How much Rook trusts Edda', category: 'Story' },
  { name: 'knows_courier', value: { bool: false }, note: 'Edda saw the courier satchel through the window', category: 'Story' },
  { name: 'perception', value: { int: 3 }, category: 'Skills' },
  { name: 'DC_EASY', value: { int: 7 }, const: true, category: 'Difficulty' },
  { name: 'DC_MEDIUM', value: { int: 9 }, const: true, category: 'Difficulty' },
  { name: 'DC_HARD', value: { int: 11 }, const: true, category: 'Difficulty' },
  { name: 'success', value: { bool: false }, note: 'Result of the last skill check', category: 'Checks' },
  { name: 'last_roll', value: { int: 0 }, note: 'Last 2d6 roll', category: 'Checks' },
  { name: 'last_total', value: { int: 0 }, note: 'Last roll + skill', category: 'Checks' },
]
const lists = [{ name: 'supplies', items: ['oil', 'matches', 'rope'], initial: ['oil', 'rope'], category: 'Story' }]

// ---------- story function: 2d6 + skill >= difficulty; double six always succeeds, double one always fails ----------
add(
  { id: 'fn_check', name: 'check', title: 'Skill check (2d6 + skill)', type: 'function', params: [{ name: 'skill' }, { name: 'difficulty' }], next: 'fc_roll',
    note: 'Story function used by every skill check. roll_2d6 is a game function (StoryApi.roll_2d6 in GDScript); in playtests it uses the stand-in value from the Functions tab.' },
  set('fc_roll', 'Roll the dice', [['last_roll', '=', { gcall: 'roll_2d6', args: [] }], ['last_total', '=', bin('+', v('last_roll'), v('skill'))]], 'fc_decide'),
  cond('fc_decide', 'Critical? High enough?', [[bin('==', v('last_roll'), i(12)), 'fc_yes'], [bin('==', v('last_roll'), i(2)), 'fc_no'], [bin('>=', v('last_total'), v('difficulty')), 'fc_yes']], 'fc_no'),
  { id: 'fc_yes', name: 'fc_yes', title: 'success', type: 'return', value: b(true) },
  { id: 'fc_no', name: 'fc_no', title: 'failure', type: 'return', value: b(false) },
)

// The line the editor shows as a dice card: "[PERCEPTION · Medium 9] Roll 7 + 3 = 10 → SUCCESS".
const diceLine = (label, skill, dcName, dcLabel) =>
  narr([
    T(`[${label} · ${dcLabel} `), X(v(dcName)), T('] Roll '), X(v('last_roll')), T(' + '), X(v(skill)), T(' = '), X(v('last_total')), T(' → '),
    IF(bin('==', v('last_roll'), i(12)), [T('CRITICAL SUCCESS (double six)')], [IF(bin('==', v('last_roll'), i(2)), [T('CRITICAL FAILURE (double one)')], [IF(v('success'), [T('SUCCESS')], [T('FAILURE')])])]),
  ])

// ---------- scene: the storm (start) ----------
add(
  block('d_storm', 'The storm', [
    narr('Midnight. The storm has been throwing the sea at the lighthouse for hours.', { tags: tags('sound:storm', 'light:dim') }),
    narr('Edda counts the seconds between lightning and thunder, ', { glue: true }),
    narr('the way her father taught her.'),
  ], { name: 'storm', next: 'd_thunder', note: 'Start of the demo. The second line has "join with next", so the game shows the two as one line.' }),
  event('d_thunder', 'Thunder', [{ name: 'play_sound', args: [s('THUNDER')], wait: false }], 'd_knock',
    'Game event: the game plays the sound (StoryApi.play_sound). It does not wait, so the dialogue goes straight on.'),
  block('d_knock', 'A knock below', [
    narr([T('Someone is pounding on the door downstairs. '), VARY('shuffle', 'v_knock', ['Three blows, then silence.', 'Fists, not a knocker.', 'Hard enough to shake the frame.'])]),
  ], {
    choices: [
      ch('k_look', '[Perception · Medium] Look through the window first.', 'd_look_roll'),
      ch('k_hide', 'Pretend nobody is home.', 'd_hide', { sticky: true, cond: bin('<', { visits: 'd_hide' }, i(2)) }),
      ch('k_open', 'Open the door.', 'd_meet_rook', { sticky: true }),
    ],
    note: 'Hub. The Perception choice throws the dice (once only); hiding works twice; opening the door moves on.',
  }),
)

// Skill check on a choice: roll → result line → did it pass?
add(
  set('d_look_roll', 'Perception check (Medium)', [['success', '=', call('fn_check', v('perception'), v('DC_MEDIUM'))]], 'd_look_result'),
  block('d_look_result', 'Perception result', [diceLine('PERCEPTION', 'perception', 'DC_MEDIUM', 'Medium')], { next: 'd_look_pass' }),
  cond('d_look_pass', 'Did Perception pass?', [[v('success'), 'd_look_ok']], 'd_look_fail'),
  block('d_look_ok', 'Perception: success', [
    narr('Through the salt-crusted glass: one figure, soaked, a courier\'s satchel held tight against the rain.'),
  ], { next: 'd_look_learn' }),
  set('d_look_learn', 'Edda knows', [['knows_courier', '=', b(true)]], 'd_knock'),
  block('d_look_fail', 'Perception: failure', [narr('Rain smears the window. A shape, maybe two. You cannot tell.')], { next: 'd_knock' }),
)

// Random reaction while Edda hides.
add(
  { id: 'd_hide', name: 'd_hide', title: 'Who gives up first?', type: 'random', noRepeat: true,
    branches: [{ weight: i(2), to: 'd_hide_louder' }, { weight: i(1), to: 'd_hide_voice' }],
    note: 'Random node: twice as likely to knock louder. "No repeat" avoids the same reaction twice in a row.' },
  block('d_hide_louder', 'Louder', [narr('The knocking stops. Then it starts again, louder.')], { next: 'd_knock' }),
  block('d_hide_voice', 'A voice', [say('rook', 'I can see your light! Please!')], { next: 'd_knock' }),
)

// Meeting Rook: call the character conversation, then on to the lamp.
add(
  { id: 'd_meet_rook', name: 'd_meet_rook', title: 'Talk to Rook', type: 'call', target: 'n_rook', args: [], next: 'd_lamp_out',
    note: 'Call and return: Rook\'s conversation runs, ends at its Return node and comes back here.' },
)

// ---------- character conversation: Rook ----------
add(
  block('n_rook', 'Rook', [
    narr('A young courier stumbles in, water pouring from her coat.', { tags: tags('sound:waves') }),
    say('rook', [VARY('sequence', 'v_rook_greet', ['Thank you. I thought the sea would have me.', 'Still here. Still grateful.'])]),
  ], { name: 'rook', character: 'rook', next: 'd_rook_menu', note: 'Conversation entry of Rook. The game can start it by name ("rook") at any time.' }),
  block('d_rook_menu', 'Rook: what to ask?', [], {
    choices: [
      ch('r_who', 'Who are you?', 'd_rook_who'),
      ch('r_courier', 'You carry letters. What is so urgent tonight?', 'd_rook_courier', { cond: v('knows_courier') }),
      ch('r_rope', 'Hand her the spare rope to tie her boat.', 'd_rook_rope', { cond: bin('has', v('supplies'), items('supplies.rope')) }),
      ch('r_done', 'Sit by the stove. Get warm.', 'n_rook_return', { sticky: true }),
    ],
    note: 'The courier question only shows if the Perception check passed; the rope only while it is in the supplies list.',
  }),
  block('d_rook_who', 'Who she is', [say('rook', 'Rook. I carry the mail between the islands. Usually in better weather.')], { next: 'd_rook_trust' }),
  set('d_rook_trust', 'Trust +1', [['trust', '+=', i(1)]], 'd_rook_menu'),
  block('d_rook_courier', 'The letter', [
    say('rook', 'A letter for the harbour master. It cannot wait for morning.'),
    say('edda', 'Then it will wait by my stove until the sea lets you go.'),
  ], { next: 'd_rook_trust2' }),
  set('d_rook_trust2', 'Trust +2', [['trust', '+=', i(2)]], 'd_rook_menu'),
  block('d_rook_rope', 'The rope', [say('rook', 'You would give me your rope? Out here?')], { next: 'd_rook_rope_used' }),
  set('d_rook_rope_used', 'Rope given, trust +1', [['supplies', '-=', items('supplies.rope')], ['trust', '+=', i(1)]], 'd_rook_menu'),
  { id: 'n_rook_return', name: 'rook_return', title: 'Back to the caller', type: 'return' },
)

// ---------- the lamp: a game event that waits, then wait for the game's signal with a time limit ----------
add(
  block('d_lamp_out', 'The lamp goes out', [
    narr('A gust howls through the tower. Above you, the great lamp sputters and dies.', { tags: tags('light:dark') }),
    say('rook', 'Your light! Ships will hit the rocks!'),
  ], {
    choices: [
      ch('l_oil', 'Climb up with the oil can.', 'd_climb', { cond: bin('has', v('supplies'), items('supplies.oil')) }),
      ch('l_wait', 'Wait for the wind to drop.', 'd_ending'),
    ],
  }),
  event('d_climb', 'Climb the stairs', [{ name: 'wait_seconds', args: [f(1.5)], wait: true }], 'd_relight',
    'A game event that waits: the dialogue pauses until the game says the 1.5 seconds are over.'),
  { id: 'd_relight', name: 'd_relight', title: 'Relight the lamp', type: 'waitSignal', signal: 'lamp_relit', timeout: 20, next: 'd_lamp_on', timeoutNext: 'd_lamp_fail',
    note: 'The game sends lamp_relit when the player relights the lamp (a small minigame, say). After 20 seconds the time-out path is taken.' },
  block('d_lamp_on', 'The beam returns', [narr('The beam swings out over the water again. Far off, a ship\'s horn answers.', { tags: tags('light:bright') })], { next: 'd_lamp_trust' }),
  set('d_lamp_trust', 'Trust +1', [['trust', '+=', i(1)]], 'd_ending'),
  block('d_lamp_fail', 'Too slow', [narr('The wick will not catch. Your hands are shaking too much.')], { next: 'd_ending' }),
)

// ---------- ending: picked by a condition ----------
add(
  cond('d_ending', 'Which ending?', [[bin('>=', v('trust'), i(3)), 'd_end_dawn']], 'd_end_alone', 'Rook stays if she trusts Edda enough.'),
  block('d_end_dawn', 'Ending: at dawn', [
    say('rook', 'When this is over, I am bringing you the first letter of the season.'),
    narr([T('Dawn finds the two of you asleep by the stove. You made '), X({ turns: true }), T(' choices tonight.')]),
  ], { next: 'd_end' }),
  block('d_end_alone', 'Ending: alone', [
    narr('At first light Rook is gone. A wet coin sits on the table where her satchel was.'),
  ], { next: 'd_end' }),
  { id: 'd_end', name: 'd_end', title: 'End of the demo', type: 'end' },
)

// ---------- a scene the game starts with a signal ----------
add(
  block('d_after_storm', 'After the storm', [
    narr('The wind drops all at once. Gulls settle back onto the rocks.', { tags: tags('sound:waves', 'light:bright') }),
    narr([T('In the supplies cupboard: '), X(v('supplies')), T('.')]),
  ], { name: 'after_storm', trigger: 'storm_eased', next: 'd_after_end',
    note: 'Starts when the game sends storm_eased (queued if another conversation is running).' }),
  { id: 'd_after_end', name: 'd_after_end', title: 'End', type: 'end' },
)

// ---------- write ----------
for (const n of nodes) if (keptUi.has(n.id)) n.ui = keptUi.get(n.id)
const project = {
  generator: 'Intertext',
  kind: 'project',
  version: 1,
  start: 'd_storm',
  characters,
  variables,
  lists,
  gameFunctions: [{ name: 'roll_2d6', params: [], returns: 'int', mock: { kind: 'range', min: 2, max: 12 } }],
  gameEvents: [],
  gameSignals: [],
  gameChoices: [],
  tagTemplates: [
    { key: 'sound', values: ['storm', 'thunder', 'waves'] },
    { key: 'light', values: ['dim', 'dark', 'bright'] },
  ],
  nodes,
  groups: [],
  notes: [],
  exportManifest: { files: [], assets: [] },
  seq: 100,
}
writeFileSync(output, JSON.stringify(project, null, 2) + '\n')
console.log(`demo: ${nodes.length} nodes, ${variables.length} variables, ${lists.length} list -> ${output}`)

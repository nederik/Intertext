// The story's editing rules, from Rust (intertext-core, built to WebAssembly by `npm run build:wasm`).
// The MCP server runs the same code, so the window and Claude edit the story the same way.
//
// Edits work inside `useStore.edit` recipes: the project goes to Rust as JSON, and only the parts that
// changed come back into the draft. Unchanged nodes keep their identity (geometry cache, undo patches).

import { current, isDraft, type Draft } from 'immer'
import init, * as wasm from '../core-wasm/pkg/intertext_wasm'
import type { Choice, DNode, NodeType, Project, Token } from './types'

/** Loads the WebAssembly module. Must finish before anything below is used. */
export async function initCore() {
  await init()
}

type AnyProject = Project | Draft<Project>

const plain = (p: AnyProject): Project => (isDraft(p) ? (current(p) as Project) : (p as Project))

// One JSON text per finished project object: several questions about it serialize it once. Plain
// copies taken from a draft are new objects each time, so caching them costs nothing.
const texts = new WeakMap<object, string>()
function textOf(p: AnyProject): string {
  if (isDraft(p)) return JSON.stringify(current(p))
  let t = texts.get(p)
  if (t === undefined) {
    t = JSON.stringify(p)
    texts.set(p, t)
  }
  return t
}

type EditOp =
  | { op: 'makeNode'; type: NodeType; title: string }
  | { op: 'newChoice'; label: string }
  | { op: 'newId'; prefix: string }
  | { op: 'copyNodes'; nodes: DNode[] }
  | { op: 'deleteNodes'; ids: string[] }
  | { op: 'setPort'; node: string; port: string; to: string | null }
  | { op: 'followPlacement'; leader: string; follower: string }
  | { op: 'setCheck'; node: string; choice: string; skill: string; difficulty: string }
  | { op: 'removeCheck'; node: string; choice: string }
  | { op: 'setDice'; node: string; line: number; skill: string; difficulty: string }
  | { op: 'addPassive'; node: string; before: boolean }
  | { op: 'wirePassive'; node: string; line: number }
  | { op: 'setPassive'; node: string; line: number; skill: string; difficulty: string | null; once: boolean }
  | { op: 'removePassive'; node: string; line: number }
  | { op: 'renameVariable'; from: string; to: string }

/** Runs an edit in Rust and writes what changed back into `d` (a draft inside `edit`). */
function runEdit<T>(d: AnyProject, op: EditOp): T {
  const base = plain(d)
  const out = JSON.parse(wasm.edit(textOf(base), JSON.stringify(op))) as { project: Project; value: T }
  syncInto(d as Project, base, out.project)
  return out.value
}

const same = (a: unknown, b: unknown) => a === b || JSON.stringify(a) === JSON.stringify(b)

function syncInto(d: Project, base: Project, next: Project) {
  const dr = d as unknown as Record<string, unknown>
  const b = base as unknown as Record<string, unknown>
  const n = next as unknown as Record<string, unknown>
  for (const k of Object.keys(n)) {
    if (k === 'nodes') continue
    if (!same(b[k], n[k])) dr[k] = n[k]
  }
  for (const k of Object.keys(b)) if (!(k in n) && b[k] !== undefined) delete dr[k]
  const old = base.nodes
  const nn = next.nodes
  if (old.length === nn.length && nn.every((x, i) => x.id === old[i].id)) {
    nn.forEach((x, i) => {
      if (!same(old[i], x)) d.nodes[i] = x
    })
    return
  }
  const at = new Map(old.map((x, i) => [x.id, i]))
  d.nodes = nn.map((x) => {
    const i = at.get(x.id)
    return i !== undefined && same(old[i], x) ? d.nodes[i] : x
  })
}

function query<T>(p: AnyProject | null, q: Record<string, unknown>): T {
  return JSON.parse(wasm.query(p ? textOf(p) : 'null', JSON.stringify(q))) as T
}

// ---------------- edits (call inside `edit`) ----------------
// The ones without a result return nothing: an `edit` recipe that returns a value replaces the project.

/** A new node with the editor's starting content. Not added yet: push it yourself. */
export const makeNode = (p: AnyProject, type: NodeType, title = ''): DNode => runEdit(p, { op: 'makeNode', type, title })

/** A new choice for a dialogue block. Not added yet. */
export const newChoice = (p: AnyProject, label = 'New choice'): Choice => runEdit(p, { op: 'newChoice', label })

/** A new id from the project's counter (`v` for variation keys, `g` for groups, …). */
export const newId = (p: AnyProject, prefix = 'n'): string => runEdit(p, { op: 'newId', prefix })

/** Adds copies of `nodes` (see `edit::copy_nodes`); returns the new id of every original id. */
export const copyNodes = (p: AnyProject, nodes: DNode[]): Map<string, string> =>
  new Map(runEdit<[string, string][]>(p, { op: 'copyNodes', nodes }))

/** Removes nodes and clears every reference to them. */
export function deleteNodes(p: AnyProject, ids: Iterable<string>): void {
  runEdit(p, { op: 'deleteNodes', ids: [...ids] })
}

/** Points port `port` of node `node` at `to` (null cuts it). */
export function setPort(p: AnyProject, node: string, port: string, to: string | null): void {
  runEdit(p, { op: 'setPort', node, port, to })
}

/** Gives node `follower` the hand placement of `leader` (unless it has its own), so a node added to a
 *  moved one appears next to it. */
export function followPlacement(p: AnyProject, leader: string, follower: string): void {
  runEdit(p, { op: 'followPlacement', leader, follower })
}

/** Gives a choice a skill check (or changes it): the tag in its text and the dice nodes together. */
export function setCheck(p: AnyProject, node: string, choice: string, skill: string, difficulty: string): void {
  runEdit(p, { op: 'setCheck', node, choice, skill, difficulty })
}

/** Takes a choice's skill check away, with the dice nodes nothing else uses. */
export function removeCheck(p: AnyProject, node: string, choice: string): void {
  runEdit(p, { op: 'removeCheck', node, choice })
}

/** Rewrites variable or list `from` to `to` wherever the story uses it (not the entry itself). */
export function renameVariable(p: AnyProject, from: string, to: string): void {
  runEdit(p, { op: 'renameVariable', from, to })
}

/** A copy of the project with every missing field filled in. */
export function normalizeProject(p: Project): Project {
  return (JSON.parse(wasm.edit(JSON.stringify(p), '{"op":"normalize"}')) as { project: Project }).project
}

// ---------------- questions ----------------

export const slug = (text: string): string => query(null, { q: 'slug', text })

/** `base`, or `base_2`, `base_3`, … if another node (not `except`) has that name. */
export const uniqueName = (p: AnyProject, base: string, except?: string): string => query(p, { q: 'uniqueName', base, except })

/** Remembers an answer per project object (projects are never changed in place outside a draft). */
function perProject<T>(ask: (p: Project) => T): (p: Project) => T {
  const memo = new WeakMap<Project, T>()
  return (p) => {
    if (isDraft(p)) return ask(p)
    let v = memo.get(p)
    if (v === undefined) {
      v = ask(p)
      memo.set(p, v)
    }
    return v
  }
}

export interface CoreRegion {
  root: string
  kind: 'scene' | 'conversation' | 'function'
  nodes: string[]
}

/** Scenes, character conversations and functions with the nodes that belong to each. */
export const coreRegions = perProject((p): CoreRegion[] => query(p, { q: 'storyRegions' }))

/** Ids of the dialogue scenes (blocks nothing leads into, plus the start), start first. */
export const sceneIds = perProject((p): string[] => query(p, { q: 'dialogueScenes' }))

/** Every node that reads or writes variable or list `name`. */
export const nodesUsingVariable = (p: Project, name: string): string[] => query(p, { q: 'nodesUsingVariable', name })

/** Ids of the nodes that point at `id` (arrows, includes, calls). */
export const referencesTo = (p: Project, id: string): string[] => query(p, { q: 'referencesTo', id })

/** A skill or difficulty of a check: variable name, how the tag writes it, its value. */
export interface CheckPart {
  name: string
  label: string
  value: number
}

/** The skill check on a choice. `text` is the choice's text without the tag, `prefix` the tag. */
export interface SkillCheck {
  skill: string
  difficulty: string
  prefix: string
  text: Token[]
  /** Whether nodes throwing the dice for it were found. */
  wired: boolean
}

/** What checks can be made of; null when the project has no check function, skills or difficulties. */
export const checkOptions = perProject((p): { skills: CheckPart[]; difficulties: CheckPart[] } | null => query(p, { q: 'checkOptions' }))

/** The skill checks of block `id`'s choices, by choice id. */
export const choiceChecks = (p: Project, id: string): Record<string, SkillCheck> => query(p, { q: 'checks', id })

/** A dice result line, shown as a card. `preview` is how it reads, with the rolled numbers left open. */
export interface DiceLine {
  skill: string
  difficulty: string
  preview: string
  /** Whether the dice node leading here was found. */
  wired: boolean
}

/** The dice result lines of block `id`, by line index. */
export const diceLines = (p: Project, id: string): Record<string, DiceLine> => query(p, { q: 'diceLines', id })

/** Changes a check from its result card: roll, line and choice tags together. */
export function setDice(p: AnyProject, node: string, line: number, skill: string, difficulty: string): void {
  runEdit(p, { op: 'setDice', node, line, skill, difficulty })
}

/** A line with a passive tag. `text` is the line without the tag, `prefix` the tag. */
export interface PassiveLine {
  skill: string
  /** From the condition leading to the block; null when there is none. */
  difficulty: string | null
  prefix: string
  text: Token[]
  /** Shown only the first time. */
  once: boolean
}

/** What passive checks can be made of; null when the project has no passive function, skills or difficulties. */
export const passiveOptions = perProject((p): { skills: CheckPart[]; difficulties: CheckPart[] } | null => query(p, { q: 'passiveOptions' }))

/** Where a new passive check can go around block `id`; null when nowhere. */
export const passiveSpots = (p: Project, id: string): { before: boolean; after: boolean } | null => query(p, { q: 'passiveSpots', id })

/** The passive tags of block `id`'s lines, by line index. */
export const passives = (p: Project, id: string): Record<string, PassiveLine> => query(p, { q: 'passives', id })

/** Builds a passive check before or after a block; returns the id of the block for the noticed line. */
export const addPassive = (p: AnyProject, node: string, before: boolean): string => runEdit(p, { op: 'addPassive', node, before })

/** Builds the missing condition in front of a block that only has the passive tag. */
export function wirePassive(p: AnyProject, node: string, line: number): void {
  runEdit(p, { op: 'wirePassive', node, line })
}

/** Changes a passive check: tag and condition together. */
export function setPassive(p: AnyProject, node: string, line: number, skill: string, difficulty: string | null, once: boolean): void {
  runEdit(p, { op: 'setPassive', node, line, skill, difficulty, once })
}

/** Takes a passive check away; a written line stays and is then always shown. */
export function removePassive(p: AnyProject, node: string, line: number): void {
  runEdit(p, { op: 'removePassive', node, line })
}

/** Whether "join with next" on the last line of block `id` can ever meet another line. */
export const joinsOnward = (p: Project, id: string): boolean => query(p, { q: 'joinsOnward', id })

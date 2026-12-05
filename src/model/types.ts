// Project model. Node shapes match the runtime format (docs/runtime-format.md) plus editor-only
// fields (`title`, `character`, `note`) that the exporter strips.

export type Value =
  | { int: number }
  | { float: number }
  | { bool: boolean }
  | { str: string }
  | { node: string | null }
  | { list: string[] }

export type ValueType = 'int' | 'float' | 'bool' | 'str' | 'node' | 'list'

export type BinOp =
  | '+' | '-' | '*' | '/' | '%'
  | '==' | '!=' | '<' | '<=' | '>' | '>='
  | 'and' | 'or' | 'has' | 'hasnt'

export type Expr =
  | { lit: Value }
  | { var: string }
  | { un: 'not' | 'neg'; a: Expr }
  | { bin: BinOp; a: Expr; b: Expr }
  | { fn: string; args: Expr[] }
  | { visits: string }
  | { turnsSince: string }
  | { turns: true }
  | { choiceCount: { node: string; choice: string } }
  | { call: string; args: Expr[] }
  | { gcall: string; args: Expr[] }
  /** How many times the game sent a signal (int). */
  | { signalCount: string }

export type VaryKind = 'sequence' | 'cycle' | 'once' | 'shuffle'

export type Token =
  | { t: 'text'; v: string }
  | { t: 'expr'; e: Expr }
  | { t: 'cond'; c: Expr; then: Token[]; else: Token[] }
  | { t: 'vary'; kind: VaryKind; key: string; items: Token[][] }

export type Speaker = { kind: 'none' } | { kind: 'char'; id: string } | { kind: 'var'; name: string }

export interface Tag {
  key: string
  value: string
}

export interface Line {
  speaker: Speaker
  text: Token[]
  tags: Tag[]
  glue?: boolean
}

export interface Choice {
  id: string
  shown: Token[]
  after: Token[]
  sticky?: boolean
  cond?: Expr | null
  fallback?: boolean
  /** node id, '@back' or null */
  to: string | null
}

export interface Param {
  name: string
  ref?: boolean
}

interface NodeBase {
  id: string
  name: string
  title?: string
  note?: string
  /** Character conversation entry (call-and-return). */
  character?: string
  /** Manual nudge relative to the automatic layout (editor only). */
  ui?: { dx: number; dy: number }
}

export interface BlockNode extends NodeBase {
  type: 'block'
  lines: Line[]
  choices: Choice[]
  includes: string[]
  next: string | null
  params: Param[]
  /** Scenes only: the game signal that starts this scene. */
  trigger?: string
}

export interface SetOp {
  target: string
  op: '=' | '+=' | '-=' | '*=' | '/=' | '%='
  value: Expr
}

export interface SetNode extends NodeBase {
  type: 'set'
  ops: SetOp[]
  next: string | null
}

export interface ConditionNode extends NodeBase {
  type: 'condition'
  branches: { cond: Expr; to: string | null }[]
  else: string | null
}

export interface SwitchNode extends NodeBase {
  type: 'switch'
  value: Expr
  cases: { match: Expr; to: string | null }[]
  default: string | null
}

export interface CallNode extends NodeBase {
  type: 'call'
  target: string | null
  args: Expr[]
  next: string | null
}

export interface ReturnNode extends NodeBase {
  type: 'return'
  value?: Expr | null
}

export interface JumpVarNode extends NodeBase {
  type: 'jumpVar'
  var: string
}

export interface EndNode extends NodeBase {
  type: 'end'
}

export interface FunctionNode extends NodeBase {
  type: 'function'
  params: Param[]
  next: string | null
}

/** One command of a game event node: the game runs `name(args)`; `wait` pauses the dialogue until it is done. */
export interface EventCommand {
  name: string
  args: Expr[]
  wait: boolean
}

export interface EventNode extends NodeBase {
  type: 'event'
  commands: EventCommand[]
  next: string | null
}

/** Weighted random branch: each branch's weight is an expression (a number, usually). */
export interface RandomNode extends NodeBase {
  type: 'random'
  branches: { weight: Expr; to: string | null }[]
  /** Don't pick the same branch twice in a row (while another branch can win). */
  noRepeat?: boolean
}

/** Pauses until the game sends `signal`; with `timeout` (seconds) the `timeoutNext` exit is taken when time runs out. */
export interface WaitSignalNode extends NodeBase {
  type: 'waitSignal'
  signal: string
  timeout: number | null
  next: string | null
  timeoutNext: string | null
}

export type DNode =
  | BlockNode
  | SetNode
  | ConditionNode
  | SwitchNode
  | CallNode
  | ReturnNode
  | JumpVarNode
  | EndNode
  | FunctionNode
  | EventNode
  | RandomNode
  | WaitSignalNode

export type NodeType = DNode['type']

export interface Character {
  id: string
  displayName: string
  isMain: boolean
  color: [number, number, number, number]
  portrait?: string | null
}

export interface Variable {
  name: string
  value: Value
  const?: boolean
  note?: string
  /** Folder in the Variables panel (and nested class in DialogueVars.cs). */
  category?: string
  /** Scene-local: the scene / conversation (root node id) it belongs to; resets when that scene starts. */
  scene?: string
}

export interface ListDecl {
  name: string
  items: string[]
  initial: string[]
  category?: string
}

export type Mock = { kind: 'fixed'; value: Value } | { kind: 'range'; min: number; max: number }

export interface GameFunction {
  name: string
  params: string[]
  returns: string
  file?: string
  mock: Mock
}

/** A game event command found in the Godot project's code (`## @dialogue_event` or `[DialogueEvent]`). */
export interface GameEventParam {
  name: string
  /** int, float, bool, str or any */
  type: string
  /** value: typed in · asset: a file from `options` · enum: one of `options` */
  kind: 'value' | 'asset' | 'enum'
  csType: string
  folder?: string
  pattern?: string
  options: string[]
}

export interface GameEvent {
  name: string
  params: GameEventParam[]
  /** Default for "wait until done" (from the game code). */
  wait: boolean
  file?: string
}

/** A signal constant found in the Godot project's code (`## @dialogue_signal` or `[DialogueSignal]`): a signal the game can send. */
export interface GameSignal {
  name: string
  /** The constant, e.g. StoryApi.LAMP_RELIT */
  field: string
  doc?: string
  file?: string
}

/** Names a story variable can take, listed with `## @dialogue_choices variable` (GDScript) or `[DialogueChoices("variable")]` (C#). */
export interface GameChoices {
  variable: string
  options: string[]
  /** The constant, e.g. Weather.WINDS */
  field: string
  file?: string
}

export interface TagTemplate {
  key: string
  values: string[]
}

export interface Group {
  id: string
  name: string
  color: string
  nodes: string[]
}

export interface Project {
  generator: 'Intertext'
  kind: 'project'
  version: 1
  start: string | null
  characters: Character[]
  variables: Variable[]
  lists: ListDecl[]
  gameFunctions: GameFunction[]
  gameEvents: GameEvent[]
  gameSignals: GameSignal[]
  gameChoices: GameChoices[]
  tagTemplates: TagTemplate[]
  nodes: DNode[]
  groups: Group[]
  notes: unknown[]
  exportManifest: { files: { path: string; hash: string }[]; assets: string[] }
  seq: number
}

// ---- backend results ----

export interface Problem {
  node: string | null
  severity: 'error' | 'warning'
  message: string
}

export interface LayoutOutput {
  positions: Record<string, [number, number]>
  edges: { id: string; points: [number, number][] }[]
  stubs: { id: string; from: string; to: string }[]
  width: number
  height: number
}

export interface GitResult {
  committed: string | null
  pushed: boolean
  unpushed: number
  error: string | null
  skipped: string | null
}

export interface SaveResult {
  saved: boolean
  exported: boolean
  problems: Problem[]
  written: string[]
  deleted: string[]
  conflicts: string[]
  git: GitResult | null
  project: Project
}

export interface OpenResult {
  root: string
  project: Project
  isNew: boolean
  draft: Project | null
}

export type PlayEvent =
  | { type: 'line'; speaker: string; text: string; tags: Tag[]; node: string }
  | { type: 'choices'; options: ChoiceOption[]; node: string }
  | { type: 'game'; name: string; args: string[]; wait: boolean; node: string }
  | { type: 'waitSignal'; signal: string; timeout: number | null; node: string }
  /** Debugger: what a logic node did and why. */
  | { type: 'trace'; text: string; node: string }
  | { type: 'end'; error: string | null }

export interface ChoiceOption {
  index: number
  text: string
  node: string
  choice: string
}

export interface PlayStep {
  events: PlayEvent[]
  choices: ChoiceOption[] | null
  /** Paused on a waiting game event until `playResume`. */
  waitingEvent: Extract<PlayEvent, { type: 'game' }> | null
  /** Paused on a Wait for signal node until `playSignal` / `playTimeout`. */
  waitingSignal: Extract<PlayEvent, { type: 'waitSignal' }> | null
  /** Debugger: stopped before this node until `playStep` / `playContinue`. */
  paused: string | null
  /** Variables this step changed. */
  changed: string[]
  /** What a sent signal did, for the log. */
  note: string | null
  ended: boolean
  error: string | null
  current: string | null
  variables: Record<string, Value>
  visits: Record<string, number>
  turns: number
  canBack: boolean
}

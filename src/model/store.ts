import { create } from 'zustand'
import { applyPatches, enablePatches, produceWithPatches, type Draft, type Patch } from 'immer'
import { api, errorText, type LayoutInput } from './api'
import { NOTE_ROOM, nodeGeom, type NodeGeom } from './geometry'
import { edgesOf, forEachExpr, storyRegions } from './ops'
import { normalizeProject } from './core'
import type { DNode, GitResult, LayoutOutput, PlayStep, Problem, Project, Value } from './types'

enablePatches()

// Geometry cache: immer gives edited nodes a new identity, so a WeakMap keyed by node is exact.
// Character colors and the start flag live outside the node, so those reset the cache.
let geomCache = new WeakMap<DNode, NodeGeom>()
let geomKey: { characters: unknown; start: unknown } = { characters: null, start: null }
export function geomOf(n: DNode, p: Project): NodeGeom {
  if (geomKey.characters !== p.characters || geomKey.start !== p.start) {
    geomKey = { characters: p.characters, start: p.start }
    geomCache = new WeakMap()
  }
  let g = geomCache.get(n)
  if (!g) {
    g = nodeGeom(n, p)
    geomCache.set(n, g)
  }
  return g
}

export interface SaveState {
  status: 'idle' | 'saving' | 'saved' | 'blocked' | 'conflict' | 'error'
  message: string
  git?: GitResult | null
  conflicts?: string[]
  at?: number
}

export interface PlayState {
  log: { kind: 'line' | 'pick' | 'event' | 'signal' | 'trace' | 'end' | 'error'; speaker?: string; text: string; node?: string }[]
  step: PlayStep | null
  startedFrom: string | null
}

/** What the running game last reported about its dialogue. */
export interface GameState {
  /** The node the player sees (null: no conversation). */
  node: string | null
  event: string
  variables: Record<string, Value>
  visits: Record<string, number>
  /** Variables that differ from the report before. */
  changed: string[]
}

/** The game reports at least every 4 s; after this long without one it counts as gone. */
const GAME_GONE_MS = 10_000
let gameTimer: number | undefined
const FOLLOW_KEY = 'intertext.followGame'

function loadFollow(): boolean {
  try {
    return localStorage.getItem(FOLLOW_KEY) === '1'
  } catch {
    return false
  }
}

// Breakpoints and watched variables are the writer's own, per project: kept on this computer, not in story.intertext.
type Personal = 'breakpoints' | 'watched'
const personalKey = (kind: Personal, root: string | null) => `intertext.${kind}:${root ?? ''}`

function loadPersonal(kind: Personal, root: string): string[] {
  try {
    const v = JSON.parse(localStorage.getItem(personalKey(kind, root)) ?? '[]')
    return Array.isArray(v) ? v.filter((x) => typeof x === 'string') : []
  } catch {
    return []
  }
}

function savePersonal(kind: Personal, root: string | null, ids: string[]) {
  try {
    localStorage.setItem(personalKey(kind, root), JSON.stringify(ids))
  } catch {
    /* storage unavailable: they last until Intertext closes */
  }
}

const toggled = (list: string[], x: string) => (list.includes(x) ? list.filter((y) => y !== x) : [...list, x])

interface UndoEntry {
  patches: Patch[]
  inverse: Patch[]
  key?: string
  at?: number
}

type LeftTab = 'story' | 'characters' | 'variables' | 'functions' | 'tags'

interface Store {
  root: string | null
  project: Project | null
  version: number
  savedVersion: number
  undoStack: UndoEntry[]
  redoStack: UndoEntry[]
  /** The node shown in the Inspector. */
  selection: string | null
  /** Every selected node (includes `selection`). */
  selected: string[]
  /** Ctrl+C: the copied nodes and where they were. Same project only. */
  clip: { nodes: DNode[]; at: Record<string, [number, number]> } | null
  highlight: string[]
  problems: Problem[]
  layout: LayoutOutput | null
  layouting: boolean
  play: PlayState | null
  /** Node ids the playtest pauses at. */
  breakpoints: string[]
  /** Variables pinned to the top of the Play panel. */
  watched: string[]
  game: GameState | null
  /** The game reported within the last 10 seconds. */
  gameLive: boolean
  followGame: boolean
  /** The Live game panel is open (bottom). */
  gameOpen: boolean
  /** Which bottom panel shows when both are open. */
  bottomTab: 'play' | 'game'
  save: SaveState
  leftTab: LeftTab
  /** The Problems list in the top bar is open. */
  problemsOpen: boolean
  focus: { id: string; n: number } | null
  error: string | null

  load: (root: string, project: Project, dirty?: boolean) => void
  /** `coalesce`: consecutive edits with the same key within 1.5 s become one undo step. */
  edit: (recipe: (draft: Draft<Project>) => void, coalesce?: string) => void
  undo: () => void
  redo: () => void
  /** Selects one node (or none). */
  select: (id: string | null, focus?: boolean) => void
  selectMany: (ids: string[]) => void
  /** Ctrl+click: adds the node to the selection, or takes it out. */
  toggleSelected: (id: string) => void
  setHighlight: (ids: string[]) => void
  setLeftTab: (t: LeftTab) => void
  setProblemsOpen: (v: boolean) => void
  setPlay: (p: PlayState | null) => void
  toggleBreakpoint: (id: string) => void
  toggleWatched: (name: string) => void
  setGame: (g: Omit<GameState, 'changed'>) => void
  setFollowGame: (v: boolean) => void
  setGameOpen: (v: boolean) => void
  saveNow: (overwrite?: string[]) => Promise<void>
  setError: (e: string | null) => void
}

export const useStore = create<Store>((set, get) => ({
  root: null,
  project: null,
  version: 0,
  savedVersion: 0,
  undoStack: [],
  redoStack: [],
  selection: null,
  selected: [],
  clip: null,
  highlight: [],
  problems: [],
  layout: null,
  layouting: false,
  play: null,
  breakpoints: [],
  watched: [],
  game: null,
  gameLive: false,
  followGame: loadFollow(),
  gameOpen: false,
  bottomTab: 'play',
  save: { status: 'idle', message: '' },
  leftTab: 'story',
  problemsOpen: false,
  focus: null,
  error: null,

  load: (root, project, dirty = false) => {
    window.clearTimeout(gameTimer)
    set({
      game: null,
      gameLive: false,
      root,
      project: normalizeProject(project),
      version: dirty ? 1 : 0,
      savedVersion: 0,
      undoStack: [],
      redoStack: [],
      selection: null,
      selected: [],
      clip: null,
      layout: null,
      play: null,
      breakpoints: loadPersonal('breakpoints', root),
      watched: loadPersonal('watched', root),
      save: { status: 'idle', message: '' },
    })
    scheduleDerived(true)
  },

  edit: (recipe, coalesce) => {
    const p = get().project
    if (!p) return
    const [next, patches, inverse] = produceWithPatches(p, recipe)
    if (!patches.length) return
    const now = Date.now()
    set((s) => {
      const last = s.undoStack[s.undoStack.length - 1]
      // Typing in one field merges into a single undo step.
      if (coalesce && last && last.key === coalesce && now - (last.at ?? 0) < 1500) {
        const merged = { patches: [...last.patches, ...patches], inverse: [...inverse, ...last.inverse], key: coalesce, at: now }
        return { project: next, version: s.version + 1, undoStack: [...s.undoStack.slice(0, -1), merged], redoStack: [] }
      }
      return {
        project: next,
        version: s.version + 1,
        undoStack: [...s.undoStack.slice(-999), { patches, inverse, key: coalesce, at: now }],
        redoStack: [],
      }
    })
    scheduleDerived()
  },

  undo: () => {
    const { project, undoStack } = get()
    const last = undoStack[undoStack.length - 1]
    if (!project || !last) return
    set((s) => ({
      project: applyPatches(project, last.inverse),
      version: s.version + 1,
      undoStack: s.undoStack.slice(0, -1),
      redoStack: [...s.redoStack, last],
    }))
    scheduleDerived()
  },

  redo: () => {
    const { project, redoStack } = get()
    const last = redoStack[redoStack.length - 1]
    if (!project || !last) return
    set((s) => ({
      project: applyPatches(project, last.patches),
      version: s.version + 1,
      redoStack: s.redoStack.slice(0, -1),
      undoStack: [...s.undoStack, last],
    }))
    scheduleDerived()
  },

  select: (id, focus = false) =>
    set((s) => ({ selection: id, selected: id ? [id] : [], focus: focus && id ? { id, n: (s.focus?.n ?? 0) + 1 } : s.focus })),
  selectMany: (ids) => set({ selected: ids, selection: ids.at(-1) ?? null }),
  toggleSelected: (id) => get().selectMany(toggled(get().selected, id)),
  setHighlight: (ids) => set({ highlight: ids }),
  setLeftTab: (t) => set({ leftTab: t }),
  setProblemsOpen: (v) => set({ problemsOpen: v }),
  // Starting a playtest brings its panel to the front.
  setPlay: (p) => set((s) => ({ play: p, bottomTab: p && !s.play ? 'play' : s.bottomTab })),
  setGame: (g) => {
    window.clearTimeout(gameTimer)
    gameTimer = window.setTimeout(() => set({ gameLive: false }), GAME_GONE_MS)
    set((s) => {
      const old = s.game
      const text = (v: Value | undefined) => JSON.stringify(v)
      const same = !!old && text(old.variables as never) === text(g.variables as never)
      // A "still here" report keeps the marks of the last real change.
      const changed = !old ? [] : same ? old.changed : Object.keys(g.variables).filter((k) => text(old.variables[k]) !== text(g.variables[k]))
      return { gameLive: true, game: { ...g, variables: same ? old.variables : g.variables, changed } }
    })
  },
  setFollowGame: (v) => {
    set({ followGame: v })
    try {
      localStorage.setItem(FOLLOW_KEY, v ? '1' : '0')
    } catch {
      /* storage unavailable */
    }
  },
  setGameOpen: (v) => set({ gameOpen: v, bottomTab: v ? 'game' : 'play' }),
  toggleBreakpoint: (id) => {
    const { project, root, play } = get()
    if (!project) return
    // A function runs in one go while a value is worked out, so the playtest cannot stop inside it.
    if (!get().breakpoints.includes(id) && storyRegions(project).some((r) => r.kind === 'function' && r.nodes.includes(id))) {
      set({ error: 'Breakpoints don’t work inside functions: a function runs in one go. Put it on the node that calls the function.' })
      return
    }
    const breakpoints = toggled(get().breakpoints, id)
    set({ breakpoints })
    savePersonal('breakpoints', root, breakpoints)
    if (play) api.playSetBreakpoints(breakpoints).catch(() => {})
  },
  toggleWatched: (name) => {
    const watched = toggled(get().watched, name)
    set({ watched })
    savePersonal('watched', get().root, watched)
  },
  setError: (e) => set({ error: e }),

  saveNow: async (overwrite = []) => {
    const { project, version, save } = get()
    if (!project || save.status === 'saving') return
    set({ save: { status: 'saving', message: 'Saving…' } })
    try {
      const r = await api.save(project, overwrite)
      const sameVersion = get().version === version
      // Keep the updated export manifest without clobbering edits made while saving.
      set((s) => ({
        project: sameVersion ? r.project : s.project && { ...s.project, exportManifest: r.project.exportManifest },
        savedVersion: version,
        problems: r.problems,
      }))
      if (r.conflicts.length) {
        set({ save: { status: 'conflict', message: 'Some files in the Godot project were not written by Intertext', conflicts: r.conflicts } })
        return
      }
      if (!r.exported) {
        const n = r.problems.filter((p) => p.severity === 'error').length
        set({ save: { status: 'blocked', message: `Saved. Not sent to Godot: ${n} error${n === 1 ? '' : 's'} to fix`, at: Date.now() } })
        set({ problemsOpen: true })
        return
      }
      const g = r.git
      let msg = r.written.length || r.deleted.length ? `Sent to Godot (${r.written.length + r.deleted.length} files)` : 'Saved, Godot is up to date'
      if (g?.skipped) msg += ` · ${g.skipped}`
      set({ save: { status: g?.error ? 'error' : 'saved', message: g?.error ? `${msg} · ${g.error}` : msg, git: g, at: Date.now() } })
    } catch (e) {
      set({ save: { status: 'error', message: errorText(e) } })
    }
  },
}))

// ---------------- derived work: layout, validation, draft ----------------

let layoutTimer: number | undefined
let validateTimer: number | undefined
let draftTimer: number | undefined
let layoutSeq = 0
let lastLayoutKey = ''

export function layoutInput(p: Project): LayoutInput {
  const nodes = p.nodes.map((n) => {
    const g = geomOf(n, p)
    const right = !!n.note || (n.type === 'block' && n.includes.length > 0)
    return { id: n.id, w: g.w, h: g.h, ...(right ? { extraRight: NOTE_ROOM } : {}) }
  })
  const conversations = new Set(p.nodes.filter((n) => n.character).map((n) => n.id))
  // Calls into a character conversation become "↪ Conversation" chips, so every conversation is laid out
  // as its own block next to the story instead of inside the scene that calls it.
  const edges = p.nodes.flatMap((n) =>
    edgesOf(n).map((e) => ({ id: e.id, from: e.from, to: e.to, kind: e.kind === 'call' && conversations.has(e.to) ? ('include' as const) : e.kind })),
  )
  // Nodes reached through a node value (Set next_scene = …, then Jump) sit under that Set, inside its
  // scene. These layout-only links have no port, so they are never drawn as arrows.
  const ids = new Set(p.nodes.map((n) => n.id))
  for (const n of p.nodes) {
    // Shared-choice blocks sit under the block that includes them (drawn as a "⇶" chip, not an arrow).
    if (n.type === 'block') n.includes.forEach((inc, i) => ids.has(inc) && edges.push({ id: `${n.id}:incl:${i}`, from: n.id, to: inc, kind: 'flow' }))
    let k = 0
    forEachExpr(n, (e) => {
      if ('lit' in e && 'node' in e.lit && e.lit.node && ids.has(e.lit.node)) edges.push({ id: `${n.id}:val:${k++}`, from: n.id, to: e.lit.node, kind: 'flow' })
    })
  }
  const roots = [
    ...(p.start ? [p.start] : []),
    ...p.nodes.filter((n) => n.character).map((n) => n.id),
    ...p.nodes.filter((n) => n.type === 'function').map((n) => n.id),
  ]
  return { nodes, edges, roots }
}

async function runLayout() {
  const p = useStore.getState().project
  if (!p) return
  const input = layoutInput(p)
  const key = JSON.stringify(input)
  if (key === lastLayoutKey && useStore.getState().layout) return
  const seq = ++layoutSeq
  useStore.setState({ layouting: true })
  try {
    const out = await api.layout(input)
    if (seq !== layoutSeq) return
    lastLayoutKey = key
    useStore.setState({ layout: out, layouting: false })
  } catch (e) {
    useStore.setState({ layouting: false, error: errorText(e) })
  }
}

async function runValidate() {
  const p = useStore.getState().project
  if (!p) return
  try {
    useStore.setState({ problems: await api.validate(p) })
  } catch {
    /* ignore */
  }
}

export function scheduleDerived(immediate = false) {
  window.clearTimeout(layoutTimer)
  window.clearTimeout(validateTimer)
  window.clearTimeout(draftTimer)
  layoutTimer = window.setTimeout(runLayout, immediate ? 0 : 150)
  validateTimer = window.setTimeout(runValidate, immediate ? 50 : 500)
  draftTimer = window.setTimeout(() => {
    const s = useStore.getState()
    if (s.project && s.version !== s.savedVersion) api.saveDraft(s.project).catch(() => {})
  }, 3000)
}

export const isDirty = (s: { version: number; savedVersion: number }) => s.version !== s.savedVersion

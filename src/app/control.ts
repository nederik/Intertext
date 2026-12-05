// Live MCP link: an LLM tool (`intertext.exe --mcp`) asks this window for the project, applies edits as one
// undo step, saves or selects. Requests come from the backend's control queue (long-poll); all story
// logic stays in Rust — this side only hands out and replaces the project.

import { getCurrentWindow } from '@tauri-apps/api/window'
import { api, errorText, inTauri, samePath } from '../model/api'
import { normalizeProject } from '../model/core'
import { useStore } from '../model/store'
import type { Project, Value } from '../model/types'
import { rendererRef } from '../canvas/CanvasView'

type Request = { id: number; cmd: string; payload: Record<string, unknown> | null }

let running = false

/** Starts the request loop once for the lifetime of the window. */
export function startControlLoop() {
  if (running) return
  running = true
  void loop()
}

async function loop() {
  for (;;) {
    let req: Request | null = null
    try {
      req = await api.controlNext()
    } catch {
      await new Promise((r) => setTimeout(r, 2000)) // backend not reachable (e.g. dev without bridge)
      continue
    }
    if (!req) continue
    if (req.id === 0) {
      // A message, not a request: nobody waits for an answer.
      if (req.cmd === 'game_state') showGame(req.payload ?? {})
      continue
    }
    let result: unknown
    try {
      result = await handle(req)
    } catch (e) {
      result = { error: errorText(e) }
    }
    await api.controlReply(req.id, result).catch(() => {})
  }
}

/** The running game says where its dialogue is. Games of other projects are ignored. */
function showGame(p: Record<string, unknown>) {
  const s = useStore.getState()
  if (!s.project || !s.root || typeof p.project !== 'string' || !samePath(p.project, s.root)) return
  const record = (x: unknown) => (x && typeof x === 'object' ? Object.entries(x) : [])
  s.setGame({
    node: typeof p.node === 'string' ? p.node : null,
    event: typeof p.event === 'string' ? p.event : '',
    variables: Object.fromEntries([...record(p.variables), ...record(p.sceneVariables)].filter(([, v]) => v && typeof v === 'object')) as Record<string, Value>,
    visits: Object.fromEntries(record(p.visits).filter(([, v]) => typeof v === 'number')) as Record<string, number>,
  })
}

/** Set by App: opens a Godot project folder (asks about unsaved changes first). */
export const openProjectRef: { current: ((path: string) => Promise<void>) | null } = { current: null }

/** The Godot addon's Intertext button: show this project, opening it if another one is open. */
async function showProject(path: string) {
  const s = useStore.getState()
  if (!s.root || !samePath(s.root, path)) await openProjectRef.current?.(path)
  if (inTauri) {
    const w = getCurrentWindow()
    await w.unminimize().catch(() => {})
    await w.setFocus().catch(() => {})
  }
  const root = useStore.getState().root
  return { ok: true, root }
}

async function handle(req: Request): Promise<unknown> {
  if (req.cmd === 'show_project') return showProject(String(req.payload?.path ?? ''))
  const s = useStore.getState()
  if (!s.project) return { error: 'Intertext is open but no project is loaded yet' }
  const p = req.payload ?? {}
  switch (req.cmd) {
    case 'get_project':
      return { project: s.project, root: s.root, version: s.version }
    case 'apply_project': {
      // Refuse if the writer changed something since the tool read the project; the tool retries.
      if (p.version !== s.version) return { conflict: true }
      const next = normalizeProject(p.project as Project)
      s.edit(() => next, `mcp:${req.id}`)
      const sel = p.select as string | null
      if (sel) {
        useStore.getState().select(sel)
        setTimeout(() => rendererRef.current?.flyTo(sel), 300)
      }
      return { version: useStore.getState().version }
    }
    case 'save': {
      await s.saveNow()
      const after = useStore.getState()
      return {
        status: after.save.status,
        message: after.save.message,
        errors: after.problems.filter((x) => x.severity === 'error').map((x) => x.message),
      }
    }
    case 'select': {
      const id = p.id as string
      useStore.getState().select(id, true)
      return { ok: true }
    }
    default:
      return { error: `unknown request ${req.cmd}` }
  }
}

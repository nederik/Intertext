import { invoke as tauriInvoke } from '@tauri-apps/api/core'

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

/** In the desktop app this is Tauri IPC; in a plain browser (dev only) it uses the debug HTTP bridge. */
async function invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (inTauri) return tauriInvoke<T>(cmd, args)
  const r = await fetch(`http://127.0.0.1:1421/${cmd}`, { method: 'POST', body: JSON.stringify(args) })
  const j = await r.json()
  if (!r.ok) throw j?.error ?? 'request failed'
  return j as T
}
import type {
  Character,
  LayoutOutput,
  OpenResult,
  PlayStep,
  Problem,
  Project,
  SaveResult,
  Value,
} from './types'

export interface Settings {
  /** Project opened last (reopened on start). */
  lastRoot: string | null
  /** Recently opened projects, newest first. */
  recent: string[]
}

export interface LayoutInput {
  nodes: { id: string; w: number; h: number; extraRight?: number }[]
  edges: { id: string; from: string; to: string; kind: 'flow' | 'call' | 'include' }[]
  roots: string[]
}

export const api = {
  getSettings: () => invoke<Settings>('get_settings'),
  /** Started by the Godot addon to be shown inside its Intertext tab: stay hidden until it places the window. */
  startupEmbedded: () => invoke<boolean>('startup_embedded'),
  forgetProject: (path: string) => invoke<Settings>('forget_project', { path }),
  discardDraft: () => invoke<void>('discard_draft'),
  openProject: (path: string) => invoke<OpenResult>('open_project', { path }),
  refreshGodotData: (project: Project) =>
    invoke<{ characters: Character[]; project: Project }>('refresh_godot_data', { project }),
  validate: (project: Project) => invoke<Problem[]>('validate_project', { project }),
  layout: (input: LayoutInput) => invoke<LayoutOutput>('layout_graph', { input }),
  save: (project: Project, overwrite: string[] = []) => invoke<SaveResult>('save_project', { project, overwrite }),
  saveDraft: (project: Project) => invoke<void>('save_draft', { project }),
  saveCharacter: (character: Character, portrait: string | null) =>
    invoke<string[]>('save_character', { character, portrait }),
  playStart: (project: Project, start: string | null, breakpoints: string[], seed?: number) =>
    invoke<PlayStep>('play_start', { project, start, seed, breakpoints }),
  playStep: () => invoke<PlayStep>('play_step'),
  playContinue: () => invoke<PlayStep>('play_continue'),
  playSetBreakpoints: (breakpoints: string[]) => invoke<void>('play_set_breakpoints', { breakpoints }),
  playChoose: (index: number) => invoke<PlayStep>('play_choose', { index }),
  playResume: () => invoke<PlayStep>('play_resume'),
  playSignal: (name: string) => invoke<PlayStep>('play_signal', { name }),
  playTimeout: () => invoke<PlayStep>('play_timeout'),
  playBack: () => invoke<PlayStep>('play_back'),
  playSetVariable: (name: string, value: Value) => invoke<PlayStep>('play_set_variable', { name, value }),
  playSetMocks: (project: Project) => invoke<void>('play_set_mocks', { project }),
  playStop: () => invoke<void>('play_stop'),
  // Live MCP link (see app/control.ts)
  controlNext: () => invoke<{ id: number; cmd: string; payload: Record<string, unknown> | null } | null>('control_next'),
  controlReply: (id: number, result: unknown) => invoke<void>('control_reply', { id, result }),
}

/** Windows paths compare case-insensitively, either slash, trailing slash ignored. */
export function samePath(a: string, b: string): boolean {
  const norm = (p: string) => p.replace(/[\\/]+$/, '').replace(/\//g, '\\').toLowerCase()
  return norm(a) === norm(b)
}

/** Last folder name of a path, used as the project's display name. */
export function folderName(path: string): string {
  return path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() ?? path
}

export function errorText(e: unknown): string {
  if (typeof e === 'string') return e
  if (e instanceof Error) return e.message
  return JSON.stringify(e)
}

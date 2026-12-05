import { useMemo, useRef, useState, useEffect } from 'react'
import { isDirty, useStore } from '../model/store'
import { exprText, fold, forEachExpr, nodeLabel, plainText, TYPE_LABEL } from '../model/ops'
import { nodesUsingVariable } from '../model/core'
import type { DNode, Expr, Project } from '../model/types'
import { startPlay } from '../panels/PlayPanel'
import { WindowControls } from './WindowControls'
import { Icon, LogoMark, MenuIcon } from './icons'
import { ProblemsPanel } from '../panels/MiscPanels'
import { api, folderName, samePath } from '../model/api'

export const searchRef: { current: HTMLInputElement | null } = { current: null }

interface ProjectProps {
  onOpenFolder: () => void
  onOpenProject: (path: string) => void
}

export function TopBar({ onOpenFolder, onOpenProject }: ProjectProps) {
  const project = useStore((s) => s.project)!
  const root = useStore((s) => s.root)
  const save = useStore((s) => s.save)
  const dirty = useStore(isDirty)
  const canUndo = useStore((s) => s.undoStack.length > 0)
  const canRedo = useStore((s) => s.redoStack.length > 0)

  const status = save.status === 'saving' ? save.message : dirty ? 'Unsaved changes' : save.message || 'Up to date'
  const statusClass = save.status === 'error' || save.status === 'conflict' ? 'bad' : save.status === 'blocked' ? 'warn' : dirty ? 'warn' : 'good'

  return (
    // data-window-drag: empty parts of the bar move the window; double-click maximizes.
    <header className="topbar" data-window-drag>
      <div className="brand" title="Intertext" data-window-drag>
        <span className="brand-logo">
          <LogoMark />
        </span>
        {/* Intertext and the folder name share one baseline. */}
        <span className="brand-text" data-window-drag>
          <span className="brand-mark">Intertext</span>
          <ProjectMenu root={root} onOpenFolder={onOpenFolder} onOpenProject={onOpenProject} />
        </span>
      </div>
      <button disabled={!canUndo} onClick={() => useStore.getState().undo()} title="Undo (Ctrl+Z)">
        ↶
      </button>
      <button disabled={!canRedo} onClick={() => useStore.getState().redo()} title="Redo (Ctrl+Y)">
        ↷
      </button>
      <Search />
      {project.start && (
        <button onClick={() => startPlay(null)} title="Play from the start node">
          ▶ Play
        </button>
      )}
      <ProblemsButton />
      <GameButton />
      <Stats />
      <div className="grow drag-fill" data-window-drag />
      <div className={`save-status ${statusClass}`} title={[save.git?.error ?? save.message, 'Ctrl+S saves and sends to Godot'].filter(Boolean).join('\n')}>
        <span className="ellipsis">{status}</span>
      </div>
      <WindowControls />
    </header>
  )
}

/** How big the story is. */
function Stats() {
  const project = useStore((s) => s.project)!
  const blocks = project.nodes.filter((n) => n.type === 'block')
  const lines = blocks.reduce((a, n) => a + n.lines.length, 0)
  const choices = blocks.reduce((a, n) => a + n.choices.length, 0)
  const text = `${project.nodes.length} nodes · ${lines} lines · ${choices} choices`
  return (
    <span className="stats muted small ellipsis" title={text} data-window-drag>
      {text}
    </span>
  )
}

/** "● Game": lit while the running game reports to Intertext; opens and closes the Live game panel. */
function GameButton() {
  const live = useStore((s) => s.gameLive)
  const gameOpen = useStore((s) => s.gameOpen)
  return (
    <button
      className={`game-btn ${gameOpen ? 'active' : ''}`}
      onClick={() => useStore.getState().setGameOpen(!gameOpen)}
      title={`${live ? 'The game is running and connected' : 'No running game. Start it from Godot to see it here.'}
${gameOpen ? 'Hide' : 'Show'} the Live game panel`}
    >
      <span className={`live-dot ${live ? 'on' : ''}`}>●</span> Game
    </button>
  )
}

/** Problems (errors block sending to Godot): a small icon with a count; opens the list. */
function ProblemsButton() {
  const problems = useStore((s) => s.problems)
  const open = useStore((s) => s.problemsOpen)
  const setOpen = useStore((s) => s.setProblemsOpen)
  const box = useRef<HTMLSpanElement>(null)
  const errors = problems.filter((p) => p.severity === 'error').length
  const warnings = problems.length - errors

  // Close on a click anywhere else.
  useEffect(() => {
    if (!open) return
    const onDown = (e: PointerEvent) => {
      if (box.current && !box.current.contains(e.target as Node)) setOpen(false)
    }
    window.addEventListener('pointerdown', onDown)
    return () => window.removeEventListener('pointerdown', onDown)
  }, [open, setOpen])

  const title = problems.length ? `${errors} error${errors === 1 ? '' : 's'}, ${warnings} warning${warnings === 1 ? '' : 's'}` : 'No problems'
  return (
    <span className="menu-anchor problems-anchor" ref={box}>
      <button className={`problems-btn ${open ? 'active' : ''}`} onClick={() => setOpen(!open)} title={title}>
        <Icon name="problems" size={15} />
        {errors > 0 ? <span className="badge">{errors}</span> : warnings > 0 ? <span className="badge warn">{warnings}</span> : null}
      </button>
      {open && (
        <div className="menu down problems-menu">
          <div className="menu-title">Problems</div>
          <ProblemsPanel onPick={() => setOpen(false)} />
        </div>
      )}
    </span>
  )
}

/** The project name: a menu of recent projects to switch between, plus "Open Godot project…". */
function ProjectMenu({ root, onOpenFolder, onOpenProject }: ProjectProps & { root: string | null }) {
  const [open, setOpen] = useState(false)
  const [recent, setRecent] = useState<string[]>([])
  const toggle = async () => {
    if (open) return setOpen(false)
    setRecent((await api.getSettings().catch(() => null))?.recent ?? [])
    setOpen(true)
  }
  const forget = async (path: string) => setRecent((await api.forgetProject(path)).recent)
  return (
    <span className="menu-anchor project-menu">
      <button className="link brand-folder" onClick={toggle} title={root ?? undefined}>
        <span className="name">{root ? folderName(root) : 'No project'}</span>
        <span className="caret">▾</span>
      </button>
      {open && (
        <div className="menu down" onMouseLeave={() => setOpen(false)}>
          <div className="menu-title">Projects</div>
          {recent.map((p) => {
            const current = !!root && samePath(p, root)
            return (
              <div key={p} className={`menu-row ${current ? 'current' : ''}`}>
                <button className="project-item" title={p} onClick={() => (setOpen(false), onOpenProject(p))}>
                  <span className="check">{current ? '✓' : ''}</span>
                  <span className="project-text">
                    <span className="project-name">{folderName(p)}</span>
                    <span className="project-path">{p}</span>
                  </span>
                </button>
                {!current && (
                  <button className="forget" title="Remove from this list (the folder is not touched)" onClick={() => forget(p)}>
                    ×
                  </button>
                )}
              </div>
            )
          })}
          <div className="menu-sep" />
          <button onClick={() => (setOpen(false), onOpenFolder())} title="Choose a folder that contains a project.godot file">
            <MenuIcon name="folder" />
            Open Godot project…
            <span className="menu-hint">folder with project.godot</span>
          </button>
        </div>
      )}
    </span>
  )
}

const MAX_RESULTS = 60
/** Non-node results keep at least this much room, so a variable is not buried under the nodes using it. */
const MAX_OTHER = 20

interface Result {
  key: string
  kind: string
  label: string
  match: string
  pick: () => void
}

/** Searchable text of a node: its names, note, dialogue text and tags, and its logic as written. */
function nodeTexts(n: DNode): string[] {
  const parts = [n.title ?? '', n.name, n.id, n.note ?? '']
  const call = (name: string, args: Expr[]) => `${name}(${args.map((a) => exprText(a)).join(', ')})`
  switch (n.type) {
    case 'block':
      for (const l of n.lines) {
        parts.push(plainText(l.text))
        for (const t of l.tags) parts.push(`${t.key}:${t.value}`)
      }
      for (const c of n.choices) parts.push(plainText(c.shown), plainText(c.after), c.cond ? exprText(c.cond) : '')
      break
    case 'set':
      for (const o of n.ops) parts.push(`${o.target} ${o.op} ${exprText(o.value)}`)
      break
    case 'condition':
      for (const b of n.branches) parts.push(exprText(b.cond))
      break
    case 'switch':
      parts.push(exprText(n.value))
      for (const c of n.cases) parts.push(exprText(c.match))
      break
    case 'call':
      parts.push(call(n.target ?? '', n.args))
      break
    case 'return':
      if (n.value) parts.push(exprText(n.value))
      break
    case 'jumpVar':
      parts.push(n.var)
      break
    case 'event':
      for (const c of n.commands) parts.push(call(c.name, c.args))
      break
    case 'random':
      for (const b of n.branches) parts.push(exprText(b.weight))
      break
    case 'waitSignal':
      parts.push(n.signal)
      break
  }
  if (n.type === 'block' && n.trigger) parts.push(n.trigger)
  return parts
}

const nodesUsingSignal = (p: Project, name: string) =>
  p.nodes
    .filter((n) => {
      if (n.type === 'waitSignal' && n.signal === name) return true
      if (n.type === 'block' && n.trigger === name) return true
      let hit = false
      forEachExpr(n, (e) => {
        if ('signalCount' in e && e.signalCount === name) hit = true
      })
      return hit
    })
    .map((n) => n.id)

function nodesUsingGameFunction(p: Project, name: string): string[] {
  return p.nodes
    .filter((n) => {
      let hit = false
      forEachExpr(n, (e) => {
        if ('gcall' in e && e.gcall === name) hit = true
      })
      return hit
    })
    .map((n) => n.id)
}

const nodesUsingGameEvent = (p: Project, name: string) =>
  p.nodes.filter((n) => n.type === 'event' && n.commands.some((c) => c.name === name)).map((n) => n.id)

const nodesWithTag = (p: Project, key: string, value: string | null) =>
  p.nodes
    .filter((n) => n.type === 'block' && n.lines.some((l) => l.tags.some((t) => t.key === key && (value === null || t.value === value))))
    .map((n) => n.id)

/** Everything in the project that matches `needle` (already folded): nodes first, then the rest. */
function searchProject(p: Project, needle: string): Result[] {
  const st = useStore.getState
  const first = (parts: string[]) => parts.find((s) => s && fold(s).includes(needle))
  const others: Result[] = []
  const add = (r: Omit<Result, 'match'>, parts: string[]) => {
    if (others.length >= MAX_OTHER) return
    const match = first(parts)
    if (match !== undefined) others.push({ ...r, match })
  }
  const highlightIn = (tab: Parameters<ReturnType<typeof st>['setLeftTab']>[0], ids: string[]) => {
    st().setLeftTab(tab)
    st().setHighlight(ids)
  }

  for (const v of p.variables)
    add({ key: `var:${v.name}`, kind: 'Variable', label: v.name, pick: () => highlightIn('variables', nodesUsingVariable(p, v.name)) }, [v.name, v.note ?? ''])
  for (const l of p.lists)
    add({ key: `list:${l.name}`, kind: 'List', label: l.name, pick: () => highlightIn('variables', nodesUsingVariable(p, l.name)) }, [l.name, ...l.items])
  for (const c of p.characters)
    add(
      {
        key: `char:${c.id}`,
        kind: 'Character',
        label: c.displayName,
        pick: () => {
          st().setLeftTab('characters')
          const entry = p.nodes.find((n) => n.character === c.id)
          if (entry) st().select(entry.id, true)
          else st().setHighlight(p.nodes.filter((n) => n.type === 'block' && n.lines.some((l) => l.speaker.kind === 'char' && l.speaker.id === c.id)).map((n) => n.id))
        },
      },
      [c.displayName, c.id],
    )
  for (const f of p.gameFunctions)
    add({ key: `gfn:${f.name}`, kind: 'Game function', label: f.name, pick: () => highlightIn('functions', nodesUsingGameFunction(p, f.name)) }, [f.name])
  for (const e of p.gameEvents)
    add({ key: `gev:${e.name}`, kind: 'Game event', label: e.name, pick: () => highlightIn('functions', nodesUsingGameEvent(p, e.name)) }, [e.name])
  for (const s of p.gameSignals ?? [])
    add({ key: `sig:${s.name}`, kind: 'Game signal', label: s.name, pick: () => highlightIn('functions', nodesUsingSignal(p, s.name)) }, [s.name, s.field, s.doc ?? ''])
  for (const g of p.groups)
    add({ key: `group:${g.id}`, kind: 'Group', label: g.name || g.id, pick: () => st().setHighlight(g.nodes) }, [g.name, g.id])
  for (const t of p.tagTemplates) {
    const values = t.values.length ? t.values : [null]
    for (const v of values) {
      const text = v === null ? t.key : `${t.key}:${v}`
      add({ key: `tag:${text}`, kind: 'Tag', label: text, pick: () => highlightIn('tags', nodesWithTag(p, t.key, v)) }, [text])
    }
  }

  const nodes: Result[] = []
  const room = MAX_RESULTS - others.length
  for (const n of p.nodes) {
    if (nodes.length >= room) break
    const match = first(nodeTexts(n))
    if (match !== undefined)
      nodes.push({ key: `node:${n.id}`, kind: TYPE_LABEL[n.type], label: nodeLabel(n), match, pick: () => st().select(n.id, true) })
  }
  return [...nodes, ...others]
}

function Search() {
  const project = useStore((s) => s.project)!
  const [q, setQ] = useState('')
  const [open, setOpen] = useState(false)
  const [active, setActive] = useState(0)
  const input = useRef<HTMLInputElement>(null)
  const list = useRef<HTMLDivElement>(null)
  useEffect(() => {
    searchRef.current = input.current
  }, [])

  const results = useMemo(() => {
    const needle = fold(q.trim())
    return needle.length < 2 ? [] : searchProject(project, needle)
  }, [q, project])

  // Keep the keyboard-selected row visible while arrowing through a long list.
  useEffect(() => {
    list.current?.children[active]?.scrollIntoView({ block: 'nearest' })
  }, [active])

  const go = (r: Result) => {
    r.pick()
    setOpen(false)
  }

  return (
    <div className="search">
      <input
        ref={input}
        value={q}
        placeholder="Search (Ctrl+F)"
        onFocus={() => setOpen(true)}
        onBlur={() => setTimeout(() => setOpen(false), 150)}
        onChange={(e) => {
          setQ(e.target.value)
          setActive(0)
          setOpen(true)
        }}
        onKeyDown={(e) => {
          if (e.key === 'ArrowDown') {
            e.preventDefault()
            setOpen(true)
            setActive((a) => Math.min(a + 1, results.length - 1))
          }
          if (e.key === 'ArrowUp') {
            e.preventDefault()
            setActive((a) => Math.max(a - 1, 0))
          }
          if (e.key === 'Enter' && results[active]) go(results[active])
          if (e.key === 'Escape') (e.target as HTMLInputElement).blur()
        }}
      />
      {open && results.length > 0 && (
        <div className="search-results" ref={list}>
          {results.map((r, i) => (
            <button key={r.key} className={i === active ? 'active' : ''} onMouseDown={() => go(r)} onMouseEnter={() => setActive(i)}>
              <span className="picker-type">{r.kind}</span>
              <span className="picker-label">{r.label}</span>
              <span className="picker-sub">{r.match}</span>
            </button>
          ))}
        </div>
      )}
      {open && q.trim().length >= 2 && !results.length && <div className="search-results muted pad">No matches</div>}
    </div>
  )
}

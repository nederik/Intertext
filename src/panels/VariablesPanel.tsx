import { useState, type ReactNode } from 'react'
import { useStore } from '../model/store'
import { storyRegions } from '../model/ops'
import { nodesUsingVariable, renameVariable, slug } from '../model/core'
import type { ListDecl, Project, Value, ValueType, Variable } from '../model/types'
import { choicesFor, ValueField } from '../editor/ExprEditor'
import { Plus } from '../app/icons'

const TYPES: { t: ValueType; label: string; def: Value }[] = [
  { t: 'int', label: 'Whole number', def: { int: 0 } },
  { t: 'float', label: 'Decimal', def: { float: 0 } },
  { t: 'bool', label: 'Yes / No', def: { bool: false } },
  { t: 'str', label: 'Text', def: { str: '' } },
  { t: 'node', label: 'Node', def: { node: null } },
]

const typeOf = (v: Value): ValueType => Object.keys(v)[0] as ValueType

// ---- folders (categories) ----

type Kind = 'v' | 'l'
const DRAG_TYPE = 'application/x-intertext-decl'
const COLLAPSED_KEY = 'intertext.variableFolders.collapsed'

function loadCollapsed(): Set<string> {
  try {
    return new Set(JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? '[]'))
  } catch {
    return new Set()
  }
}

function saveCollapsed(s: Set<string>) {
  try {
    localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...s]))
  } catch {
    /* private mode: folders just start open */
  }
}

const catOf = (x: { category?: string }) => x.category?.trim() ?? ''

/** Items grouped by category, A–Z (so moving a card never reorders folders); "Uncategorized" first (only when it has items or is alone). */
function folders<T extends { category?: string }>(items: T[]): { name: string; items: { item: T; index: number }[] }[] {
  const out: { name: string; items: { item: T; index: number }[] }[] = [{ name: '', items: [] }]
  items.forEach((item, index) => {
    const c = catOf(item)
    let g = out.find((x) => x.name === c)
    if (!g) out.push((g = { name: c, items: [] }))
    g.items.push({ item, index })
  })
  out.sort((a, b) => a.name.localeCompare(b.name))
  return out.filter((g) => g.name !== '' || g.items.length > 0 || out.length === 1)
}

function useUses() {
  const project = useStore((s) => s.project)!
  const setHighlight = useStore((s) => s.setHighlight)
  return (name: string) => {
    const ids = nodesUsingVariable(project, name)
    setHighlight(ids)
    return ids.length
  }
}

export function VariablesPanel() {
  const project = useStore((s) => s.project)!
  const edit = useStore((s) => s.edit)
  const uses = useUses()
  const [usage, setUsage] = useState<Record<string, number>>({})
  const [collapsed, setCollapsed] = useState(loadCollapsed)
  const taken = (name: string) => project.variables.some((v) => v.name === name) || project.lists.some((l) => l.name === name)
  const fresh = (base: string) => {
    let n = base
    let i = 2
    while (taken(n)) n = `${base}_${i++}`
    return n
  }
  const updVar = (i: number, fn: (v: Variable) => void, key?: string) => edit((d) => fn((d as Project).variables[i]), key)
  const updList = (i: number, fn: (l: ListDecl) => void, key?: string) => edit((d) => fn((d as Project).lists[i]), key)
  const toggle = (key: string) => {
    const next = new Set(collapsed)
    if (next.has(key)) next.delete(key)
    else next.add(key)
    setCollapsed(next)
    saveCollapsed(next)
  }
  const setCategory = (kind: Kind, i: number, cat: string) =>
    edit((d) => {
      const p = d as Project
      const x = kind === 'v' ? p.variables[i] : p.lists[i]
      if (cat.trim()) x.category = cat.trim()
      else delete x.category
    })
  const renameFolder = (kind: Kind, from: string, to: string) =>
    edit((d) => {
      const p = d as Project
      for (const x of kind === 'v' ? p.variables : p.lists)
        if (catOf(x) === from) {
          if (to.trim()) x.category = to.trim()
          else delete x.category
        }
    })
  // Scenes and character conversations a variable can belong to.
  const scopes = storyRegions(project).filter((r) => r.kind !== 'function')
  const varCats = [...new Set(project.variables.map(catOf).filter(Boolean))]
  const listCats = [...new Set(project.lists.map(catOf).filter(Boolean))]
  const varFolders = folders(project.variables)
  const listFolders = folders(project.lists)

  return (
    <div className="panel">
      <div className="section-title">Variables</div>
      <div className="muted small">
        Live in the game's GameState; game code reads them via DialogueVars (a folder becomes a class: <code>DialogueVars.Skills.Empathy</code>).{varFolders.length > 1 && ' Drag ⠿ onto a folder to move a variable.'}
      </div>
      <datalist id="var-cats">
        {varCats.map((c) => (
          <option key={c} value={c} />
        ))}
      </datalist>
      <datalist id="list-cats">
        {listCats.map((c) => (
          <option key={c} value={c} />
        ))}
      </datalist>
      {varFolders.map((g) => (
        <Folder
          key={`v:${g.name}`}
          kind="v"
          name={g.name}
          count={g.items.length}
          collapsed={collapsed.has(`v:${g.name}`)}
          onToggle={() => toggle(`v:${g.name}`)}
          onDrop={(i) => setCategory('v', i, g.name)}
          onRename={(to) => renameFolder('v', g.name, to)}
          onAdd={() => edit((d) => void (d as Project).variables.push({ name: fresh('new_variable'), value: { int: 0 }, ...(g.name ? { category: g.name } : {}) }))}
        >
          {g.items.map(({ item: v, index: i }) => {
            const scope = v.scene ? scopes.find((r) => r.root === v.scene) : undefined
            return (
              <div key={i} className={`card var-card ${v.scene ? 'scene-var' : ''}`}>
                <div className="row gap">
                  {varFolders.length > 1 && <DragHandle kind="v" index={i} />}
                  <NameInput
                    value={v.name}
                    onRename={(name) =>
                      edit((d) => {
                        const p = d as Project
                        renameVariable(p, p.variables[i].name, name)
                        p.variables[i].name = name
                      })
                    }
                    taken={(n) => n !== v.name && taken(n)}
                  />
                  <button className="small ghost" title="Delete" onClick={() => edit((d) => void (d as Project).variables.splice(i, 1))}>
                    ×
                  </button>
                </div>
                <div className="row gap wrap">
                  <select value={typeOf(v.value)} onChange={(e) => updVar(i, (x) => void (x.value = TYPES.find((t) => t.t === e.target.value)!.def))}>
                    {TYPES.map((t) => (
                      <option key={t.t} value={t.t}>
                        {t.label}
                      </option>
                    ))}
                  </select>
                  <span className="muted small">starts at</span>
                  <ValueField value={v.value} choices={'str' in v.value ? choicesFor(project, { var: v.name }) : undefined} onChange={(val) => updVar(i, (x) => void (x.value = val), `var:${i}`)} />
                  {/* A scene-local variable cannot be constant. */}
                  {(!v.scene || v.const) && (
                    <label className="check small" title="Constant: never changes">
                      <input type="checkbox" checked={!!v.const} onChange={(e) => updVar(i, (x) => void (x.const = e.target.checked || undefined))} />
                      constant
                    </label>
                  )}
                  <button className="small ghost" onClick={() => setUsage({ ...usage, [v.name]: uses(v.name) })}>
                    uses{usage[v.name] !== undefined ? ` (${usage[v.name]})` : ''}
                  </button>
                </div>
                <div className="row gap wrap small">
                  <span className="muted">folder</span>
                  <CategoryInput list="var-cats" value={v.category ?? ''} onCommit={(c) => setCategory('v', i, c)} />
                </div>
                {(scopes.length > 0 || v.scene) && (
                  <div className="row gap small">
                    <span className="muted">scope</span>
                    <select
                      className={`grow scope-select ${v.scene && !scope ? 'invalid' : ''}`}
                      value={v.scene ?? ''}
                      title="Global: kept in GameState for the whole game. A scene: resets to its start value every time that scene starts, and only that scene can use it."
                      onChange={(e) =>
                        updVar(i, (x) => {
                          if (e.target.value) {
                            x.scene = e.target.value
                            delete x.const
                          } else delete x.scene
                        })
                      }
                    >
                      <option value="">Global (GameState)</option>
                      {v.scene && !scope && <option value={v.scene}>(missing scene)</option>}
                      {scopes.map((r) => (
                        <option key={r.root} value={r.root}>
                          Only in {r.label.replace(/^▶ /, '')}
                        </option>
                      ))}
                    </select>
                  </div>
                )}
                {scope && <div className="muted small">Resets when “{scope.label.replace(/^▶ /, '')}” starts · not saved in GameState</div>}
              </div>
            )
          })}
        </Folder>
      ))}
      <button className="wide" onClick={() => edit((d) => void (d as Project).variables.push({ name: fresh('new_variable'), value: { int: 0 } }))}>
        <Plus />Variable
      </button>

      <div className="section-title">Lists</div>
      <div className="muted small">A set of named items: inventory, clues, or a state like weather (one item at a time).</div>
      {listFolders.map((g) => (
        <Folder
          key={`l:${g.name}`}
          kind="l"
          name={g.name}
          count={g.items.length}
          collapsed={collapsed.has(`l:${g.name}`)}
          onToggle={() => toggle(`l:${g.name}`)}
          onDrop={(i) => setCategory('l', i, g.name)}
          onRename={(to) => renameFolder('l', g.name, to)}
          onAdd={() => edit((d) => void (d as Project).lists.push({ name: fresh('new_list'), items: [], initial: [], ...(g.name ? { category: g.name } : {}) }))}
        >
          {g.items.map(({ item: l, index: i }) => (
            <div key={i} className="card var-card">
              <div className="row gap">
                {listFolders.length > 1 && <DragHandle kind="l" index={i} />}
                <NameInput
                  value={l.name}
                  onRename={(name) =>
                    edit((d) => {
                      const p = d as Project
                      renameVariable(p, p.lists[i].name, name)
                      p.lists[i].name = name
                    })
                  }
                  taken={(n) => n !== l.name && taken(n)}
                />
                <button className="small ghost" onClick={() => setUsage({ ...usage, [l.name]: uses(l.name) })}>
                  uses{usage[l.name] !== undefined ? ` (${usage[l.name]})` : ''}
                </button>
                <button className="small ghost" title="Delete" onClick={() => edit((d) => void (d as Project).lists.splice(i, 1))}>
                  ×
                </button>
              </div>
              <div className="muted small">Items (tick = present at start)</div>
              <div className="row gap wrap">
                {l.items.map((it, j) => (
                  <span key={j} className="item-chip">
                    <input
                      type="checkbox"
                      checked={l.initial.includes(it)}
                      onChange={(e) => updList(i, (x) => void (x.initial = e.target.checked ? [...x.initial, it] : x.initial.filter((y) => y !== it)))}
                    />
                    <input
                      className="item-name"
                      value={it}
                      onChange={(e) => {
                        const name = slug(e.target.value)
                        edit((d) => {
                          const p = d as Project
                          const list = p.lists[i]
                          const old = list.items[j]
                          list.items[j] = name
                          list.initial = list.initial.map((x) => (x === old ? name : x))
                          // rename qualified references
                          const json = JSON.stringify(p.nodes).split(`"${list.name}.${old}"`).join(`"${list.name}.${name}"`)
                          p.nodes = JSON.parse(json)
                        }, `item:${i}:${j}`)
                      }}
                    />
                    <button
                      className="ghost"
                      onClick={() =>
                        updList(i, (x) => {
                          x.initial = x.initial.filter((y) => y !== x.items[j])
                          x.items.splice(j, 1)
                        })
                      }
                    >
                      ×
                    </button>
                  </span>
                ))}
                <button className="small" onClick={() => updList(i, (x) => void x.items.push(`item${x.items.length + 1}`))}>
                  <Plus />item
                </button>
              </div>
              <div className="row gap small">
                <span className="muted">folder</span>
                <CategoryInput list="list-cats" value={l.category ?? ''} onCommit={(c) => setCategory('l', i, c)} />
              </div>
            </div>
          ))}
        </Folder>
      ))}
      <button className="wide" onClick={() => edit((d) => void (d as Project).lists.push({ name: fresh('new_list'), items: [], initial: [] }))}>
        <Plus />List
      </button>
    </div>
  )
}

/** A collapsible folder of variables or lists; dropping a card's handle on it moves the card here. */
function Folder(props: {
  kind: Kind
  name: string
  count: number
  collapsed: boolean
  onToggle: () => void
  onDrop: (index: number) => void
  onRename: (to: string) => void
  onAdd: () => void
  children: ReactNode
}) {
  const [over, setOver] = useState(false)
  const [renaming, setRenaming] = useState<string | null>(null)
  const accepts = (e: React.DragEvent) => e.dataTransfer.types.includes(`${DRAG_TYPE}-${props.kind}`)
  return (
    <div
      className={`var-folder ${over ? 'drop' : ''}`}
      onDragOver={(e) => {
        if (!accepts(e)) return
        e.preventDefault()
        e.dataTransfer.dropEffect = 'move'
        setOver(true)
      }}
      onDragLeave={(e) => {
        if (!(e.currentTarget as HTMLElement).contains(e.relatedTarget as Node)) setOver(false)
      }}
      onDrop={(e) => {
        setOver(false)
        const i = Number(e.dataTransfer.getData(`${DRAG_TYPE}-${props.kind}`))
        if (accepts(e) && Number.isInteger(i)) {
          e.preventDefault()
          props.onDrop(i)
        }
      }}
    >
      <div className="var-folder-head row gap">
        <button className="ghost folder-toggle" onClick={props.onToggle} title={props.collapsed ? 'Open' : 'Close'}>
          {props.collapsed ? '▸' : '▾'}
        </button>
        {renaming !== null ? (
          <input
            className="grow small"
            autoFocus
            value={renaming}
            onChange={(e) => setRenaming(e.target.value)}
            onBlur={() => {
              if (renaming.trim() !== props.name) props.onRename(renaming)
              setRenaming(null)
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter') (e.target as HTMLInputElement).blur()
              if (e.key === 'Escape') setRenaming(null)
            }}
          />
        ) : (
          <span className={`grow folder-name ${props.name ? '' : 'muted'}`} onDoubleClick={() => props.name && setRenaming(props.name)} onClick={props.onToggle}>
            {props.name || 'Uncategorized'} <span className="muted small">{props.count}</span>
          </span>
        )}
        {props.name && renaming === null && (
          <button className="small ghost" title="Rename folder" onClick={() => setRenaming(props.name)}>
            ✎
          </button>
        )}
        <button className="small ghost" title={`New ${props.kind === 'v' ? 'variable' : 'list'} in this folder`} onClick={props.onAdd}>
          <Plus />
        </button>
      </div>
      {!props.collapsed && <div className="var-folder-body">{props.children}</div>}
    </div>
  )
}

function DragHandle({ kind, index }: { kind: Kind; index: number }) {
  return (
    <span
      className="drag-handle"
      draggable
      title="Drag onto a folder"
      onDragStart={(e) => {
        e.dataTransfer.setData(`${DRAG_TYPE}-${kind}`, String(index))
        e.dataTransfer.effectAllowed = 'move'
      }}
    >
      ⠿
    </span>
  )
}

/** Folder name with suggestions; committed on blur / Enter (a new name makes a new folder). */
function CategoryInput({ value, list, onCommit }: { value: string; list: string; onCommit: (c: string) => void }) {
  const [draft, setDraft] = useState<string | null>(null)
  return (
    <input
      className="small cat-input"
      list={list}
      placeholder="none"
      value={draft ?? value}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => {
        if (draft !== null && draft.trim() !== value.trim()) onCommit(draft)
        setDraft(null)
      }}
      onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()}
    />
  )
}

function NameInput({ value, onRename, taken }: { value: string; onRename: (n: string) => void; taken: (n: string) => boolean }) {
  const [draft, setDraft] = useState<string | null>(null)
  const v = draft ?? value
  const clean = slug(v)
  const bad = !clean || taken(clean)
  return (
    <input
      className={`mono grow ${bad && draft !== null ? 'invalid' : ''}`}
      value={v}
      title="Renaming updates every use"
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => {
        if (draft !== null && !bad && clean !== value) onRename(clean)
        setDraft(null)
      }}
      onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()}
    />
  )
}

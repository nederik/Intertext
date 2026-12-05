// Visual expression builder: every expression is a pill with a "kind" menu and typed fields.

import { useState } from 'react'
import { useStore } from '../model/store'
import { findNode, nodeLabel } from '../model/ops'
import type { BinOp, Expr, Project, Value } from '../model/types'
import { NodePicker } from './NodePicker'

type Kind =
  | 'number' | 'text' | 'bool' | 'items' | 'nodeRef'
  | 'variable' | 'compare' | 'logic' | 'not' | 'math' | 'neg' | 'has'
  | 'listFn' | 'numFn' | 'random' | 'visits' | 'turnsSince' | 'turns' | 'picked' | 'call' | 'gcall' | 'signalCount'

const KIND_LABEL: Record<Kind, string> = {
  number: 'Number',
  text: 'Text',
  bool: 'Yes / No',
  items: 'List items',
  nodeRef: 'Node',
  variable: 'Variable',
  compare: 'Compare',
  logic: 'And / Or',
  not: 'Not',
  math: 'Math',
  neg: 'Negative',
  has: 'List contains',
  listFn: 'List function',
  numFn: 'Number function',
  random: 'Random number',
  visits: 'Times visited',
  turnsSince: 'Turns since visit',
  turns: 'Choices made',
  picked: 'Times choice picked',
  call: 'Story function',
  gcall: 'Game function',
  signalCount: 'Times signal arrived',
}

const GROUPS: [string, Kind[]][] = [
  ['Values', ['number', 'text', 'bool', 'items', 'nodeRef', 'variable']],
  ['Logic', ['compare', 'logic', 'not', 'has']],
  ['Math', ['math', 'neg', 'numFn', 'random']],
  ['Lists', ['listFn']],
  ['Story state', ['visits', 'turnsSince', 'turns', 'picked', 'signalCount']],
  ['Functions', ['call', 'gcall']],
]

const LIST_FNS = ['count', 'min', 'max', 'randomItem', 'all', 'next', 'prev']
const NUM_FNS = ['int', 'float', 'floor', 'ceil', 'abs', 'minOf', 'maxOf']

export function kindOf(e: Expr): Kind {
  if ('lit' in e) {
    const v = e.lit
    if ('int' in v || 'float' in v) return 'number'
    if ('str' in v) return 'text'
    if ('bool' in v) return 'bool'
    if ('list' in v) return 'items'
    return 'nodeRef'
  }
  if ('var' in e) return 'variable'
  if ('un' in e) return e.un === 'not' ? 'not' : 'neg'
  if ('bin' in e) {
    if (['==', '!=', '<', '<=', '>', '>='].includes(e.bin)) return 'compare'
    if (e.bin === 'and' || e.bin === 'or') return 'logic'
    if (e.bin === 'has' || e.bin === 'hasnt') return 'has'
    return 'math'
  }
  if ('fn' in e) return e.fn === 'random' ? 'random' : LIST_FNS.includes(e.fn) ? 'listFn' : 'numFn'
  if ('visits' in e) return 'visits'
  if ('turnsSince' in e) return 'turnsSince'
  if ('turns' in e) return 'turns'
  if ('choiceCount' in e) return 'picked'
  if ('call' in e) return 'call'
  if ('signalCount' in e) return 'signalCount'
  return 'gcall'
}

export function variableNames(p: Project): { name: string; group: string }[] {
  const params = new Set<string>()
  for (const n of p.nodes) for (const prm of 'params' in n ? n.params : []) params.add(prm.name)
  return [
    ...p.variables.map((v) => ({ name: v.name, group: v.const ? 'Constants' : v.scene ? 'Scene-local' : v.category?.trim() || 'Variables' })),
    ...p.lists.map((l) => ({ name: l.name, group: l.category?.trim() ? `Lists · ${l.category.trim()}` : 'Lists' })),
    ...[...params].map((name) => ({ name, group: 'Parameters' })),
  ]
}

function defaultFor(kind: Kind, cur: Expr, p: Project): Expr {
  const firstVar = p.variables[0]?.name ?? p.lists[0]?.name ?? ''
  const firstList = p.lists[0]?.name ?? ''
  switch (kind) {
    case 'number': return { lit: { int: 0 } }
    case 'text': return { lit: { str: '' } }
    case 'bool': return { lit: { bool: true } }
    case 'items': return { lit: { list: [] } }
    case 'nodeRef': return { lit: { node: null } }
    case 'variable': return { var: firstVar }
    case 'compare': return { bin: '==', a: { var: firstVar }, b: { lit: { int: 0 } } }
    case 'logic': return { bin: 'and', a: cur, b: { lit: { bool: true } } }
    case 'not': return { un: 'not', a: cur }
    case 'math': return { bin: '+', a: cur, b: { lit: { int: 1 } } }
    case 'neg': return { un: 'neg', a: cur }
    case 'has': return { bin: 'has', a: { var: firstList }, b: { lit: { list: [] } } }
    case 'listFn': return { fn: 'count', args: [{ var: firstList }] }
    case 'numFn': return { fn: 'int', args: [cur] }
    case 'random': return { fn: 'random', args: [{ lit: { int: 1 } }, { lit: { int: 6 } }] }
    case 'visits': return { visits: '' }
    case 'turnsSince': return { turnsSince: '' }
    case 'turns': return { turns: true }
    case 'picked': return { choiceCount: { node: '', choice: '' } }
    case 'call': return { call: p.nodes.find((n) => n.type === 'function')?.id ?? '', args: [] }
    case 'gcall': return { gcall: p.gameFunctions[0]?.name ?? '', args: [] }
    case 'signalCount': return { signalCount: p.gameSignals[0]?.name ?? '' }
  }
}

/** Whether the project has anything an expression of this kind could refer to. */
function hasSubject(p: Project, kind: Kind): boolean {
  switch (kind) {
    case 'variable': return variableNames(p).length > 0
    case 'items':
    case 'has':
    case 'listFn': return p.lists.length > 0
    case 'picked': return p.nodes.some((n) => n.type === 'block' && n.choices.length > 0)
    case 'call': return p.nodes.some((n) => n.type === 'function')
    case 'gcall': return p.gameFunctions.length > 0
    case 'signalCount': return p.gameSignals.length > 0
    default: return true
  }
}

/** The names the game lists for the variable `e` reads (C# `[DialogueChoices]` or GDScript `## @dialogue_choices`), if it is one. */
export function choicesFor(p: Project, e: Expr): string[] | undefined {
  return 'var' in e ? p.gameChoices?.find((c) => c.variable === e.var)?.options : undefined
}

const OTHER_LITERALS: Kind[] = ['number', 'bool', 'items', 'nodeRef']

export function ExprEditor(props: { value: Expr | null | undefined; onChange: (e: Expr) => void; depth?: number; choices?: string[] }) {
  const project = useStore((s) => s.project)!
  const e: Expr = props.value ?? { lit: { bool: true } }
  // Where only listed names make sense, a typed-in value is a pick from that list.
  const choices = 'lit' in e ? props.choices : undefined
  const kind = choices ? 'text' : kindOf(e)
  const depth = props.depth ?? 0
  const set = props.onChange
  // Kinds with nothing to refer to are left out (the current one always stays).
  const offered = (k: Kind) => hasSubject(project, k) && !(props.choices && OTHER_LITERALS.includes(k))
  const groups = GROUPS.map(([g, kinds]) => [g, kinds.filter((k) => k === kind || offered(k))] as const).filter(([, kinds]) => kinds.length > 0)
  const sub: Sub = (child, on, listed) => <ExprEditor value={child} onChange={on} depth={depth + 1} choices={listed} />

  return (
    <span className={`expr depth-${depth % 3}`}>
      <select className="expr-kind" value={kind} onChange={(ev) => set(defaultFor(ev.target.value as Kind, e, project))} title="Kind of value">
        {groups.map(([g, kinds]) => (
          <optgroup key={g} label={g}>
            {kinds.map((k) => (
              <option key={k} value={k}>
                {KIND_LABEL[k]}
              </option>
            ))}
          </optgroup>
        ))}
      </select>
      <ExprFields e={e} kind={kind} set={set} sub={sub} project={project} choices={choices} />
    </span>
  )
}

type Sub = (child: Expr, on: (x: Expr) => void, choices?: string[]) => React.ReactNode

function ExprFields({ e, kind, set, sub, project, choices }: { e: Expr; kind: Kind; set: (e: Expr) => void; sub: Sub; project: Project; choices?: string[] }) {
  switch (kind) {
    case 'number':
    case 'text':
    case 'bool':
    case 'items':
    case 'nodeRef':
      return <ValueField value={(e as { lit: Value }).lit} choices={choices} onChange={(v) => set({ lit: v })} />
    case 'variable':
      return <VarSelect value={(e as { var: string }).var} onChange={(v) => set({ var: v })} />
    case 'compare':
    case 'logic':
    case 'math':
    case 'has': {
      const b = e as { bin: BinOp; a: Expr; b: Expr }
      // Compared with a variable that has listed names, the other side is picked from them.
      const forA = kind === 'compare' ? choicesFor(project, b.b) : undefined
      const forB = kind === 'compare' ? choicesFor(project, b.a) : undefined
      const ops: BinOp[] =
        kind === 'compare' ? (forA || forB ? [...new Set<BinOp>(['==', '!=', b.bin])] : ['==', '!=', '<', '<=', '>', '>=']) : kind === 'logic' ? ['and', 'or'] : kind === 'has' ? ['has', 'hasnt'] : ['+', '-', '*', '/', '%']
      const label: Partial<Record<BinOp, string>> = { '==': '=', '!=': '≠', '<=': '≤', '>=': '≥', has: 'contains', hasnt: 'lacks', '*': '×', '/': '÷' }
      return (
        <>
          {sub(b.a, (a) => set({ ...b, a }), forA)}
          <select className="expr-op" value={b.bin} onChange={(ev) => set({ ...b, bin: ev.target.value as BinOp })}>
            {ops.map((o) => (
              <option key={o} value={o}>
                {label[o] ?? o}
              </option>
            ))}
          </select>
          {sub(b.b, (x) => set({ ...b, b: x }), forB)}
        </>
      )
    }
    case 'not':
    case 'neg': {
      const u = e as { un: 'not' | 'neg'; a: Expr }
      return <>{sub(u.a, (a) => set({ ...u, a }))}</>
    }
    case 'listFn':
    case 'numFn':
    case 'random': {
      const f = e as { fn: string; args: Expr[] }
      const names = kind === 'listFn' ? LIST_FNS : kind === 'numFn' ? NUM_FNS : ['random']
      const arity = ['minOf', 'maxOf', 'random'].includes(f.fn) ? 2 : 1
      const args = [...f.args]
      while (args.length < arity) args.push({ lit: { int: 0 } })
      return (
        <>
          {kind !== 'random' && (
            <select className="expr-op" value={f.fn} onChange={(ev) => set({ ...f, fn: ev.target.value })}>
              {names.map((n) => (
                <option key={n}>{n}</option>
              ))}
            </select>
          )}
          {kind === 'random' && <span className="expr-word">from</span>}
          {args.slice(0, arity).map((a, i) => (
            <span key={i} className="expr-arg">
              {kind === 'random' && i === 1 && <span className="expr-word">to</span>}
              {sub(a, (x) => set({ ...f, args: args.map((y, j) => (j === i ? x : y)).slice(0, arity) }))}
            </span>
          ))}
        </>
      )
    }
    case 'visits':
      return <NodeRefField value={(e as { visits: string }).visits} onChange={(id) => set({ visits: id })} />
    case 'turnsSince':
      return <NodeRefField value={(e as { turnsSince: string }).turnsSince} onChange={(id) => set({ turnsSince: id })} />
    case 'turns':
      return null
    case 'picked': {
      const c = (e as { choiceCount: { node: string; choice: string } }).choiceCount
      const node = findNode(project, c.node)
      return (
        <>
          <NodeRefField value={c.node} onChange={(id) => set({ choiceCount: { node: id, choice: '' } })} onlyBlocks />
          <select className="expr-op" value={c.choice} onChange={(ev) => set({ choiceCount: { ...c, choice: ev.target.value } })}>
            <option value="">choice…</option>
            {node?.type === 'block' &&
              node.choices.map((ch, i) => (
                <option key={ch.id} value={ch.id}>
                  {i + 1}. {ch.shown.map((t) => (t.t === 'text' ? t.v : '{…}')).join('').slice(0, 40)}
                </option>
              ))}
          </select>
        </>
      )
    }
    case 'call': {
      const c = e as { call: string; args: Expr[] }
      const fns = project.nodes.filter((n) => n.type === 'function')
      const fn = findNode(project, c.call)
      const params = fn?.type === 'function' ? fn.params : []
      return (
        <>
          <select className="expr-op" value={c.call} onChange={(ev) => set({ call: ev.target.value, args: [] })}>
            <option value="">function…</option>
            {fns.map((f) => (
              <option key={f.id} value={f.id}>
                {nodeLabel(f)}
              </option>
            ))}
          </select>
          {params.map((prm, i) => (
            <span key={prm.name} className="expr-arg">
              <span className="expr-word">{prm.name}</span>
              {prm.ref ? (
                <VarSelect value={(c.args[i] as { var?: string })?.var ?? ''} onChange={(v) => set({ ...c, args: params.map((_, j) => (j === i ? { var: v } : c.args[j] ?? { lit: { int: 0 } })) })} />
              ) : (
                sub(c.args[i] ?? { lit: { int: 0 } }, (x) => set({ ...c, args: params.map((_, j) => (j === i ? x : c.args[j] ?? { lit: { int: 0 } })) }))
              )}
            </span>
          ))}
        </>
      )
    }
    case 'signalCount': {
      const sc = (e as { signalCount: string }).signalCount
      const known = project.gameSignals.some((s) => s.name === sc)
      return (
        <select className={`expr-op ${sc && !known ? 'invalid' : ''}`} value={sc} onChange={(ev) => set({ signalCount: ev.target.value })} title="How many times the game sent this signal (0 if never)">
          {!known && <option value={sc}>{sc ? `${sc} (not in the game code)` : 'signal…'}</option>}
          {project.gameSignals.map((s) => (
            <option key={s.name} value={s.name} title={s.doc}>
              {s.name}
            </option>
          ))}
        </select>
      )
    }
    case 'gcall': {
      const g = e as { gcall: string; args: Expr[] }
      const def = project.gameFunctions.find((f) => f.name === g.gcall)
      return (
        <>
          <select className="expr-op" value={g.gcall} onChange={(ev) => set({ gcall: ev.target.value, args: [] })}>
            <option value="">game function…</option>
            {project.gameFunctions.map((f) => (
              <option key={f.name}>{f.name}</option>
            ))}
          </select>
          {(def?.params ?? []).map((t, i) => (
            <span key={i} className="expr-arg">
              <span className="expr-word">{t}</span>
              {sub(g.args[i] ?? { lit: { int: 0 } }, (x) => set({ ...g, args: (def?.params ?? []).map((_, j) => (j === i ? x : g.args[j] ?? { lit: { int: 0 } })) }))}
            </span>
          ))}
        </>
      )
    }
  }
}

export function VarSelect({ value, onChange, writableOnly }: { value: string; onChange: (v: string) => void; writableOnly?: boolean }) {
  const project = useStore((s) => s.project)!
  const names = variableNames(project).filter((v) => !writableOnly || v.group !== 'Constants')
  const groups = [...new Set(names.map((n) => n.group))]
  return (
    <select className="expr-var" value={value} onChange={(e) => onChange(e.target.value)}>
      {!names.some((n) => n.name === value) && <option value={value}>{value || 'variable…'}</option>}
      {groups.map((g) => (
        <optgroup key={g} label={g}>
          {names
            .filter((n) => n.group === g)
            .map((n) => (
              <option key={n.name}>{n.name}</option>
            ))}
        </optgroup>
      ))}
    </select>
  )
}

/** One of the names the game lists; a value that is not one of them shows as wrong. */
function ChoiceSelect({ choices, value, onChange }: { choices: string[]; value: string | undefined; onChange: (v: string) => void }) {
  const known = value !== undefined && (value === '' || choices.includes(value))
  return (
    <select className={`expr-op ${value && !known ? 'invalid' : ''}`} value={known ? value : '?'} onChange={(e) => onChange(e.target.value)}>
      {!known && (
        <option value="?" disabled>
          {value ? `${value} (not in the game code)` : 'choose…'}
        </option>
      )}
      <option value="">(empty)</option>
      {choices.map((c) => (
        <option key={c}>{c}</option>
      ))}
    </select>
  )
}

export function ValueField({ value, onChange, choices }: { value: Value; onChange: (v: Value) => void; choices?: string[] }) {
  const project = useStore((s) => s.project)!
  const [text, setText] = useState<string | null>(null)
  const type = Object.keys(value)[0]
  if (choices) return <ChoiceSelect choices={choices} value={'str' in value ? value.str : undefined} onChange={(str) => onChange({ str })} />
  if ('int' in value || 'float' in value) {
    const shown = text ?? String('int' in value ? value.int : value.float)
    return (
      <input
        className="expr-num"
        value={shown}
        inputMode="decimal"
        onChange={(e) => {
          setText(e.target.value)
          const s = e.target.value.trim().replace(',', '.')
          if (/^-?\d+$/.test(s)) onChange({ int: Number(s) })
          else if (s !== '' && !Number.isNaN(Number(s))) onChange({ float: Number(s) })
        }}
        onBlur={() => setText(null)}
      />
    )
  }
  if ('str' in value)
    return (
      <textarea
        className="expr-str"
        rows={1}
        value={value.str}
        placeholder="text"
        spellCheck={false}
        onKeyDown={(e) => e.key === 'Enter' && e.preventDefault()}
        onChange={(e) => onChange({ str: e.target.value.replace(/[\r\n]+/g, ' ') })}
      />
    )
  if ('bool' in value)
    return (
      <select className="expr-op" value={String(value.bool)} onChange={(e) => onChange({ bool: e.target.value === 'true' })}>
        <option value="true">yes</option>
        <option value="false">no</option>
      </select>
    )
  if ('node' in value) return <NodeRefField value={value.node ?? ''} onChange={(id) => onChange({ node: id || null })} />
  if ('list' in value) return <ItemsField value={value.list} onChange={(list) => onChange({ list })} lists={project.lists} />
  return <span>{type}</span>
}

function ItemsField({ value, onChange, lists }: { value: string[]; onChange: (v: string[]) => void; lists: Project['lists'] }) {
  const [open, setOpen] = useState(false)
  const label = value.length ? value.map((v) => v.split('.').slice(1).join('.')).join(', ') : 'none'
  return (
    <span className="items-field">
      <button className="chip-btn" onClick={() => setOpen(!open)}>
        ({label}) ▾
      </button>
      {open && (
        <div className="items-pop" onMouseLeave={() => setOpen(false)}>
          {lists.map((l) => (
            <div key={l.name}>
              <div className="muted small">{l.name}</div>
              {l.items.map((it) => {
                const q = `${l.name}.${it}`
                return (
                  <label key={q} className="check">
                    <input type="checkbox" checked={value.includes(q)} onChange={(e) => onChange(e.target.checked ? [...value, q] : value.filter((x) => x !== q))} />
                    {it}
                  </label>
                )
              })}
            </div>
          ))}
          {!lists.length && <div className="muted small">Declare a list in the Variables panel first.</div>}
        </div>
      )}
    </span>
  )
}

export function NodeRefField({ value, onChange, onlyBlocks }: { value: string; onChange: (id: string) => void; onlyBlocks?: boolean }) {
  const project = useStore((s) => s.project)!
  const [picking, setPicking] = useState(false)
  const n = findNode(project, value)
  return (
    <>
      <button className="chip-btn" onClick={() => setPicking(true)}>
        {n ? nodeLabel(n) : 'pick node…'}
      </button>
      {picking && (
        <NodePicker
          title="Pick a node"
          types={onlyBlocks ? ['block'] : undefined}
          onPick={(id) => {
            onChange(id)
            setPicking(false)
          }}
          onClose={() => setPicking(false)}
        />
      )}
    </>
  )
}

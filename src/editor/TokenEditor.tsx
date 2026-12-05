// Rich text editor for dialogue text: plain text plus chips for variables, conditional text and
// variations (sequence / cycle / once / shuffle). Fully button driven.

import { useEffect, useRef, useState } from 'react'
import { useStore } from '../model/store'
import { exprText } from '../model/ops'
import type { Project, Token, VaryKind } from '../model/types'
import { ExprEditor } from './ExprEditor'
import { Plus } from '../app/icons'

export function normalize(tokens: Token[]): Token[] {
  const out: Token[] = []
  for (const t of tokens) {
    const last = out[out.length - 1]
    if (t.t === 'text' && last?.t === 'text') out[out.length - 1] = { t: 'text', v: last.v + t.v }
    else out.push(t)
  }
  return out.filter((t, i) => !(t.t === 'text' && t.v === '' && out.length > 1 && i !== out.length - 1))
}

function AutoText(props: { value: string; onChange: (v: string) => void; placeholder?: string; autoFocus?: boolean }) {
  const ref = useRef<HTMLTextAreaElement>(null)
  useEffect(() => {
    const el = ref.current
    if (!el) return
    el.style.height = '0px'
    el.style.height = el.scrollHeight + 'px'
  }, [props.value])
  return (
    <textarea
      ref={ref}
      rows={1}
      className="auto-text"
      value={props.value}
      placeholder={props.placeholder}
      autoFocus={props.autoFocus}
      spellCheck={false}
      onChange={(e) => props.onChange(e.target.value)}
    />
  )
}

const VARY_LABEL: Record<VaryKind, string> = {
  sequence: 'Sequence (stops at last)',
  cycle: 'Cycle (loops)',
  once: 'Once each (then nothing)',
  shuffle: 'Random each time',
}

export function TokenEditor(props: { value: Token[]; onChange: (t: Token[]) => void; placeholder?: string; compact?: boolean }) {
  const project = useStore((s) => s.project)!
  const tokens = props.value.length ? props.value : [{ t: 'text', v: '' } as Token]
  const [open, setOpen] = useState<number | null>(null)
  const set = (i: number, t: Token | null) => {
    const next = [...tokens]
    if (t) next[i] = t
    else next.splice(i, 1)
    props.onChange(normalize(next))
  }
  const add = (t: Token) => {
    const next = normalize([...tokens, t, { t: 'text', v: '' }])
    props.onChange(next)
    setOpen(next.findIndex((x) => x === t))
  }
  const firstVar = project.variables[0]?.name ?? project.lists[0]?.name ?? ''

  return (
    <div className={`tokens ${props.compact ? 'compact' : ''}`}>
      <div className="tokens-flow">
        {tokens.map((t, i) =>
          t.t === 'text' ? (
            <AutoText key={i} value={t.v} placeholder={i === 0 ? props.placeholder : ''} onChange={(v) => set(i, { t: 'text', v })} />
          ) : (
            <button key={i} className={`chip chip-${t.t} ${open === i ? 'open' : ''}`} onClick={() => setOpen(open === i ? null : i)} title="Edit">
              {chipLabel(t, project)}
            </button>
          ),
        )}
      </div>
      {open !== null && tokens[open] && tokens[open].t !== 'text' && (
        <div className="chip-editor">
          <ChipEditor token={tokens[open]} onChange={(t) => set(open, t)} />
          <div className="row gap">
            <button className="danger small" onClick={() => (set(open, null), setOpen(null))}>
              Remove
            </button>
            <button className="small" onClick={() => setOpen(null)}>
              Done
            </button>
          </div>
        </div>
      )}
      <div className="tokens-add">
        <button className="small ghost" title="Insert a variable's value into the text" onClick={() => add({ t: 'expr', e: { var: firstVar } })}>
          <Plus />{'{x}'} Value
        </button>
        <button className="small ghost" title="Text that depends on a condition" onClick={() => add({ t: 'cond', c: { var: firstVar }, then: [{ t: 'text', v: '' }], else: [] })}>
          <Plus />If text
        </button>
        <button className="small ghost" title="Text that changes on each visit" onClick={() => add({ t: 'vary', kind: 'sequence', key: newKey(), items: [[{ t: 'text', v: '' }], [{ t: 'text', v: '' }]] })}>
          <Plus />Variation
        </button>
      </div>
    </div>
  )
}

/** Variation counter key: only needs to be unique and stable once stored. */
function newKey() {
  return 'v_' + crypto.randomUUID().replace(/-/g, '').slice(0, 12)
}

function chipLabel(t: Token, p: Project): string {
  switch (t.t) {
    case 'expr':
      return `{${exprText(t.e, (id) => p.nodes.find((n) => n.id === id)?.title ?? id)}}`
    case 'cond':
      return `{if ${exprText(t.c)}}`
    case 'vary':
      return `{${t.kind}: ${t.items.length}}`
    default:
      return ''
  }
}

function ChipEditor({ token, onChange }: { token: Token; onChange: (t: Token) => void }) {
  switch (token.t) {
    case 'expr':
      return (
        <div>
          <div className="muted small">Shows this value in the text</div>
          <ExprEditor value={token.e} onChange={(e) => onChange({ ...token, e })} />
        </div>
      )
    case 'cond':
      return (
        <div className="stack">
          <div className="muted small">If</div>
          <ExprEditor value={token.c} onChange={(c) => onChange({ ...token, c })} />
          <div className="muted small">then show</div>
          <TokenEditor compact value={token.then} onChange={(then) => onChange({ ...token, then })} />
          <div className="muted small">otherwise show</div>
          <TokenEditor compact value={token.else} onChange={(e) => onChange({ ...token, else: e })} placeholder="(nothing)" />
        </div>
      )
    case 'vary':
      return (
        <div className="stack">
          <select value={token.kind} onChange={(e) => onChange({ ...token, kind: e.target.value as VaryKind })}>
            {(Object.keys(VARY_LABEL) as VaryKind[]).map((k) => (
              <option key={k} value={k}>
                {VARY_LABEL[k]}
              </option>
            ))}
          </select>
          {token.items.map((it, i) => (
            <div key={i} className="row gap top">
              <span className="muted small num">{i + 1}</span>
              <TokenEditor compact value={it} onChange={(v) => onChange({ ...token, items: token.items.map((x, j) => (j === i ? v : x)) })} />
              <button className="small ghost" title="Remove" onClick={() => onChange({ ...token, items: token.items.filter((_, j) => j !== i) })}>
                ×
              </button>
            </div>
          ))}
          <button className="small" onClick={() => onChange({ ...token, items: [...token.items, [{ t: 'text', v: '' }]] })}>
            <Plus />Variant
          </button>
        </div>
      )
    default:
      return null
  }
}

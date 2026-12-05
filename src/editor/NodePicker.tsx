import { useMemo, useState } from 'react'
import { useStore } from '../model/store'
import { fold, nodeLabel, plainText, TYPE_LABEL } from '../model/ops'
import type { DNode, NodeType } from '../model/types'

/** Searchable list of nodes. */
export function NodePicker(props: {
  title: string
  onPick: (id: string) => void
  onClose: () => void
  filter?: (n: DNode) => boolean
  types?: NodeType[]
}) {
  const project = useStore((s) => s.project)
  const [q, setQ] = useState('')
  const [active, setActive] = useState(0)
  const results = useMemo(() => {
    if (!project) return []
    const needle = fold(q.trim())
    return project.nodes
      .filter((n) => (!props.types || props.types.includes(n.type)) && (!props.filter || props.filter(n)))
      .map((n) => {
        const first = n.type === 'block' ? plainText(n.lines[0]?.text) : ''
        return { n, hay: fold(`${nodeLabel(n)} ${n.name} ${first}`), first }
      })
      .filter((x) => !needle || x.hay.includes(needle))
      .slice(0, 80)
  }, [project, q, props.types, props.filter])

  return (
    <div className="modal-back" onPointerDown={props.onClose}>
      <div className="modal picker" onPointerDown={(e) => e.stopPropagation()}>
        <div className="picker-title">{props.title}</div>
        <input
          autoFocus
          placeholder="Search by title, name or text"
          value={q}
          onChange={(e) => {
            setQ(e.target.value)
            setActive(0)
          }}
          onKeyDown={(e) => {
            if (e.key === 'ArrowDown') setActive((a) => Math.min(a + 1, results.length - 1))
            if (e.key === 'ArrowUp') setActive((a) => Math.max(a - 1, 0))
            if (e.key === 'Enter' && results[active]) props.onPick(results[active].n.id)
            if (e.key === 'Escape') props.onClose()
          }}
        />
        <div className="picker-list">
          {results.map((r, i) => (
            <button key={r.n.id} className={i === active ? 'active' : ''} onClick={() => props.onPick(r.n.id)} onMouseEnter={() => setActive(i)}>
              <span className="picker-type">{TYPE_LABEL[r.n.type]}</span>
              <span className="picker-label">{nodeLabel(r.n)}</span>
              <span className="picker-sub">{r.first}</span>
            </button>
          ))}
          {!results.length && <div className="muted pad">No matching nodes</div>}
        </div>
      </div>
    </div>
  )
}

// Variable values and visit counts, shared by the Play panel (editable) and the Live game panel (read-only).

import { useMemo } from 'react'
import { useStore } from '../model/store'
import { findNode, nodeLabel, valueText } from '../model/ops'
import { choicesFor, ValueField } from '../editor/ExprEditor'
import type { Value } from '../model/types'

/** Watched (★) variables first; changed values are marked and flash. Without `onChange` it is read-only. */
export function VariableList({ variables, changed, onChange }: { variables: Record<string, Value>; changed: string[]; onChange?: (name: string, v: Value) => void }) {
  const watched = useStore((s) => s.watched)
  const project = useStore((s) => s.project)!
  // A new key per update restarts the flash of the values it changed.
  const flashKey = useMemo(() => Math.random(), [variables])
  const rows = Object.entries(variables).sort(([a], [b]) => Number(watched.includes(b)) - Number(watched.includes(a)))
  if (!rows.length) return <div className="muted small">No variables declared.</div>
  return (
    <>
      {rows.map(([name, v]) => {
        const on = watched.includes(name)
        const isChanged = changed.includes(name)
        return (
          <div key={name} className={`row between var-row ${isChanged ? 'changed' : ''}`}>
            {isChanged && <span key={flashKey} className="var-flash" />}
            <span className="row gap">
              <button className={`ghost watch-star ${on ? 'on' : ''}`} title={on ? 'Stop watching' : 'Watch: keep it at the top'} onClick={() => useStore.getState().toggleWatched(name)}>
                {on ? '★' : '☆'}
              </button>
              <span className="mono small">{name}</span>
            </span>
            {onChange ? <ValueField value={v} choices={choicesFor(project, { var: name })} onChange={(nv) => onChange(name, nv)} /> : <span className="mono small ellipsis">{valueText(v)}</span>}
          </div>
        )
      })}
    </>
  )
}

export function VisitList({ visits }: { visits: Record<string, number> }) {
  const project = useStore((s) => s.project)!
  if (!Object.keys(visits).length) return null
  return (
    <details>
      <summary className="small muted">Visit counts</summary>
      {Object.entries(visits)
        .sort((a, b) => b[1] - a[1])
        .slice(0, 40)
        .map(([id, n]) => (
          <div key={id} className="row between small">
            <span>{nodeLabel(findNode(project, id) ?? ({ id, name: id } as never))}</span>
            <span className="mono">{n}</span>
          </div>
        ))}
    </details>
  )
}

import { useStore } from '../model/store'
import { dialogueScenes, nodeLabel, charColor, cssColor } from '../model/ops'
import { makeNode, newId } from '../model/core'
import type { Group, Project } from '../model/types'
import { promptDialog } from '../app/dialogs'
import { rendererRef } from '../canvas/CanvasView'
import { Plus } from '../app/icons'

const GROUP_COLORS = ['#98e28c', '#8fb8e8', '#e8c46a', '#d68fd6', '#e8987a', '#7fd6c8']

/** Options for the "create" helpers: `key` merges a follow-up edit (placement) into the same undo step. */
export interface CreateOptions {
  key?: string
  fly?: boolean
}

export function createConversation(characterId: string, o: CreateOptions = {}): string {
  const s = useStore.getState()
  const p = s.project!
  const c = p.characters.find((x) => x.id === characterId)
  let entryId = ''
  s.edit((d) => {
    const proj = d as Project
    const entry = makeNode(proj, 'block', c?.displayName ?? characterId)
    if (entry.type !== 'block') return
    entry.character = characterId
    entry.name = proj.nodes.some((n) => n.name === characterId) ? entry.name : characterId
    entry.lines = [{ speaker: { kind: 'char', id: characterId }, text: [{ t: 'text', v: '...' }], tags: [] }]
    const ret = makeNode(proj, 'return', `${c?.displayName ?? characterId} returns`)
    entry.next = ret.id
    proj.nodes.push(entry, ret)
    entryId = entry.id
  }, o.key)
  s.select(entryId)
  if (o.fly !== false) setTimeout(() => rendererRef.current?.flyTo(entryId), 300)
  return entryId
}

export function createFunction(o: CreateOptions = {}): string {
  const s = useStore.getState()
  let id = ''
  s.edit((d) => {
    const proj = d as Project
    const fn = makeNode(proj, 'function', 'New function')
    const ret = makeNode(proj, 'return', 'result')
    if (fn.type === 'function' && ret.type === 'return') {
      fn.next = ret.id
      ret.value = { lit: { int: 0 } }
    }
    proj.nodes.push(fn, ret)
    id = fn.id
  }, o.key)
  s.select(id)
  if (o.fly !== false) setTimeout(() => rendererRef.current?.flyTo(id), 300)
  return id
}

export function createRootDialogue(o: CreateOptions = {}): string {
  const s = useStore.getState()
  let id = ''
  s.edit((d) => {
    const proj = d as Project
    const n = makeNode(proj, 'block', proj.start ? 'New scene' : 'Opening')
    proj.nodes.push(n)
    if (!proj.start) proj.start = n.id
    id = n.id
  }, o.key)
  s.select(id)
  if (o.fly !== false) setTimeout(() => rendererRef.current?.flyTo(id), 300)
  return id
}

/** Asks for a name and makes a group of these nodes. */
async function createGroup(nodes: string[]) {
  const name = await promptDialog('Group name', 'New group')
  if (!name || !nodes.length) return
  useStore.getState().edit((d) => {
    const proj = d as Project
    proj.groups.push({ id: newId(proj, 'g'), name, color: GROUP_COLORS[proj.groups.length % GROUP_COLORS.length], nodes: [...nodes] })
  })
}

export function StoryPanel() {
  const project = useStore((s) => s.project)!
  const select = useStore((s) => s.select)
  const selected = useStore((s) => s.selected)
  const edit = useStore((s) => s.edit)
  const go = (id: string) => select(id, true)
  const scenes = dialogueScenes(project)
  const functions = project.nodes.filter((n) => n.type === 'function')

  return (
    <div className="panel">
      <div className="section-title">Dialogue scenes</div>
      {scenes.map((n) => {
        const isStart = n.id === project.start
        return (
          <div key={n.id} className="row between list-row scene-row">
            <button className="list-item grow" onClick={() => go(n.id)} title={`Start it from the game with Start("${n.name}")`}>
              {isStart ? '▶ ' : ''}
              {nodeLabel(n)}
            </button>
            {isStart ? (
              <span className="muted small">start</span>
            ) : (
              <button className="small ghost scene-start" title="The story starts here (New Game)" onClick={() => edit((d) => void ((d as Project).start = n.id))}>
                Set as start
              </button>
            )}
          </div>
        )
      })}
      {!scenes.length && <div className="muted small">No scenes yet. Right-click the canvas to add one.</div>}

      <div className="section-title">Character conversations</div>
      {project.characters.map((c) => {
        const entry = project.nodes.find((n) => n.character === c.id)
        return (
          <div key={c.id} className="row between list-row">
            <span className="row gap">
              <span className="swatch" style={{ background: cssColor(charColor(c)) }} />
              {c.displayName}
            </span>
            {entry ? (
              <button className="small" onClick={() => go(entry.id)}>
                Go
              </button>
            ) : (
              <span className="muted small" title="Right-click the canvas to add it">none yet</span>
            )}
          </div>
        )
      })}

      <div className="section-title">Functions</div>
      {functions.map((f) => (
        <button key={f.id} className="list-item" onClick={() => go(f.id)}>
          ƒ {nodeLabel(f)}
        </button>
      ))}
      {!functions.length && <div className="muted small">No story functions yet. Right-click the canvas to add one.</div>}

      <div className="section-title">Groups</div>
      <div className="muted small">Coloured regions on the canvas, visible even when zoomed far out.</div>
      {project.groups.map((g) => (
        <GroupRow key={g.id} group={g} />
      ))}
      {selected.length > 0 ? (
        <button className="small" onClick={() => createGroup(selected)}>
          <Plus />New group from {selected.length > 1 ? `${selected.length} selected nodes` : 'selected node'}
        </button>
      ) : (
        <div className="muted small">Select nodes on the canvas to group them.</div>
      )}

    </div>
  )
}

function GroupRow({ group }: { group: Group }) {
  const edit = useStore((s) => s.edit)
  const selected = useStore((s) => s.selected)
  const upd = (fn: (g: Group) => void) =>
    edit((d) => {
      const g = (d as Project).groups.find((x) => x.id === group.id)
      if (g) fn(g)
    })
  return (
    <div className="group-row">
      <div className="row gap">
        <input type="color" value={group.color} onChange={(e) => upd((g) => void (g.color = e.target.value))} />
        <input className="grow" value={group.name} onChange={(e) => upd((g) => void (g.name = e.target.value))} />
        <button className="small ghost" title="Delete group" onClick={() => edit((d) => void ((d as Project).groups = (d as Project).groups.filter((x) => x.id !== group.id)))}>
          ×
        </button>
      </div>
      <div className="row gap small">
        <span className="muted">{group.nodes.length} nodes</span>
        {selected.some((x) => !group.nodes.includes(x)) && (
          <button className="small ghost" onClick={() => upd((g) => void (g.nodes = [...new Set([...g.nodes, ...selected])]))}>
            <Plus />selected
          </button>
        )}
        {selected.some((x) => group.nodes.includes(x)) && (
          <button className="small ghost" onClick={() => upd((g) => void (g.nodes = g.nodes.filter((x) => !selected.includes(x))))}>
            − selected
          </button>
        )}
        {group.nodes.length > 0 && (
          <button className="small ghost" onClick={() => useStore.getState().setHighlight(group.nodes)}>
            show
          </button>
        )}
      </div>
    </div>
  )
}

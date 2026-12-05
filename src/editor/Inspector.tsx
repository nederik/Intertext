import { useState } from 'react'
import { useStore } from '../model/store'
import { BODY_TYPES, canReturnValue, defaultArg, dialogueScenes, emptyCommand, findNode, inFunction, newCommand, nodeLabel, randomChances, TYPE_LABEL, charColor, cssColor } from '../model/ops'
import { addPassive, checkOptions, choiceChecks, diceLines, followPlacement, joinsOnward, makeNode, newChoice, passiveOptions, passives, passiveSpots, referencesTo, removeCheck, removePassive, setCheck, setDice, setPassive, slug, uniqueName, wirePassive, type CheckPart, type DiceLine, type PassiveLine, type SkillCheck } from '../model/core'
import type { BlockNode, Choice, DNode, Expr, GameEventParam, Line, NodeType, Param, Project, Token } from '../model/types'
import { choicesFor, ExprEditor, VarSelect } from './ExprEditor'
import { TokenEditor } from './TokenEditor'
import { NodePicker } from './NodePicker'
import { rendererRef } from '../canvas/CanvasView'
import { Plus } from '../app/icons'

/** Edits the node with id `id` in place. */
function useNodeEdit(id: string) {
  const edit = useStore((s) => s.edit)
  return <T extends DNode>(fn: (n: T, p: Project) => void, coalesce?: string) =>
    edit((p) => {
      const n = findNode(p as Project, id)
      if (n) fn(n as T, p as Project)
    }, coalesce)
}

export function Inspector() {
  const project = useStore((s) => s.project)
  const id = useStore((s) => s.selection)
  const selected = useStore((s) => s.selected)
  const problems = useStore((s) => s.problems)
  const several = project && selected.length > 1 ? selected.filter((x) => findNode(project, x)) : []
  if (project && several.length > 1) return <SeveralNodes project={project} ids={several} />
  const node = project && id ? findNode(project, id) : undefined
  if (!project || !node) {
    return (
      <aside className="inspector empty">
        <div className="muted pad">Select a node on the canvas to edit it.</div>
        <div className="muted pad small">
          Tips: scroll to zoom, drag to move around, right-click empty canvas to add a scene, right-click a node for more. What comes next is set
          here in the Inspector. Shift+drag selects several nodes, Ctrl+click adds or removes one.
        </div>
      </aside>
    )
  }
  const mine = problems.filter((p) => p.node === node.id)
  return (
    <aside className="inspector" key={node.id}>
      <Header node={node} project={project} />
      {mine.length > 0 && (
        <div className="problems-inline">
          {mine.map((p, i) => (
            <div key={i} className={p.severity}>
              {p.severity === 'error' ? '⛔' : '⚠'} {p.message}
            </div>
          ))}
        </div>
      )}
      <div className="inspector-body">
        {node.type === 'block' && <BlockEditor node={node} project={project} />}
        {node.type === 'set' && <SetEditor node={node} />}
        {node.type === 'condition' && <ConditionEditor node={node} />}
        {node.type === 'switch' && <SwitchEditor node={node} />}
        {node.type === 'call' && <CallEditor node={node} project={project} />}
        {node.type === 'return' && <ReturnEditor node={node} />}
        {node.type === 'jumpVar' && <JumpVarEditor node={node} />}
        {node.type === 'function' && <FunctionEditor node={node} />}
        {node.type === 'event' && <EventEditor node={node} project={project} />}
        {node.type === 'random' && <RandomEditor node={node} />}
        {node.type === 'waitSignal' && <WaitSignalEditor node={node} project={project} />}
        {node.type === 'end' && <div className="muted">Ends the whole conversation. The game gets an “ended” event.</div>}
        <NoteField node={node} />
      </div>
    </aside>
  )
}

/** Several nodes are selected: what can be done with all of them. */
function SeveralNodes({ project, ids }: { project: Project; ids: string[] }) {
  const counts = new Map<string, number>()
  for (const id of ids) {
    const label = TYPE_LABEL[findNode(project, id)!.type]
    counts.set(label, (counts.get(label) ?? 0) + 1)
  }
  return (
    <aside className="inspector">
      <div className="inspector-head">
        <span className="title-input">{ids.length} nodes selected</span>
        <div className="muted small">{[...counts].map(([label, n]) => `${n} × ${label}`).join(', ')}</div>
        <div className="muted small">Right-click one of them to copy, duplicate or delete them all. Drag one to move them all. Copies keep the connections between them; connections to other nodes are cleared.</div>
      </div>
    </aside>
  )
}

function Header({ node, project }: { node: DNode; project: Project }) {
  const upd = useNodeEdit(node.id)
  const select = useStore((s) => s.select)
  const refs = referencesTo(project, node.id).flatMap((r) => findNode(project, r) ?? [])
  return (
    <div className="inspector-head">
      <div className="row between">
        <span className="type-badge">{TYPE_LABEL[node.type]}</span>
      </div>
      <input
        className="title-input"
        value={node.title ?? ''}
        placeholder={TYPE_LABEL[node.type] + ' title'}
        onChange={(e) => {
          const title = e.target.value
          upd((n, p) => {
            const auto = !n.title || n.name === uniqueName(p, slug(n.title), n.id) || n.name === slug(n.title)
            n.title = title
            if (auto && !n.character && title.trim()) n.name = uniqueName(p, slug(title), n.id)
          }, `title:${node.id}`)
        }}
      />
      <div className="row gap small muted">
        <span>id name</span>
        <input
          className="mono small grow"
          value={node.name}
          onChange={(e) => upd((n, p) => void (n.name = uniqueName(p, slug(e.target.value) || 'node', n.id)), `name:${node.id}`)}
          title="Used by game code, e.g. DialogueRunner.Start(&quot;name&quot;)"
        />
      </div>
      {node.character && <div className="small muted">Conversation of {project.characters.find((c) => c.id === node.character)?.displayName ?? node.character}. The game starts it by this name; it returns to the caller at a Return node.</div>}
      {refs.length > 0 && (
        <div className="small muted">
          Reached from:{' '}
          {refs.slice(0, 6).map((r) => (
            <button key={r.id} className="link" onClick={() => select(r.id, true)}>
              {nodeLabel(r)}
            </button>
          ))}
          {refs.length > 6 && ` +${refs.length - 6}`}
        </div>
      )}
      {node.type === 'block' && <TriggerField node={node} project={project} />}
    </div>
  )
}

/** Scenes only: a game signal that starts this scene (queued while another conversation runs). */
function TriggerField({ node, project }: { node: BlockNode; project: Project }) {
  const upd = useNodeEdit(node.id)
  const isScene = dialogueScenes(project).some((s) => s.id === node.id)
  if (!isScene && !node.trigger) return null
  const known = project.gameSignals.some((s) => s.name === node.trigger)
  return (
    <div className="row gap small" title="When the game sends this signal, this scene starts. If a conversation is running, it starts right after it ends.">
      <span className="muted">Starts on signal</span>
      <select className={`grow ${node.trigger && !known ? 'invalid' : ''}`} value={node.trigger ?? ''} onChange={(e) => upd<BlockNode>((n) => void (n.trigger = e.target.value || undefined))}>
        <option value="">— only when the game starts it —</option>
        {node.trigger && !known && <option value={node.trigger}>{node.trigger} (not in the game code)</option>}
        {project.gameSignals.map((s) => (
          <option key={s.name} value={s.name} title={s.doc}>
            ⚡ {s.name}
          </option>
        ))}
      </select>
    </div>
  )
}

function NoteField({ node }: { node: DNode }) {
  const upd = useNodeEdit(node.id)
  return (
    <details className="section" open={!!node.note}>
      <summary>Writer's note</summary>
      <textarea className="note" value={node.note ?? ''} placeholder="Only visible in Intertext" onChange={(e) => upd((n) => void (n.note = e.target.value || undefined), `note:${node.id}`)} />
    </details>
  )
}

// ---------------- target field ----------------

const NEW_TYPES: NodeType[] = ['block', 'event', 'waitSignal', 'set', 'condition', 'switch', 'random', 'call', 'return', 'end', 'jumpVar']

export function TargetField(props: {
  value: string | null
  onChange: (id: string | null) => void
  allowBack?: boolean
  label?: string
  types?: NodeType[]
  /** A new node replaces the target instead of going in front of it (a call's conversation, an included block). */
  replace?: boolean
}) {
  const project = useStore((s) => s.project)!
  const select = useStore((s) => s.select)
  const [picking, setPicking] = useState(false)
  const [creating, setCreating] = useState(false)
  const target = props.value && props.value !== '@back' ? findNode(project, props.value) : undefined

  const create = (type: NodeType) => {
    let createdId = ''
    // The node being edited: the new one hangs from it.
    const from = useStore.getState().selection
    // Already connected: the new node goes in between and continues to the old target.
    const old = !props.replace && props.value && props.value !== '@back' ? props.value : null
    useStore.getState().edit((p) => {
      const n = makeNode(p as Project, type)
      if (old && 'next' in n) n.next = old
      if (old && n.type === 'random') n.branches[0].to = old
      ;(p as Project).nodes.push(n)
      createdId = n.id
      if (from) followPlacement(p, from, n.id)
    })
    props.onChange(createdId)
    setCreating(false)
    setTimeout(() => {
      select(createdId)
      rendererRef.current?.flyTo(createdId)
    }, 250)
  }

  return (
    <div className="target">
      {props.label && <span className="muted small">{props.label}</span>}
      {props.value === '@back' ? (
        <span className="target-name">↺ back to this block</span>
      ) : target ? (
        <button className="target-name link" onClick={() => select(target.id, true)} title="Go to target">
          → {nodeLabel(target)}
        </button>
      ) : (
        <span className="target-name missing">not connected</span>
      )}
      <div className="row gap">
        <button className="small" onClick={() => setCreating(!creating)}>
          <Plus />New
        </button>
        <button className="small" onClick={() => setPicking(true)}>
          Pick…
        </button>
        {props.allowBack && props.value !== '@back' && (
          <button className="small" onClick={() => props.onChange('@back')} title="Show this block's choices again">
            ↺
          </button>
        )}
        {props.value && (
          <button className="small ghost" onClick={() => props.onChange(null)} title="Disconnect">
            ×
          </button>
        )}
      </div>
      {creating && (
        <div className="new-menu">
          {(props.types ?? NEW_TYPES).map((t) => (
            <button key={t} className="small" onClick={() => create(t)}>
              {TYPE_LABEL[t]}
            </button>
          ))}
        </div>
      )}
      {picking && (
        <NodePicker
          title="Connect to…"
          types={props.types}
          onPick={(id) => {
            props.onChange(id)
            setPicking(false)
          }}
          onClose={() => setPicking(false)}
        />
      )}
    </div>
  )
}

// ---------------- block ----------------

function move<T>(arr: T[], i: number, d: number) {
  const j = i + d
  if (j < 0 || j >= arr.length) return
  ;[arr[i], arr[j]] = [arr[j], arr[i]]
}

/** ↑ ↓ of an entry in a list: nothing to reorder alone; at either end the useless arrow keeps its place unseen. */
function Reorder({ index, count, onMove }: { index: number; count: number; onMove: (d: number) => void }) {
  if (count < 2) return null
  return (
    <>
      <button className="small ghost reorder" title="Move up" disabled={index === 0} onClick={() => onMove(-1)}>
        ↑
      </button>
      <button className="small ghost reorder" title="Move down" disabled={index === count - 1} onClick={() => onMove(1)}>
        ↓
      </button>
    </>
  )
}

function BlockEditor({ node, project }: { node: BlockNode; project: Project }) {
  const upd = useNodeEdit(node.id)
  const lastCanJoin = joinsOnward(project, node.id)
  const checks = node.choices.length ? choiceChecks(project, node.id) : {}
  const dice = node.lines.length ? diceLines(project, node.id) : {}
  const noticed = node.lines.length ? passives(project, node.id) : {}
  const spots = passiveSpots(project, node.id)
  const select = useStore((s) => s.select)
  const edit = useStore((s) => s.edit)
  // The block the "where?" question is open for.
  const [placing, setPlacing] = useState<string | null>(null)
  const placePassive = (before: boolean) => {
    let made = ''
    edit((p) => {
      made = addPassive(p, node.id, before)
    })
    setPlacing(null)
    // On to the new block, where the noticed line is written.
    setTimeout(() => {
      select(made)
      rendererRef.current?.flyTo(made)
    }, 250)
  }
  const canInclude = (n: DNode) => n.id !== node.id && !node.includes.includes(n.id)
  return (
    <>
      <section className="section">
        <div className="section-title">Lines</div>
        {node.lines.map((l, i) => (
          <LineEditor
            key={i}
            line={l}
            index={i}
            count={node.lines.length}
            project={project}
            nodeId={node.id}
            dice={dice[i]}
            passive={noticed[i]}
            canJoin={i < node.lines.length - 1 || lastCanJoin}
            onChange={(fn, key) => upd<BlockNode>((n) => fn(n.lines[i]), key && `${node.id}:l${i}:${key}`)}
            onMove={(d) => upd<BlockNode>((n) => move(n.lines, i, d))}
            onDelete={() => upd<BlockNode>((n) => void n.lines.splice(i, 1))}
          />
        ))}
        <button className="wide" onClick={() => upd<BlockNode>((n) => void n.lines.push({ speaker: n.lines.at(-1)?.speaker ?? { kind: 'none' }, text: [], tags: [] }))}>
          <Plus />Line
        </button>
        {spots && (
          <button className="small ghost" title="No dice: a skill that is high enough notices something and an extra line is shown" onClick={() => setPlacing(placing === node.id ? null : node.id)}>
            <Plus />Passive check
          </button>
        )}
        {spots && placing === node.id && (
          <div className="new-menu">
            <span className="muted small">Where?</span>
            {spots.before && (
              <button className="small" title="Every arrow into this block goes through the check first" onClick={() => placePassive(true)}>
                Before this block
              </button>
            )}
            {spots.after && (
              <button className="small" title="Checked when this block's lines are over, on the way to where it leads" onClick={() => placePassive(false)}>
                After this block
              </button>
            )}
          </div>
        )}
      </section>

      <section className="section">
        <div className="section-title">Choices</div>
        {node.choices.length === 0 && node.includes.length === 0 && (
          <>
            <div className="muted small">No choices: the story continues to</div>
            <TargetField value={node.next} onChange={(to) => upd<BlockNode>((n) => void (n.next = to))} />
          </>
        )}
        {node.choices.map((c, i) => (
          <ChoiceEditor
            key={c.id}
            choice={c}
            index={i}
            count={node.choices.length}
            nodeId={node.id}
            check={checks[c.id]}
            onChange={(fn, key) => upd<BlockNode>((n) => fn(n.choices[i]), key && `${node.id}:c${c.id}:${key}`)}
            onMove={(d) => upd<BlockNode>((n) => move(n.choices, i, d))}
            onDelete={() => upd<BlockNode>((n) => void n.choices.splice(i, 1))}
          />
        ))}
        <button className="wide" onClick={() => upd<BlockNode>((n, p) => void n.choices.push(newChoice(p)))}>
          <Plus />Choice
        </button>
      </section>

      <details className="section" open={node.includes.length > 0}>
        <summary>Include choices from other blocks</summary>
        <div className="muted small">Their choices are added to this block's list (their lines are not played). Use ↺ on those choices to come back here.</div>
        {node.includes.map((inc, i) => (
          <div key={i} className="row gap">
            <TargetField value={inc} types={['block']} replace onChange={(to) => upd<BlockNode>((n) => void (to ? (n.includes[i] = to) : n.includes.splice(i, 1)))} />
          </div>
        ))}
        {project.nodes.some((n) => n.type === 'block' && canInclude(n)) ? (
          <IncludeAdder filter={canInclude} onAdd={(id) => upd<BlockNode>((n) => void n.includes.push(id))} />
        ) : (
          !node.includes.length && <div className="muted small">There is no other dialogue block to include yet.</div>
        )}
      </details>

      <details className="section" open={node.params.length > 0}>
        <summary>Parameters (for “Call & return”)</summary>
        <ParamsEditor params={node.params} onChange={(fn) => upd<BlockNode>((n) => fn(n.params))} />
      </details>
    </>
  )
}

function IncludeAdder({ filter, onAdd }: { filter: (n: DNode) => boolean; onAdd: (id: string) => void }) {
  const [open, setOpen] = useState(false)
  return (
    <>
      <button className="small" onClick={() => setOpen(true)}>
        <Plus />Include block
      </button>
      {open && (
        <NodePicker
          title="Include choices from…"
          types={['block']}
          filter={filter}
          onPick={(id) => {
            onAdd(id)
            setOpen(false)
          }}
          onClose={() => setOpen(false)}
        />
      )}
    </>
  )
}

function LineEditor(props: {
  line: Line
  index: number
  count: number
  project: Project
  nodeId: string
  /** Set when this is a dice result line. */
  dice?: DiceLine
  /** Set when the line starts with a passive tag. */
  passive?: PassiveLine
  /** Whether another line can follow this one, so that "join with next" means something. */
  canJoin: boolean
  onChange: (fn: (l: Line) => void, coalesce?: string) => void
  onMove: (d: number) => void
  onDelete: () => void
}) {
  const { line, project } = props
  const textSpeakers = project.variables.some((v) => 'str' in v.value) || project.nodes.some((n) => 'params' in n && n.params.length > 0)
  const speakerValue = line.speaker.kind === 'char' ? `char:${line.speaker.id}` : line.speaker.kind === 'var' ? `var:${line.speaker.name}` : 'none'
  const ch = line.speaker.kind === 'char' ? project.characters.find((c) => c.id === (line.speaker as { id: string }).id) : undefined
  const edit = useStore((s) => s.edit)
  const { dice, passive, nodeId, index } = props
  const diceParts = dice && checkOptions(project)
  const passiveParts = passive && passiveOptions(project)
  const lineTags = <LineTags line={line} canJoin={!dice && props.canJoin} onChange={props.onChange} />
  // A dice result line is written by the check; only its skill and difficulty can be picked.
  if (dice && diceParts) {
    return (
      <div className="line-card">
        <div className="row between">
          <span className="muted small">Dice result</span>
          <div className="row gap">
            <Reorder index={index} count={props.count} onMove={props.onMove} />
            {!dice.wired && (
              <button className="small ghost" onClick={props.onDelete} title="Delete line">
                ×
              </button>
            )}
          </div>
        </div>
        <div className="row gap wrap">
          <PartSelect label="Skill" parts={diceParts.skills} value={dice.skill} onChange={(s) => edit((p) => setDice(p, nodeId, index, s, dice.difficulty))} />
          <PartSelect label="Difficulty" numbered parts={diceParts.difficulties} value={dice.difficulty} onChange={(d) => edit((p) => setDice(p, nodeId, index, dice.skill, d))} />
        </div>
        <div className="dice-preview">{dice.preview}</div>
        {lineTags}
      </div>
    )
  }
  return (
    <div className="line-card" style={{ borderLeftColor: ch ? cssColor(charColor(ch)) : undefined }}>
      <div className="row between">
        <select
          className="speaker"
          value={speakerValue}
          onChange={(e) => {
            const v = e.target.value
            props.onChange((l) => {
              if (v === 'none') l.speaker = { kind: 'none' }
              else if (v.startsWith('char:')) l.speaker = { kind: 'char', id: v.slice(5) }
              else if (v === 'var') l.speaker = { kind: 'var', name: project.variables.find((x) => 'str' in x.value)?.name ?? '' }
            })
          }}
        >
          <option value="none">Narration</option>
          <optgroup label="Characters">
            {project.characters.map((c) => (
              <option key={c.id} value={`char:${c.id}`}>
                {c.displayName}
              </option>
            ))}
          </optgroup>
          {(textSpeakers || line.speaker.kind === 'var') && <option value={line.speaker.kind === 'var' ? speakerValue : 'var'}>Speaker from variable…</option>}
        </select>
        <div className="row gap">
          <Reorder index={props.index} count={props.count} onMove={props.onMove} />
          <button className="small ghost" onClick={props.onDelete} title="Delete line">
            ×
          </button>
        </div>
      </div>
      {line.speaker.kind === 'var' && (
        <div className="row gap small">
          <span className="muted">speaker id from</span>
          <VarSelect value={line.speaker.name} onChange={(v) => props.onChange((l) => void (l.speaker = { kind: 'var', name: v }))} />
        </div>
      )}
      {passive && passiveParts && (
        <div className="row gap wrap">
          <span className="muted small">Passive check</span>
          <PartSelect label="Skill" parts={passiveParts.skills} value={passive.skill} onChange={(s) => edit((p) => setPassive(p, nodeId, index, s, passive.difficulty, passive.once))} />
          {passive.difficulty ? (
            <>
              <PartSelect label="Difficulty" numbered parts={passiveParts.difficulties} value={passive.difficulty} onChange={(d) => edit((p) => setPassive(p, nodeId, index, passive.skill, d, passive.once))} />
              <label className="check small" title="Shown the first time only">
                <input type="checkbox" checked={passive.once} onChange={(e) => edit((p) => setPassive(p, nodeId, index, passive.skill, passive.difficulty, e.target.checked))} />
                only once
              </label>
            </>
          ) : (
            <button className="small" title="Nothing checks the skill yet. Adds the condition in front of this block." onClick={() => edit((p) => wirePassive(p, nodeId, index))}>
              <Plus />Check
            </button>
          )}
          <button className="small ghost" title="Remove the passive check. A written line stays and is then always shown; an empty block goes." onClick={() => edit((p) => removePassive(p, nodeId, index))}>
            ×
          </button>
        </div>
      )}
      {/* With a passive check the box holds the line after the tag. */}
      <TokenEditor value={passive ? passive.text : line.text} placeholder={passive ? 'What the skill notices…' : line.speaker.kind === 'none' ? 'Narration…' : 'What they say…'} onChange={(t) => props.onChange((l) => void (l.text = passive ? tagged(passive.prefix, t) : t), 'text')} />
      {lineTags}
    </div>
  )
}

/** The tags of a line, and "join with next". */
function LineTags({ line, canJoin, onChange }: { line: Line; canJoin: boolean; onChange: (fn: (l: Line) => void) => void }) {
  const [addingTag, setAddingTag] = useState(false)
  return (
      <div className="row gap wrap">
        {line.tags.map((t, i) => (
          <span key={i} className="tag">
            #{t.key}:{t.value}
            <button className="ghost" onClick={() => onChange((l) => void l.tags.splice(i, 1))}>
              ×
            </button>
          </span>
        ))}
        {addingTag ? (
          <TagPicker
            onPick={(key, value) => {
              onChange((l) => void l.tags.push({ key, value }))
              setAddingTag(false)
            }}
            onCancel={() => setAddingTag(false)}
          />
        ) : (
          <button className="small ghost" onClick={() => setAddingTag(true)}>
            <Plus />Tag
          </button>
        )}
        {/* Stays while ticked, so it can always be unticked. */}
        {(canJoin || line.glue) && (
          <label className="check small" title="Join this line with the next one, without a line break">
            <input type="checkbox" checked={!!line.glue} onChange={(e) => onChange((l) => void (l.glue = e.target.checked || undefined))} />
            join with next
          </label>
        )}
      </div>
  )
}

/** A skill or difficulty of a check. */
function PartSelect({ label, parts, value, numbered, onChange }: { label: string; parts: CheckPart[]; value: string; numbered?: boolean; onChange: (name: string) => void }) {
  return (
    <select aria-label={label} value={value} onChange={(e) => onChange(e.target.value)}>
      {parts.map((p) => (
        <option key={p.name} value={p.name}>
          {numbered ? `${p.label} (${p.value})` : p.label}
        </option>
      ))}
    </select>
  )
}

function TagPicker({ onPick, onCancel }: { onPick: (k: string, v: string) => void; onCancel: () => void }) {
  const templates = useStore((s) => s.project!.tagTemplates)
  const [key, setKey] = useState(templates[0]?.key ?? '')
  const tpl = templates.find((t) => t.key === key)
  return (
    <span className="tag-picker">
      <select value={key} onChange={(e) => setKey(e.target.value)}>
        {templates.map((t) => (
          <option key={t.key}>{t.key}</option>
        ))}
      </select>
      {tpl?.values.map((v) => (
        <button key={v} className="small" onClick={() => onPick(key, v)}>
          {v}
        </button>
      ))}
      {!templates.length && <span className="muted small">Add tag templates in the Tags panel.</span>}
      <button className="small ghost" onClick={onCancel}>
        ×
      </button>
    </span>
  )
}

function ChoiceEditor(props: {
  choice: Choice
  index: number
  count: number
  nodeId: string
  check?: SkillCheck
  onChange: (fn: (c: Choice) => void, coalesce?: string) => void
  onMove: (d: number) => void
  onDelete: () => void
}) {
  const c = props.choice
  const { check } = props
  const [showAfter, setShowAfter] = useState(c.after.length > 0)
  const edit = useStore((s) => s.edit)
  const options = checkOptions(useStore((s) => s.project)!)
  const throwDice = (skill: string, difficulty: string) => edit((p) => setCheck(p, props.nodeId, c.id, skill, difficulty))
  const addCheck = () => options && throwDice(options.skills[0].name, (options.difficulties.find((d) => d.name === 'DC_MEDIUM') ?? options.difficulties[0]).name)
  const canAddCheck = !!options && !check && !c.fallback
  return (
    <div className="choice-card">
      <div className="row between">
        <span className="choice-num">{c.fallback ? '↯' : props.index + 1}</span>
        <select value={c.fallback ? 'fallback' : c.sticky ? 'sticky' : 'once'} onChange={(e) => props.onChange((x) => {
          x.fallback = e.target.value === 'fallback' || undefined
          x.sticky = e.target.value !== 'once' || undefined
        })}>
          <option value="once">Once (disappears after picked)</option>
          <option value="sticky">Repeatable</option>
          <option value="fallback">Fallback (invisible, auto when nothing else)</option>
        </select>
        <div className="row gap">
          <Reorder index={props.index} count={props.count} onMove={props.onMove} />
          <button className="small ghost" onClick={props.onDelete}>
            ×
          </button>
        </div>
      </div>
      {!c.fallback && check && options && (
        <div className="row gap wrap check-row">
          <span className="muted small">Skill check</span>
          <PartSelect label="Skill" parts={options.skills} value={check.skill} onChange={(s) => throwDice(s, check.difficulty)} />
          <PartSelect label="Difficulty" numbered parts={options.difficulties} value={check.difficulty} onChange={(d) => throwDice(check.skill, d)} />
          {!check.wired && (
            <button className="small" title="Nothing rolls for this check yet. Adds the dice roll, the result line and the success and failure paths." onClick={() => throwDice(check.skill, check.difficulty)}>
              <Plus />Dice roll
            </button>
          )}
          <button className="small ghost" title="Remove the skill check" onClick={() => edit((p) => removeCheck(p, props.nodeId, c.id))}>
            ×
          </button>
        </div>
      )}
      {!c.fallback && (
        // With a check, the box holds the text after the tag; the tag is set by the lists above.
        <TokenEditor value={check ? check.text : c.shown} placeholder="Choice text the player sees" onChange={(t) => props.onChange((x) => void (x.shown = check ? tagged(check.prefix, t) : t), 'shown')} />
      )}
      {showAfter || c.after.length ? (
        <>
          <div className="muted small">After picking, narrate:</div>
          <TokenEditor value={c.after} placeholder="(optional)" onChange={(t) => props.onChange((x) => void (x.after = t), 'after')} />
        </>
      ) : (
        <button className="small ghost" onClick={() => setShowAfter(true)}>
          <Plus />Text after picking
        </button>
      )}
      {c.cond ? (
        <div className="cond-box">
          <div className="row between">
            <span className="muted small">Only shown if</span>
            <button className="small ghost" onClick={() => props.onChange((x) => void (x.cond = null))}>
              remove condition
            </button>
          </div>
          <ExprEditor value={c.cond} onChange={(e) => props.onChange((x) => void (x.cond = e))} />
        </div>
      ) : null}
      {(!c.cond || canAddCheck) && (
        <div className="row gap wrap">
          {!c.cond && (
            <button className="small ghost" onClick={() => props.onChange((x) => void (x.cond = { bin: '>', a: { visits: props.nodeId }, b: { lit: { int: 1 } } }))}>
              <Plus />Condition
            </button>
          )}
          {canAddCheck && (
            <button className="small ghost" title="The player rolls for this choice: adds the dice roll, the result line and the success and failure paths" onClick={addCheck}>
              <Plus />Skill check
            </button>
          )}
        </div>
      )}
      <TargetField label="leads to" value={c.to} allowBack onChange={(to) => props.onChange((x) => void (x.to = to))} />
    </div>
  )
}

/** Choice text with the check's tag back in front. */
function tagged(prefix: string, tokens: Token[]): Token[] {
  const [first, ...rest] = tokens
  return first?.t === 'text' ? [{ t: 'text', v: prefix + first.v }, ...rest] : [{ t: 'text', v: prefix }, ...tokens]
}

function ParamsEditor({ params, onChange }: { params: Param[]; onChange: (fn: (p: Param[]) => void) => void }) {
  return (
    <div className="stack">
      {params.map((p, i) => (
        <div key={i} className="row gap">
          <input className="mono grow" value={p.name} onChange={(e) => onChange((ps) => void (ps[i].name = slug(e.target.value)))} />
          <label className="check small" title="By reference: changes inside affect the caller's variable">
            <input type="checkbox" checked={!!p.ref} onChange={(e) => onChange((ps) => void (ps[i].ref = e.target.checked || undefined))} />
            ref
          </label>
          <button className="small ghost" onClick={() => onChange((ps) => void ps.splice(i, 1))}>
            ×
          </button>
        </div>
      ))}
      <button className="small" onClick={() => onChange((ps) => void ps.push({ name: `param${ps.length + 1}` }))}>
        <Plus />Parameter
      </button>
    </div>
  )
}

// ---------------- logic nodes ----------------

/** Inside a story function only body nodes can follow; elsewhere any node. */
function useTargetTypes(id: string): NodeType[] | undefined {
  const project = useStore((s) => s.project)!
  return inFunction(project, id) ? BODY_TYPES : undefined
}

function SetEditor({ node }: { node: Extract<DNode, { type: 'set' }> }) {
  const upd = useNodeEdit(node.id)
  const types = useTargetTypes(node.id)
  const project = useStore((s) => s.project)!
  type S = Extract<DNode, { type: 'set' }>
  return (
    <section className="section">
      <div className="section-title">Change variables</div>
      {node.ops.map((o, i) => (
        <div key={i} className="op-row">
          <VarSelect writableOnly value={o.target} onChange={(v) => upd<S>((n) => void (n.ops[i].target = v))} />
          <select value={o.op} onChange={(e) => upd<S>((n) => void (n.ops[i].op = e.target.value as S['ops'][number]['op']))}>
            <option value="=">=</option>
            <option value="+=">+= (add)</option>
            <option value="-=">−= (remove)</option>
            <option value="*=">×=</option>
            <option value="/=">÷=</option>
            <option value="%=">%=</option>
          </select>
          <ExprEditor value={o.value} choices={o.op === '=' ? choicesFor(project, { var: o.target }) : undefined} onChange={(e) => upd<S>((n) => void (n.ops[i].value = e))} />
          <button className="small ghost" onClick={() => upd<S>((n) => void n.ops.splice(i, 1))}>
            ×
          </button>
        </div>
      ))}
      <AddOp onAdd={(target) => upd<S>((n) => void n.ops.push({ target, op: '=', value: { lit: { int: 0 } } }))} />
      <TargetField label="then" types={types} value={node.next} onChange={(to) => upd<S>((n) => void (n.next = to))} />
    </section>
  )
}

function AddOp({ onAdd }: { onAdd: (target: string) => void }) {
  const project = useStore((s) => s.project)!
  const first = project.variables.find((v) => !v.const)?.name ?? project.lists[0]?.name ?? ''
  return (
    <button className="wide" onClick={() => onAdd(first)} disabled={!first} title={first ? '' : 'Declare a variable in the Variables panel first'}>
      <Plus />Change a variable
    </button>
  )
}

function ConditionEditor({ node }: { node: Extract<DNode, { type: 'condition' }> }) {
  const upd = useNodeEdit(node.id)
  const types = useTargetTypes(node.id)
  type C = Extract<DNode, { type: 'condition' }>
  return (
    <section className="section">
      {node.branches.map((b, i) => (
        <div key={i} className="branch-card">
          <div className="row between">
            <span className="muted small">{i === 0 ? 'If' : 'Else if'}</span>
            <button className="small ghost" onClick={() => upd<C>((n) => void n.branches.splice(i, 1))}>
              ×
            </button>
          </div>
          <ExprEditor value={b.cond} onChange={(e) => upd<C>((n) => void (n.branches[i].cond = e))} />
          <TargetField label="go to" types={types} value={b.to} onChange={(to) => upd<C>((n) => void (n.branches[i].to = to))} />
        </div>
      ))}
      <button className="wide" onClick={() => upd<C>((n) => void n.branches.push({ cond: { lit: { bool: true } }, to: null }))}>
        <Plus />Else if
      </button>
      <div className="branch-card">
        <span className="muted small">Otherwise</span>
        <TargetField types={types} value={node.else} onChange={(to) => upd<C>((n) => void (n.else = to))} />
      </div>
    </section>
  )
}

function SwitchEditor({ node }: { node: Extract<DNode, { type: 'switch' }> }) {
  const upd = useNodeEdit(node.id)
  const types = useTargetTypes(node.id)
  const project = useStore((s) => s.project)!
  type S = Extract<DNode, { type: 'switch' }>
  return (
    <section className="section">
      <div className="muted small">Value</div>
      <ExprEditor value={node.value} onChange={(e) => upd<S>((n) => void (n.value = e))} />
      {node.cases.map((c, i) => (
        <div key={i} className="branch-card">
          <div className="row between">
            <span className="muted small">When equal to</span>
            <button className="small ghost" onClick={() => upd<S>((n) => void n.cases.splice(i, 1))}>
              ×
            </button>
          </div>
          <ExprEditor value={c.match} choices={choicesFor(project, node.value)} onChange={(e) => upd<S>((n) => void (n.cases[i].match = e))} />
          <TargetField label="go to" types={types} value={c.to} onChange={(to) => upd<S>((n) => void (n.cases[i].to = to))} />
        </div>
      ))}
      <button className="wide" onClick={() => upd<S>((n) => void n.cases.push({ match: { lit: { int: n.cases.length } }, to: null }))}>
        <Plus />Case
      </button>
      <div className="branch-card">
        <span className="muted small">Default</span>
        <TargetField types={types} value={node.default} onChange={(to) => upd<S>((n) => void (n.default = to))} />
      </div>
    </section>
  )
}

function CallEditor({ node, project }: { node: Extract<DNode, { type: 'call' }>; project: Project }) {
  const upd = useNodeEdit(node.id)
  type C = Extract<DNode, { type: 'call' }>
  const target = findNode(project, node.target)
  const params = target?.type === 'block' ? target.params : []
  return (
    <section className="section">
      <div className="muted small">Plays a conversation and comes back here when it reaches a Return.</div>
      <TargetField label="call" value={node.target} types={['block']} replace onChange={(to) => upd<C>((n) => void (n.target = to))} />
      {params.map((p, i) => (
        <div key={p.name} className="row gap">
          <span className="mono small">{p.name}</span>
          {p.ref ? (
            <VarSelect value={(node.args[i] as { var?: string })?.var ?? ''} onChange={(v) => upd<C>((n) => void (n.args[i] = { var: v }))} />
          ) : (
            <ExprEditor value={node.args[i] ?? { lit: { int: 0 } }} onChange={(e) => upd<C>((n) => void (n.args[i] = e))} />
          )}
        </div>
      ))}
      <TargetField label="then" value={node.next} onChange={(to) => upd<C>((n) => void (n.next = to))} />
    </section>
  )
}

function ReturnEditor({ node }: { node: Extract<DNode, { type: 'return' }> }) {
  const upd = useNodeEdit(node.id)
  const valueUsed = canReturnValue(useStore((s) => s.project)!, node.id)
  type R = Extract<DNode, { type: 'return' }>
  return (
    <section className="section">
      <div className="muted small">Goes back to whoever called this conversation. Inside a function, it returns a value.</div>
      {node.value ? (
        <>
          <ExprEditor value={node.value} onChange={(e) => upd<R>((n) => void (n.value = e))} />
          <button className="small ghost" onClick={() => upd<R>((n) => void (n.value = null))}>
            remove value
          </button>
        </>
      ) : (
        valueUsed && (
          <button className="small" onClick={() => upd<R>((n) => void (n.value = { lit: { int: 0 } }))}>
            <Plus />Return a value (functions)
          </button>
        )
      )}
    </section>
  )
}

function JumpVarEditor({ node }: { node: Extract<DNode, { type: 'jumpVar' }> }) {
  const upd = useNodeEdit(node.id)
  return (
    <section className="section">
      <div className="muted small">Jumps to the node stored in a “Node” variable.</div>
      <VarSelect value={node.var} onChange={(v) => upd<Extract<DNode, { type: 'jumpVar' }>>((n) => void (n.var = v))} />
    </section>
  )
}

function FunctionEditor({ node }: { node: Extract<DNode, { type: 'function' }> }) {
  const upd = useNodeEdit(node.id)
  type F = Extract<DNode, { type: 'function' }>
  return (
    <section className="section">
      <div className="muted small">A reusable calculation. Its body may only use Set, Condition, Switch and Return nodes.</div>
      <div className="section-title">Parameters</div>
      <ParamsEditor params={node.params} onChange={(fn) => upd<F>((n) => fn(n.params))} />
      <TargetField label="body starts at" value={node.next} types={['set', 'condition', 'switch', 'return']} onChange={(to) => upd<F>((n) => void (n.next = to))} />
    </section>
  )
}

// ---------------- random ----------------

function RandomEditor({ node }: { node: Extract<DNode, { type: 'random' }> }) {
  const upd = useNodeEdit(node.id)
  type R = Extract<DNode, { type: 'random' }>
  const chances = randomChances(node)
  return (
    <section className="section">
      <div className="muted small">Picks one branch at random. A branch with weight 2 comes twice as often as one with weight 1; weights can also be expressions (e.g. a variable). The playtest's seed makes the picks repeatable.</div>
      {node.branches.map((b, i) => (
        <div key={i} className="branch-card">
          <div className="row between">
            <span className="muted small">
              Branch {i + 1}
              {chances && <b className="chance"> · {chances[i] < 1 && chances[i] > 0 ? '<1' : Math.round(chances[i])}%</b>}
            </span>
            <button className="small ghost" title="Remove branch" onClick={() => upd<R>((n) => void n.branches.splice(i, 1))}>
              ×
            </button>
          </div>
          <div className="row gap">
            <span className="muted small">weight</span>
            <ExprEditor value={b.weight} onChange={(e) => upd<R>((n) => void (n.branches[i].weight = e))} />
          </div>
          <TargetField label="go to" value={b.to} onChange={(to) => upd<R>((n) => void (n.branches[i].to = to))} />
        </div>
      ))}
      {!chances && node.branches.length > 0 && <div className="muted small">Chances depend on the game state (some weights are expressions).</div>}
      <button className="wide" onClick={() => upd<R>((n) => void n.branches.push({ weight: { lit: { int: 1 } }, to: null }))}>
        <Plus />Branch
      </button>
      {(node.branches.length > 1 || node.noRepeat) && (
        <label className="check small" title="The branch picked last time at this node is skipped while another branch can still win">
          <input type="checkbox" checked={!!node.noRepeat} onChange={(e) => upd<R>((n) => void (n.noRepeat = e.target.checked))} />
          Don't repeat the last pick
        </label>
      )}
    </section>
  )
}

// ---------------- wait for signal ----------------

function WaitSignalEditor({ node, project }: { node: Extract<DNode, { type: 'waitSignal' }>; project: Project }) {
  const upd = useNodeEdit(node.id)
  type W = Extract<DNode, { type: 'waitSignal' }>
  const signals = project.gameSignals
  const def = signals.find((s) => s.name === node.signal)
  return (
    <section className="section">
      <div className="muted small">The dialogue pauses here until the game sends a signal (constants marked ## @dialogue_signal in GDScript or [DialogueSignal] in C#).</div>
      {!signals.length && (
        <div className="muted small warn-text">
          No signals found in the Godot project yet. In GDScript, put <code>## @dialogue_signal</code> above <code>const DOOR_OPENED := "door_opened"</code>; in C#, mark a <code>const string</code> with <code>[DialogueSignal]</code>.
        </div>
      )}
      <div className="row gap">
        <span className="muted small">signal</span>
        <select className={`grow ${node.signal && !def ? 'invalid' : ''}`} value={def ? node.signal : ''} onChange={(e) => upd<W>((n) => void (n.signal = e.target.value))}>
          {!def && <option value="">{node.signal ? `${node.signal} (not in the game code)` : 'Choose a signal…'}</option>}
          {signals.map((s) => (
            <option key={s.name} value={s.name} title={s.doc}>
              {s.name}
            </option>
          ))}
        </select>
      </div>
      {def?.doc && <div className="muted small">{def.doc}</div>}
      <TargetField label="then" value={node.next} onChange={(to) => upd<W>((n) => void (n.next = to))} />
      <label className="check small" title="Give up waiting after some seconds and take the timeout exit">
        <input
          type="checkbox"
          checked={node.timeout != null}
          onChange={(e) => upd<W>((n) => void (n.timeout = e.target.checked ? n.timeout ?? 10 : null))}
        />
        Time limit
      </label>
      {node.timeout != null && (
        <>
          <div className="row gap">
            <input
              type="number"
              min={0.1}
              step={0.5}
              className="num-input"
              value={node.timeout}
              onChange={(e) => {
                const v = Number(e.target.value)
                if (Number.isFinite(v) && v > 0) upd<W>((n) => void (n.timeout = v), `timeout:${node.id}`)
              }}
            />
            <span className="muted small">seconds of game time</span>
          </div>
          <TargetField label="if time runs out" value={node.timeoutNext} onChange={(to) => upd<W>((n) => void (n.timeoutNext = to))} />
        </>
      )}
    </section>
  )
}

// ---------------- game event ----------------

function EventEditor({ node, project }: { node: Extract<DNode, { type: 'event' }>; project: Project }) {
  const upd = useNodeEdit(node.id)
  type E = Extract<DNode, { type: 'event' }>
  const events = project.gameEvents
  const move = (i: number, d: number) =>
    upd<E>((n) => {
      const j = i + d
      if (j < 0 || j >= n.commands.length) return
      ;[n.commands[i], n.commands[j]] = [n.commands[j], n.commands[i]]
    })
  return (
    <section className="section">
      <div className="muted small">Commands the game runs, in order: cutscenes, sounds and more. They come from game code marked ## @dialogue_event (GDScript) or [DialogueEvent] (C#).</div>
      {!events.length && (
        <div className="muted small warn-text">
          No game events found in the Godot project yet. In GDScript, put <code>## @dialogue_event name</code> above a static function; in C#, mark a static method with <code>[DialogueEvent("name")]</code>.
        </div>
      )}
      {node.commands.map((c, i) => {
        const def = events.find((e) => e.name === c.name)
        return (
          <div key={i} className="card command-card">
            <div className="row gap">
              <span className="muted small num">{i + 1}</span>
              <select
                className="grow"
                value={def ? c.name : ''}
                onChange={(e) => {
                  const ev = events.find((x) => x.name === e.target.value)
                  if (ev) upd<E>((n) => void (n.commands[i] = newCommand(ev)))
                }}
              >
                {!def && <option value="">{c.name ? `${c.name} (not in the game code)` : 'Choose a game event…'}</option>}
                {events.map((e) => (
                  <option key={e.name} value={e.name}>
                    {e.name}
                  </option>
                ))}
              </select>
              <Reorder index={i} count={node.commands.length} onMove={(d) => move(i, d)} />
              <button className="small ghost" title="Remove command" onClick={() => upd<E>((n) => void n.commands.splice(i, 1))}>
                ×
              </button>
            </div>
            {def?.params.map((p, j) => (
              <div key={p.name} className="row gap command-param">
                <span className="mono small param-name" title={p.csType}>
                  {p.name}
                </span>
                <ParamInput param={p} value={c.args[j] ?? defaultArg(p)} onChange={(e) => upd<E>((n) => void (n.commands[i].args[j] = e))} />
              </div>
            ))}
            <label className="check small" title="The dialogue pauses until the game says this command is done">
              <input type="checkbox" checked={c.wait} onChange={(e) => upd<E>((n) => void (n.commands[i].wait = e.target.checked))} />
              Wait until done{def && c.wait === def.wait ? <span className="muted"> (default)</span> : null}
            </label>
          </div>
        )
      })}
      {events.length > 0 && (
        <button className="small" onClick={() => upd<E>((n) => void n.commands.push(emptyCommand()))}>
          <Plus />Command
        </button>
      )}
      <TargetField label="then" value={node.next} onChange={(to) => upd<E>((n) => void (n.next = to))} />
    </section>
  )
}

/** One argument of a game event: a file list, an enum list, or a normal value/expression. */
function ParamInput({ param, value, onChange }: { param: GameEventParam; value: Expr; onChange: (e: Expr) => void }) {
  const lit = 'lit' in value && 'str' in value.lit ? value.lit.str : null
  if (param.kind === 'asset' || param.kind === 'enum') {
    const missing = lit !== null && !param.options.includes(lit)
    // Files show relative to the declared folder: res://assets/audio/ambience/rain.ogg → ambience/rain.ogg
    const base = (param.folder ?? 'res://').replace(/\/?$/, '/')
    const label = (o: string) => (param.kind === 'asset' ? (o.startsWith(base) ? o.slice(base.length) : o.replace(/^res:\/\//, '')) : o)
    return (
      <select
        className={`grow ${missing ? 'invalid' : ''}`}
        value={lit ?? ''}
        title={param.kind === 'asset' ? `${param.folder ?? ''} ${param.pattern ?? ''}`.trim() : param.csType}
        onChange={(e) => onChange({ lit: { str: e.target.value } })}
      >
        {(lit === null || missing) && <option value={lit ?? ''}>{lit ? `${label(lit)} (missing)` : 'Choose…'}</option>}
        {param.options.map((o) => (
          <option key={o} value={o}>
            {label(o)}
          </option>
        ))}
      </select>
    )
  }
  return <ExprEditor value={value} onChange={onChange} />
}

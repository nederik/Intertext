import { scheduleDerived, useStore } from '../model/store'
import { api, errorText } from '../model/api'
import { nodeLabel, findNode } from '../model/ops'
import { slug } from '../model/core'
import type { Mock, Project } from '../model/types'
import { ValueField } from '../editor/ExprEditor'
import { Plus } from '../app/icons'

export function FunctionsPanel() {
  const project = useStore((s) => s.project)!
  const edit = useStore((s) => s.edit)
  const select = useStore((s) => s.select)
  const setMock = (i: number, mock: Mock) => {
    edit((d) => void ((d as Project).gameFunctions[i].mock = mock), `mock:${i}`)
    const p = useStore.getState().project!
    if (useStore.getState().play) api.playSetMocks(p).catch(() => {})
  }
  return (
    <div className="panel">
      <div className="section-title">Game functions</div>
      <div className="muted small">
        Found automatically in the project's scripts: static functions marked <code>## @dialogue_function</code> (GDScript) or <code>[DialogueFunction]</code> (C#). In playtests they return the stand-in value below.
      </div>
      {project.gameFunctions.map((f, i) => (
        <div key={f.name} className="card">
          <div className="mono">
            {f.name}({f.params.join(', ')}) → {f.returns}
          </div>
          {f.file && <div className="muted small">{f.file}</div>}
          <div className="row gap wrap">
            <select value={f.mock.kind} onChange={(e) => setMock(i, e.target.value === 'range' ? { kind: 'range', min: 1, max: 6 } : { kind: 'fixed', value: { int: 0 } })}>
              <option value="range">Random between</option>
              <option value="fixed">Always</option>
            </select>
            {f.mock.kind === 'range' ? (
              <>
                <input className="expr-num" type="number" value={f.mock.min} onChange={(e) => setMock(i, { ...(f.mock as { kind: 'range'; min: number; max: number }), min: Number(e.target.value) })} />
                <span className="muted">and</span>
                <input className="expr-num" type="number" value={f.mock.max} onChange={(e) => setMock(i, { ...(f.mock as { kind: 'range'; min: number; max: number }), max: Number(e.target.value) })} />
              </>
            ) : (
              <ValueField value={f.mock.value} onChange={(value) => setMock(i, { kind: 'fixed', value })} />
            )}
          </div>
        </div>
      ))}
      {!project.gameFunctions.length && <div className="muted small">None yet. Example in GDScript: <code>## @dialogue_function roll_2d6</code> above <code>static func roll_2d6() -&gt; int:</code>. In C#: <code>[DialogueFunction("roll_2d6")] public static long Roll2d6() =&gt; …</code></div>}

      <div className="row between">
        <div className="section-title">Game events</div>
        <button
          className="small ghost"
          title="Read the game code and asset folders again (e.g. after adding sound files)"
          onClick={async () => {
            const p = useStore.getState().project
            if (!p) return
            try {
              const r = await api.refreshGodotData(p)
              const cur = useStore.getState().project
              if (cur) useStore.setState({ project: { ...cur, characters: r.project.characters, gameFunctions: r.project.gameFunctions, gameEvents: r.project.gameEvents ?? [], gameSignals: r.project.gameSignals ?? [], gameChoices: r.project.gameChoices ?? [] } })
              scheduleDerived(true) // re-check problems against the new list
            } catch (e) {
              useStore.getState().setError(errorText(e))
            }
          }}
        >
          ↻ Rescan
        </button>
      </div>
      <div className="muted small">
        Commands a Game event node can send to the game: static functions marked <code>## @dialogue_event</code> (GDScript) or <code>[DialogueEvent]</code> (C#). ⏸ = the dialogue waits until the command is done (by default).
      </div>
      {project.gameEvents.map((ev) => (
        <div key={ev.name} className="card">
          <div className="mono">
            {ev.wait ? '⏸' : '▶'} {ev.name}({ev.params.map((p) => `${p.name}: ${p.kind === 'asset' ? 'file' : p.kind === 'enum' ? p.csType : p.type}`).join(', ')})
          </div>
          {ev.params
            .filter((p) => p.kind !== 'value')
            .map((p) => (
              <div key={p.name} className="muted small">
                {p.name}: {p.kind === 'asset' ? `${p.options.length} file${p.options.length === 1 ? '' : 's'} in ${p.folder} (${p.pattern})` : p.options.join(', ')}
              </div>
            ))}
          {ev.file && <div className="muted small">{ev.file}</div>}
        </div>
      ))}
      {!project.gameEvents.length && (
        <div className="muted small">
          None yet. Example in GDScript: <code>## @dialogue_event play_sound</code> and <code>## @dialogue_asset sound res://audio *.ogg</code> above <code>static func play_sound(sound: String) -&gt; void:</code>. In C#: <code>[DialogueEvent("play_sound")] public static void PlaySound([DialogueAsset("res://assets/audio", "*.ogg")] string sound) {'{ … }'}</code>
        </div>
      )}

      <div className="section-title">Game signals</div>
      <div className="muted small">
        Signals the game sends to the dialogue: constants marked <code>## @dialogue_signal</code> (GDScript) or <code>[DialogueSignal]</code> (C#). Use them in Wait for signal nodes, as a scene's “Starts on signal”, or in conditions (Times signal arrived).
      </div>
      {project.gameSignals.map((s) => {
        const triggers = project.nodes.filter((n) => n.type === 'block' && n.trigger === s.name)
        return (
          <div key={s.name} className="card">
            <div className="mono">⚡ {s.name}</div>
            {s.doc && <div className="small">{s.doc}</div>}
            {triggers.map((t) => (
              <button key={t.id} className="link small" onClick={() => select(t.id, true)}>
                starts “{nodeLabel(t)}”
              </button>
            ))}
            <div className="muted small">{s.field}{s.file ? ` · ${s.file}` : ''}</div>
          </div>
        )
      })}
      {!project.gameSignals.length && (
        <div className="muted small">
          None yet. Example in GDScript: <code>## @dialogue_signal</code> above <code>const DOOR_OPENED := "door_opened"</code>. In C#: <code>[DialogueSignal] public const string DoorOpened = "door_opened";</code>
        </div>
      )}
    </div>
  )
}

export function TagsPanel() {
  const project = useStore((s) => s.project)!
  const edit = useStore((s) => s.edit)
  return (
    <div className="panel">
      <div className="muted small">Tag templates appear in the “+ Tag” menu of every line. The game receives them with the line (e.g. play a sound, change light).</div>
      {project.tagTemplates.map((t, i) => (
        <div key={i} className="card">
          <div className="row gap">
            <span className="muted">#</span>
            <input className="mono grow" value={t.key} onChange={(e) => edit((d) => void ((d as Project).tagTemplates[i].key = slug(e.target.value)), `tagkey:${i}`)} />
            <button className="small ghost" onClick={() => edit((d) => void (d as Project).tagTemplates.splice(i, 1))}>
              ×
            </button>
          </div>
          <div className="row gap wrap">
            {t.values.map((v, j) => (
              <span key={j} className="item-chip">
                <input className="item-name" value={v} onChange={(e) => edit((d) => void ((d as Project).tagTemplates[i].values[j] = slug(e.target.value)), `tagval:${i}:${j}`)} />
                <button className="ghost" onClick={() => edit((d) => void (d as Project).tagTemplates[i].values.splice(j, 1))}>
                  ×
                </button>
              </span>
            ))}
            <button className="small" onClick={() => edit((d) => void (d as Project).tagTemplates[i].values.push(`value${t.values.length + 1}`))}>
              <Plus />value
            </button>
          </div>
        </div>
      ))}
      <button className="wide" onClick={() => edit((d) => void (d as Project).tagTemplates.push({ key: `tag${project.tagTemplates.length + 1}`, values: [] }))}>
        <Plus />Tag type
      </button>
    </div>
  )
}

export function ProblemsPanel({ onPick }: { onPick?: () => void } = {}) {
  const project = useStore((s) => s.project)!
  const problems = useStore((s) => s.problems)
  const select = useStore((s) => s.select)
  const errors = problems.filter((p) => p.severity === 'error')
  const warnings = problems.filter((p) => p.severity === 'warning')
  const row = (p: (typeof problems)[number], i: number) => (
    <button key={i} className={`list-item problem ${p.severity}`} onClick={() => {
        if (!p.node) return
        select(p.node, true)
        onPick?.()
      }} disabled={!p.node}>
      <span>{p.severity === 'error' ? '⛔' : '⚠'}</span>
      <span className="grow">{p.message}</span>
      {p.node && <span className="muted small">{nodeLabel(findNode(project, p.node) ?? ({ id: p.node, name: p.node } as never))}</span>}
    </button>
  )
  return (
    <div className="panel">
      {!problems.length && <div className="ok">✓ No problems. Ctrl+S sends everything to Godot.</div>}
      {errors.length > 0 && <div className="section-title">Errors — fix these before Godot gets the story ({errors.length})</div>}
      {errors.map(row)}
      {warnings.length > 0 && <div className="section-title">Warnings ({warnings.length})</div>}
      {warnings.map(row)}
    </div>
  )
}

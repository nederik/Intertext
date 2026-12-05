import { useEffect, useRef, useState } from 'react'
import { api, errorText } from '../model/api'
import { useStore, type PlayState } from '../model/store'
import { charColor, cssColor, findNode, nodeLabel, valueText } from '../model/ops'
import { VariableList, VisitList } from './VariableList'
import type { PlayStep } from '../model/types'

const lengths: number[] = []

function appendStep(log: PlayState['log'], step: PlayStep): PlayState['log'] {
  const out = [...log]
  if (step.note) out.push({ kind: 'signal', text: `⚡ ${step.note}` })
  for (const e of step.events) {
    if (e.type === 'trace') out.push({ kind: 'trace', text: e.text, node: e.node })
    if (e.type === 'line') out.push({ kind: 'line', speaker: e.speaker, text: e.text, node: e.node })
    // Game events: the playtest has no game, so they are shown (files by name) and waiting ones get a Done button.
    if (e.type === 'game')
      out.push({ kind: 'event', text: `${e.wait ? '⏸' : '▶'} ${e.name}(${e.args.map((a) => (a.startsWith('res://') ? a.split('/').pop() : a)).join(', ')})`, node: e.node })
  }
  if (step.waitingSignal) {
    const w = step.waitingSignal
    const text = `⏳ waits for ${w.signal}${w.timeout != null ? ` (up to ${w.timeout} s)` : ''}`
    // Still the same wait (another signal was only counted): don't repeat the line.
    const same = step.events.length === 0 && log.slice(-2).some((l) => l.kind === 'signal' && l.text === text)
    if (!same) out.push({ kind: 'signal', text, node: w.node })
  }
  if (step.ended && !log.some((l, i) => i === log.length - 1 && (l.kind === 'end' || l.kind === 'error')))
    out.push(step.error ? { kind: 'error', text: step.error } : { kind: 'end', text: '— END —' })
  return out
}

export async function startPlay(from: string | null) {
  const s = useStore.getState()
  if (!s.project) return
  lengths.length = 0
  try {
    const step = await api.playStart(s.project, from, s.breakpoints)
    s.setPlay({ log: appendStep([], step), step, startedFrom: from })
  } catch (e) {
    s.setPlay({ log: [{ kind: 'error', text: errorText(e) }], step: null, startedFrom: from })
  }
}

async function choose(i: number, text: string) {
  const s = useStore.getState()
  const play = s.play
  if (!play) return
  lengths.push(play.log.length)
  const log = [...play.log, { kind: 'pick' as const, text }]
  try {
    const step = await api.playChoose(i)
    s.setPlay({ ...play, log: appendStep(log, step), step })
  } catch (e) {
    s.setPlay({ ...play, log: [...log, { kind: 'error', text: errorText(e) }] })
  }
}

/** The pretend game finished the waiting game event. */
async function resume() {
  const s = useStore.getState()
  const play = s.play
  if (!play) return
  lengths.push(play.log.length)
  try {
    const step = await api.playResume()
    s.setPlay({ ...play, log: appendStep(play.log, step), step })
  } catch (e) {
    s.setPlay({ ...play, log: [...play.log, { kind: 'error', text: errorText(e) }] })
  }
}

/** Debugger: run one node (Step) or on to the next breakpoint (Continue). */
async function debugRun(run: () => Promise<PlayStep>) {
  const s = useStore.getState()
  const play = s.play
  if (!play) return
  lengths.push(play.log.length)
  try {
    const step = await run()
    s.setPlay({ ...play, log: appendStep(play.log, step), step })
  } catch (e) {
    s.setPlay({ ...play, log: [...play.log, { kind: 'error', text: errorText(e) }] })
  }
}

/** The pretend game sent a signal (resumes a Wait for signal node, or starts a triggered scene after the end). */
async function sendSignal(name: string) {
  const s = useStore.getState()
  const play = s.play
  if (!play || !name) return
  lengths.push(play.log.length)
  try {
    const step = await api.playSignal(name)
    const log = step.note ? play.log : [...play.log, { kind: 'signal' as const, text: `⚡ ${name}` }]
    s.setPlay({ ...play, log: appendStep(log, step), step })
  } catch (e) {
    s.setPlay({ ...play, log: [...play.log, { kind: 'error', text: errorText(e) }] })
  }
}

/** The pretend game's timer for the waiting signal ran out. */
async function timeout() {
  const s = useStore.getState()
  const play = s.play
  if (!play) return
  lengths.push(play.log.length)
  try {
    const step = await api.playTimeout()
    s.setPlay({ ...play, log: appendStep([...play.log, { kind: 'signal', text: '⌛ timeout' }], step), step })
  } catch (e) {
    s.setPlay({ ...play, log: [...play.log, { kind: 'error', text: errorText(e) }] })
  }
}

/** "Send signal…" in the Play header: any signal, any time. */
function SignalMenu({ signals }: { signals: { name: string; doc?: string }[] }) {
  const [value, setValue] = useState('')
  if (!signals.length) return null
  return (
    <select
      className="small"
      value={value}
      title="Pretend the game sent a signal: it is counted, resumes a matching wait, and after the end starts a scene triggered by it"
      onChange={(e) => {
        const v = e.target.value
        setValue('')
        if (v) sendSignal(v)
      }}
    >
      <option value="">⚡ Send signal…</option>
      {signals.map((s) => (
        <option key={s.name} value={s.name} title={s.doc}>
          {s.name}
        </option>
      ))}
    </select>
  )
}

async function back() {
  const s = useStore.getState()
  const play = s.play
  if (!play) return
  const step = await api.playBack()
  const len = lengths.pop() ?? play.log.length
  s.setPlay({ ...play, log: play.log.slice(0, len), step })
}

export function PlayPanel() {
  const play = useStore((s) => s.play)
  const project = useStore((s) => s.project)
  const setPlay = useStore((s) => s.setPlay)
  const logRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    logRef.current?.scrollTo({ top: logRef.current.scrollHeight, behavior: 'smooth' })
  }, [play?.log.length])

  // Number keys pick choices while the panel is open.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement
      if (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT') return
      const step = useStore.getState().play?.step
      const choices = step?.choices
      const n = Number(e.key)
      if (choices && n >= 1 && n <= choices.length) choose(n - 1, choices[n - 1].text)
      else if (step?.waitingEvent && (e.key === 'Enter' || e.key === ' ')) {
        e.preventDefault()
        resume()
      } else if (step?.waitingSignal && (e.key === 'Enter' || e.key === ' ')) {
        e.preventDefault()
        sendSignal(step.waitingSignal.signal)
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  if (!play || !project) return null
  const step = play.step
  const labelOf = (id: string) => nodeLabel(findNode(project, id) ?? ({ id, name: id } as never))
  const speaker = (id?: string) => {
    if (!id) return null
    const c = project.characters.find((x) => x.id === id)
    return <span className="pl-speaker" style={{ color: cssColor(charColor(c, 0x98e28c)) }}>{(c?.displayName ?? id).toUpperCase()} — </span>
  }

  return (
    <div className="play-panel">
      <div className="play-head">
        <span className="play-title">
          ▶ Playtest {play.startedFrom ? `from “${nodeLabel(findNode(project, play.startedFrom) ?? { id: play.startedFrom, name: play.startedFrom } as never)}”` : 'from start'}
        </span>
        <div className="row gap">
          <SignalMenu signals={project.gameSignals} />
          <button className="small" disabled={!step?.canBack} onClick={back} title="Undo the last step">
            ↶ Back
          </button>
          <button className="small" onClick={() => startPlay(play.startedFrom)} title="Restart with fresh variables">
            ⟳ Restart
          </button>
          <button
            className="small ghost"
            onClick={() => {
              api.playStop().catch(() => {})
              setPlay(null)
            }}
          >
            Close
          </button>
        </div>
      </div>
      <div className="play-body">
        <div className="play-log" ref={logRef}>
          {play.log.map((l, i) => (
            <div
              key={i}
              className={`pl pl-${l.kind}`}
              onClick={() => l.node && useStore.getState().select(l.node, true)}
              title={l.node ? 'Show on canvas' : undefined}
            >
              {l.kind === 'line' && speaker(l.speaker)}
              {l.kind === 'trace' && l.node && <b>{labelOf(l.node)}: </b>}
              {l.kind === 'pick' ? `> ${l.text}` : l.text}
            </div>
          ))}
          {step?.paused && (
            <div className="play-choices">
              <div className="muted small">
                ⏸ Paused before <b>{labelOf(step.paused)}</b>
              </div>
              <div className="row gap">
                <button onClick={() => debugRun(api.playStep)} title="Run this node, then pause again">
                  Step
                </button>
                <button onClick={() => debugRun(api.playContinue)} title="Run to the next breakpoint">
                  Continue ▸
                </button>
              </div>
            </div>
          )}
          {step?.waitingEvent && (
            <div className="play-choices">
              <div className="muted small">
                The game would now run <b>{step.waitingEvent.name}</b> and the dialogue waits until it is done.
              </div>
              <button onClick={resume} title="Pretend the game finished (Enter)">
                Done ▸
              </button>
            </div>
          )}
          {step?.waitingSignal && (
            <div className="play-choices">
              <div className="muted small">
                The dialogue waits until the game sends <b>{step.waitingSignal.signal}</b>
                {step.waitingSignal.timeout != null && <> or {step.waitingSignal.timeout} seconds pass</>}.
              </div>
              <div className="row gap">
                <button onClick={() => sendSignal(step.waitingSignal!.signal)} title="Pretend the game sent it (Enter)">
                  Send {step.waitingSignal.signal} ▸
                </button>
                {step.waitingSignal.timeout != null && (
                  <button onClick={timeout} title="Pretend the time ran out">
                    Time runs out ⌛
                  </button>
                )}
              </div>
            </div>
          )}
          {step?.choices && (
            <div className="play-choices">
              {step.choices.map((c) => (
                <button key={c.index} onClick={() => choose(c.index, c.text)}>
                  {c.index + 1}. {c.text}
                </button>
              ))}
            </div>
          )}
        </div>
        <div className="play-vars">
          <div className="section-title">Variables (editable)</div>
          {step && (
            <VariableList
              variables={step.variables}
              changed={step.changed}
              onChange={async (name, nv) => {
                const st = await api.playSetVariable(name, nv)
                const cur = useStore.getState().play
                if (cur) setPlay({ ...cur, step: { ...st, events: [] } })
              }}
            />
          )}
          <div className="section-title">Turns: {step?.turns ?? 0}</div>
          {step && <VisitList visits={step.visits} />}
          {project.gameFunctions.length > 0 && (
            <div className="muted small pad-top">
              Game functions use the stand-in values from the Functions panel: {project.gameFunctions.map((f) => `${f.name} → ${f.mock.kind === 'range' ? `${f.mock.min}–${f.mock.max}` : valueText(f.mock.value)}`).join(', ')}
            </div>
          )}
        </div>
      </div>
    </div>
  )
}

// What the running game (a debug build) reports about its dialogue. Read-only: Intertext never touches the game.

import { useStore } from '../model/store'
import { findNode, nodeLabel } from '../model/ops'
import { VariableList, VisitList } from './VariableList'

const EVENT_TEXT: Record<string, string> = {
  line: 'showing a line',
  choices: 'waiting for a choice',
  game: 'running a game event',
  waitSignal: 'waiting for a signal',
  end: 'no conversation',
  running: 'starting',
}

export function LiveGamePanel() {
  const project = useStore((s) => s.project)
  const game = useStore((s) => s.game)
  const live = useStore((s) => s.gameLive)
  if (!project) return null
  const node = game?.node ? findNode(project, game.node) : undefined
  return (
    <div className="play-panel">
      <div className="play-head">
        <span className="live-title">
          <span className={`live-dot ${live ? 'on' : ''}`}>●</span> Live game
        </span>
        <FollowGame />
      </div>
      <div className="play-body">
        <div className="play-log">
          {!live && (
            <div className="muted small">
              {game ? 'The game stopped reporting (closed or paused). These are its last values.' : 'Run the game from Godot (a debug build) while this project is open in Intertext. Nothing has been reported yet.'}
            </div>
          )}
          {game && <div>{EVENT_TEXT[game.event] ?? game.event}</div>}
          {game?.node && (
            <button className="link" disabled={!node} onClick={() => useStore.getState().select(game.node, true)} title="Show on canvas">
              {node ? nodeLabel(node) : `${game.node} (not in this story)`}
            </button>
          )}
        </div>
        <div className="play-vars">
          <div className="section-title">Variables in the game (read-only)</div>
          {game && <VariableList variables={game.variables} changed={game.changed} />}
          {game && <VisitList visits={game.visits} />}
        </div>
      </div>
    </div>
  )
}

function FollowGame() {
  const follow = useStore((s) => s.followGame)
  return (
    <label className="check small" title="Move the canvas to the node the game is on">
      <input type="checkbox" checked={follow} onChange={(e) => useStore.getState().setFollowGame(e.target.checked)} />
      Follow game
    </label>
  )
}

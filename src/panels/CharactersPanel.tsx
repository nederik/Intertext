import { useState } from 'react'
import { open } from '@tauri-apps/plugin-dialog'
import { api, errorText } from '../model/api'
import { useStore } from '../model/store'
import { charColor, cssColor } from '../model/ops'
import { slug } from '../model/core'
import type { Character, Project } from '../model/types'
import { Plus } from '../app/icons'

function hexToRgba(hex: string): [number, number, number, number] {
  const n = parseInt(hex.slice(1), 16)
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255, 1]
}

/** Writes the .tres (and portrait) into the Godot project and records them for the next commit. */
async function persist(c: Character, portrait: string | null) {
  const written = await api.saveCharacter(c, portrait)
  const s = useStore.getState()
  const res = await api.refreshGodotData(s.project!)
  s.edit((d) => {
    const p = d as Project
    p.characters = res.characters
    for (const w of written) if (!p.exportManifest.assets.includes(w)) p.exportManifest.assets.push(w)
  })
}

export function CharactersPanel() {
  const project = useStore((s) => s.project)!
  const [editing, setEditing] = useState<Character | null>(null)
  const [portrait, setPortrait] = useState<string | null>(null)
  const [isNew, setIsNew] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const startNew = () => {
    setIsNew(true)
    setPortrait(null)
    setError(null)
    setEditing({ id: '', displayName: '', isMain: false, color: [0.8, 0.8, 0.8, 1], portrait: null })
  }

  const save = async () => {
    if (!editing) return
    const c = { ...editing, id: isNew ? slug(editing.displayName) : editing.id }
    if (!c.displayName.trim()) return setError('Enter a name')
    if (isNew && project.characters.some((x) => x.id === c.id)) return setError(`A character with id “${c.id}” already exists`)
    try {
      await persist(c, portrait)
      setEditing(null)
    } catch (e) {
      setError(errorText(e))
    }
  }

  return (
    <div className="panel">
      <div className="muted small">Read from the project's data/characters folder. Changes here write the .tres files directly.</div>
      {project.characters.map((c) => (
        <button
          key={c.id}
          className="list-item char-item"
          onClick={() => {
            setIsNew(false)
            setPortrait(null)
            setError(null)
            setEditing({ ...c })
          }}
        >
          <span className="swatch" style={{ background: cssColor(charColor(c)) }} />
          <span className="grow">{c.displayName}</span>
          {c.isMain && <span className="pill">main</span>}
          {c.portrait && <span className="pill" title={c.portrait}>portrait</span>}
          <span className="mono small muted">{c.id}</span>
        </button>
      ))}
      <button className="wide" onClick={startNew}>
        <Plus />New character
      </button>

      {editing && (
        <div className="card">
          <div className="section-title">{isNew ? 'New character' : `Edit ${editing.displayName}`}</div>
          <label className="field">
            Name
            <input autoFocus value={editing.displayName} onChange={(e) => setEditing({ ...editing, displayName: e.target.value })} />
          </label>
          <div className="small muted">id: {isNew ? slug(editing.displayName || '…') : editing.id}</div>
          <label className="field">
            Name colour
            <input type="color" value={cssColor(charColor(editing))} onChange={(e) => setEditing({ ...editing, color: hexToRgba(e.target.value) })} />
          </label>
          <label className="check">
            <input type="checkbox" checked={editing.isMain} onChange={(e) => setEditing({ ...editing, isMain: e.target.checked })} />
            Main character
          </label>
          <div className="row gap">
            <button
              className="small"
              onClick={async () => {
                const f = await open({ multiple: false, filters: [{ name: 'Image', extensions: ['png', 'jpg', 'jpeg', 'webp'] }] })
                if (typeof f === 'string') setPortrait(f)
              }}
            >
              Choose portrait…
            </button>
            <span className="small muted ellipsis">{portrait ?? editing.portrait ?? 'no portrait'}</span>
          </div>
          {error && <div className="error small">{error}</div>}
          <div className="row gap">
            <button className="primary" onClick={save}>
              {isNew ? 'Create' : 'Save'}
            </button>
            <button onClick={() => setEditing(null)}>Cancel</button>
          </div>
          {isNew && <div className="small muted">Creates data/characters/&lt;id&gt;.tres in the project.</div>}
        </div>
      )}
    </div>
  )
}

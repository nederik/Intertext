import { useCallback, useEffect, useRef, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { open } from '@tauri-apps/plugin-dialog'
import { api, errorText, folderName, inTauri, samePath } from '../model/api'
import { isDirty, useStore } from '../model/store'
import { CanvasView, rendererRef, selectionActions } from '../canvas/CanvasView'
import { Inspector } from '../editor/Inspector'
import { PlayPanel } from '../panels/PlayPanel'
import { LiveGamePanel } from '../panels/LiveGamePanel'
import { StoryPanel } from '../panels/StoryPanel'
import { CharactersPanel } from '../panels/CharactersPanel'
import { VariablesPanel } from '../panels/VariablesPanel'
import { FunctionsPanel, TagsPanel } from '../panels/MiscPanels'
import { TopBar, searchRef } from './TopBar'
import { WindowControls } from './WindowControls'
import { Icon, LogoMark } from './icons'
import { Splitter, usePanelSizes } from './Splitter'
import { DialogHost, choiceDialog, confirmDialog } from './dialogs'
import { openProjectRef, startControlLoop } from './control'

/** Drag area + window buttons for screens without the main top bar (the window is frameless). */
function SplashBar() {
  return (
    <div className="splash-bar" data-window-drag>
      <WindowControls />
    </div>
  )
}

const TABS = [
  { id: 'story', label: 'Story' },
  { id: 'characters', label: 'Characters' },
  { id: 'variables', label: 'Variables' },
  { id: 'functions', label: 'Functions' },
  { id: 'tags', label: 'Tags' },
] as const

export function App() {
  const project = useStore((s) => s.project)
  const leftTab = useStore((s) => s.leftTab)
  const setLeftTab = useStore((s) => s.setLeftTab)
  const play = useStore((s) => s.play)
  const gameOpen = useStore((s) => s.gameOpen)
  const bottomTab = useStore((s) => s.bottomTab)
  const bottomOpen = !!play || gameOpen
  const showGame = gameOpen && (bottomTab === 'game' || !play)
  const save = useStore((s) => s.save)
  const error = useStore((s) => s.error)
  const root = useStore((s) => s.root)

  // Errors show for a few seconds (click hides them sooner).
  useEffect(() => {
    if (!error) return
    const t = window.setTimeout(() => {
      if (useStore.getState().error === error) useStore.getState().setError(null)
    }, 6000)
    return () => window.clearTimeout(t)
  }, [error])

  // Window and taskbar title: "Intertext — <project>".
  useEffect(() => {
    const title = root ? `Intertext — ${folderName(root)}` : 'Intertext'
    document.title = title
    if (inTauri) getCurrentWindow().setTitle(title).catch(() => {})
  }, [root])
  const [sizes, setSizes] = usePanelSizes()
  const [needsRoot, setNeedsRoot] = useState(false)
  const [loading, setLoading] = useState(true)
  const [openError, setOpenError] = useState<string | null>(null)
  const [recent, setRecent] = useState<string[]>([])

  const openRoot = useCallback(async (path: string) => {
    setLoading(true)
    setOpenError(null)
    try {
      const r = await api.openProject(path)
      let project = r.project
      let dirty = r.isNew
      if (r.draft && (await confirmDialog('Intertext found unsaved work from your last session. Restore it?', 'Restore'))) {
        project = r.draft
        dirty = true
      }
      useStore.getState().load(r.root, project, dirty)
      setNeedsRoot(false)
    } catch (e) {
      // Switching failed: keep the open project and say why; with nothing open, show the welcome screen.
      if (useStore.getState().project) useStore.getState().setError(errorText(e))
      else {
        setOpenError(errorText(e))
        setNeedsRoot(true)
      }
    } finally {
      setLoading(false)
    }
  }, [])

  /** Before leaving the open project: Save / Discard / Cancel when there are unsaved changes. */
  const leaveProject = useCallback(async (): Promise<boolean> => {
    const s = useStore.getState()
    if (!s.project || !isDirty(s)) return true
    const pick = await choiceDialog('This project has unsaved changes.', ['Save', 'Discard', 'Cancel'])
    if (pick === 0) {
      await s.saveNow()
      return !isDirty(useStore.getState())
    }
    if (pick === 1) {
      await api.discardDraft().catch(() => {})
      return true
    }
    return false
  }, [])

  const openProject = useCallback(
    async (path: string) => {
      const cur = useStore.getState().root
      if (cur && samePath(cur, path)) return
      if (await leaveProject()) await openRoot(path)
    },
    [leaveProject, openRoot],
  )

  useEffect(() => {
    openProjectRef.current = openProject
    return () => {
      openProjectRef.current = null
    }
  }, [openProject])

  const chooseFolder = useCallback(async () => {
    const dir = inTauri ? await open({ directory: true, title: 'Choose a Godot project folder' }) : window.prompt('Godot project folder path')
    if (typeof dir === 'string' && dir) await openProject(dir)
  }, [openProject])

  // Startup (once, even under StrictMode's double effects)
  const started = useRef(false)
  useEffect(() => {
    if (started.current) return
    started.current = true
    startControlLoop() // LLM tools (intertext.exe --mcp) talk to this window
    api.getSettings().then((s) => {
      setRecent(s.recent)
      if (s.lastRoot) openRoot(s.lastRoot)
      else {
        setNeedsRoot(true)
        setLoading(false)
      }
    })
  }, [openRoot])

  // Characters / game code changes in the Godot project
  useEffect(() => {
    if (!inTauri) return
    let timer: number | undefined
    const un = listen('godot-data-changed', () => {
      window.clearTimeout(timer)
      timer = window.setTimeout(async () => {
        const p = useStore.getState().project
        if (!p) return
        try {
          const r = await api.refreshGodotData(p)
          const cur = useStore.getState().project
          if (cur) useStore.setState({ project: { ...cur, characters: r.project.characters, gameFunctions: r.project.gameFunctions, gameEvents: r.project.gameEvents ?? [], gameSignals: r.project.gameSignals ?? [], gameChoices: r.project.gameChoices ?? [] } })
        } catch {
          /* ignore */
        }
      }, 500)
    })
    return () => {
      un.then((f) => f())
    }
  }, [])

  // Unsaved changes on close
  useEffect(() => {
    if (!inTauri) return
    const w = getCurrentWindow()
    const un = w.onCloseRequested(async (e) => {
      if (isDirty(useStore.getState())) {
        e.preventDefault()
        if (await confirmDialog('You have unsaved changes. Close anyway?', 'Close')) await w.destroy()
      }
    })
    return () => {
      un.then((f) => f())
    }
  }, [])

  // Keyboard shortcuts
  useEffect(() => {
    const onKey = async (e: KeyboardEvent) => {
      const t = e.target as HTMLElement
      const typing = t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT' || t.isContentEditable
      const s = useStore.getState()
      const ctrl = e.ctrlKey || e.metaKey
      if (ctrl && e.key.toLowerCase() === 's') {
        e.preventDefault()
        s.saveNow()
      } else if (ctrl && e.key.toLowerCase() === 'f') {
        e.preventDefault()
        searchRef.current?.focus()
      } else if (ctrl && !typing && (e.key.toLowerCase() === 'y' || (e.shiftKey && e.key.toLowerCase() === 'z'))) {
        e.preventDefault()
        s.redo()
      } else if (ctrl && !typing && e.key.toLowerCase() === 'z') {
        e.preventDefault()
        s.undo()
      } else if (e.key === 'F9' && s.selection) {
        e.preventDefault()
        s.toggleBreakpoint(s.selection)
      } else if (!typing && (e.key === 'Delete' || e.key === 'Backspace')) {
        selectionActions.current?.remove()
      } else if (!typing && ctrl && !e.shiftKey && e.key.toLowerCase() === 'c') {
        // Text marked with the mouse (e.g. in the Play log) is copied as usual.
        if (!window.getSelection()?.toString()) selectionActions.current?.copy()
      } else if (!typing && ctrl && !e.shiftKey && e.key.toLowerCase() === 'v') {
        selectionActions.current?.paste()
      } else if (!typing && ctrl && !e.shiftKey && e.key.toLowerCase() === 'd') {
        e.preventDefault()
        selectionActions.current?.duplicate()
      } else if (!typing && e.key.toLowerCase() === 'f' && !ctrl) {
        rendererRef.current?.fit()
      } else if (e.key === 'Escape' && !typing) {
        s.select(null)
        s.setHighlight([])
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  if (loading && !project)
    return (
      <div className="splash">
        <SplashBar />
        Loading project…
        <DialogHost />
      </div>
    )

  if (needsRoot || !project) {
    return (
      <div className="splash">
        <SplashBar />
        <div className="welcome">
          <LogoMark size={72} />
          <h1>Intertext</h1>
          <p>Choose a Godot project folder (the one with project.godot).</p>
          {openError && <p className="error">{openError}</p>}
          <button className="primary" onClick={chooseFolder}>
            Choose folder…
          </button>
          {recent.length > 0 && (
            <div className="welcome-recent">
              <div className="muted small">Recent projects</div>
              {recent.map((p) => (
                <button key={p} className="link" title={p} onClick={() => openProject(p)}>
                  {folderName(p)}
                </button>
              ))}
            </div>
          )}
        </div>
        <DialogHost />
      </div>
    )
  }


  return (
    <div
      className={`app ${bottomOpen ? 'with-play' : ''}`}
      style={{ '--left-w': `${sizes.left}px`, '--right-w': `${sizes.right}px`, '--bottom-h': `${sizes.bottom}px` } as React.CSSProperties}
    >
      <TopBar onOpenFolder={chooseFolder} onOpenProject={openProject} />
      <aside className="left">
        <nav className="tabs">
          {TABS.map((t) => (
            <button key={t.id} className={leftTab === t.id ? 'active' : ''} onClick={() => setLeftTab(t.id)} title={t.label}>
              <Icon name={t.id} />
            </button>
          ))}
        </nav>
        <div className="left-title">{TABS.find((t) => t.id === leftTab)?.label}</div>
        <div className="left-body">
          {leftTab === 'story' && <StoryPanel />}
          {leftTab === 'characters' && <CharactersPanel />}
          {leftTab === 'variables' && <VariablesPanel />}
          {leftTab === 'functions' && <FunctionsPanel />}
          {leftTab === 'tags' && <TagsPanel />}
        </div>
      </aside>
      <main className="center">
        <CanvasView />
      </main>
      <Inspector />
      {bottomOpen && (
        <section className={`bottom ${play && gameOpen ? 'with-tabs' : ''}`}>
          {play && gameOpen && (
            <nav className="bottom-tabs">
              <button className={showGame ? '' : 'active'} onClick={() => useStore.setState({ bottomTab: 'play' })}>
                Playtest
              </button>
              <button className={showGame ? 'active' : ''} onClick={() => useStore.setState({ bottomTab: 'game' })}>
                Live game
              </button>
            </nav>
          )}
          {showGame ? <LiveGamePanel /> : <PlayPanel />}
        </section>
      )}
      <Splitter side="left" value={sizes.left} onChange={(left) => setSizes((s) => ({ ...s, left }))} />
      <Splitter side="right" value={sizes.right} onChange={(right) => setSizes((s) => ({ ...s, right }))} />
      {bottomOpen && <Splitter side="bottom" value={sizes.bottom} onChange={(bottom) => setSizes((s) => ({ ...s, bottom }))} />}
      {save.status === 'conflict' && save.conflicts && (
        <div className="modal-back">
          <div className="modal">
            <p>These files already exist in the Godot project and were not written by Intertext:</p>
            <ul className="mono small">
              {save.conflicts.map((c) => (
                <li key={c}>{c}</li>
              ))}
            </ul>
            <p className="muted small">Overwriting keeps a copy next to each file as “.bak”.</p>
            <div className="modal-actions">
              <button onClick={() => useStore.setState({ save: { status: 'idle', message: 'Not sent to Godot (conflict)' } })}>Cancel</button>
              <button className="primary" onClick={() => useStore.getState().saveNow(save.conflicts)}>
                Overwrite
              </button>
            </div>
          </div>
        </div>
      )}
      {error && (
        <div className="toast bad" onClick={() => useStore.getState().setError(null)}>
          {error}
        </div>
      )}
      <DialogHost />
    </div>
  )
}

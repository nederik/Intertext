import { useEffect, useMemo, useRef, useState } from 'react'
import { CanvasRenderer, type Camera } from './renderer'
import { Minimap } from './Minimap'
import { geomOf, useStore } from '../model/store'
import { canPlayFrom, DUPLICABLE, findNode, inFunction, nodeLabel, TYPE_LABEL } from '../model/ops'
import { copyNodes, deleteNodes, followPlacement, makeNode } from '../model/core'
import { createConversation, createFunction, createRootDialogue } from '../panels/StoryPanel'
import type { Project } from '../model/types'
import { startPlay } from '../panels/PlayPanel'
import { confirmDialog } from '../app/dialogs'
import { applyManual, drawnLinks, verticalMoveRange } from './manual'
import { MenuIcon } from '../app/icons'

export const rendererRef: { current: CanvasRenderer | null } = { current: null }

type Menu =
  | { kind: 'node'; x: number; y: number; node: string }
  /** Right-click on empty canvas: wx/wy is the click in world coordinates. */
  | { kind: 'canvas'; x: number; y: number; wx: number; wy: number }
  | null

/** What the shortcuts and the node menu do with the selected nodes (set while the canvas is shown). */
export const selectionActions: { current: { copy: () => void; paste: () => void; duplicate: () => void; remove: () => void } | null } = { current: null }

export function CanvasView() {
  const host = useRef<HTMLDivElement>(null)
  const [camera, setCamera] = useState<Camera | null>(null)
  const [menu, setMenu] = useState<Menu>(null)
  const project = useStore((s) => s.project)
  const layout = useStore((s) => s.layout)
  const selection = useStore((s) => s.selection)
  const selected = useStore((s) => s.selected)
  const highlight = useStore((s) => s.highlight)
  const problems = useStore((s) => s.problems)
  const playNode = useStore((s) => s.play?.step?.current ?? null)
  const gameNode = useStore((s) => (s.gameLive ? s.game?.node ?? null : null))
  const followGame = useStore((s) => s.followGame)
  const breakpoints = useStore((s) => s.breakpoints)
  const focus = useStore((s) => s.focus)
  const firstFit = useRef(true)
  /** Nodes just created or pasted, to be moved to world points once the layout has placed them. */
  const pendingPlace = useRef<{ at: { id: string; x: number; y: number }[]; /** Nodes that move with the first of `at`. */ along?: string[]; key: string } | null>(null)
  /** Where the mouse is over the canvas (screen), for Ctrl+V. */
  const mouse = useRef<readonly [number, number] | null>(null)

  // ---- renderer lifecycle ----
  useEffect(() => {
    const r = new CanvasRenderer()
    let disposed = false
    r.onCamera = (c) => setCamera(c)
    r.init(host.current!).then(() => {
      if (disposed) return r.destroy()
      rendererRef.current = r
      if (import.meta.env.DEV) (window as unknown as { __intertext: unknown }).__intertext = { r, store: useStore }
      const p = useStore.getState().project
      const l = useStore.getState().layout
      if (p && l) r.setData(p, applyManual(p, l, (n) => geomOf(n, p)), (n) => geomOf(n, p))
      setCamera({ ...r.camera })
    })
    return () => {
      disposed = true
      rendererRef.current = null
      try {
        r.destroy()
      } catch {
        /* not initialised yet */
      }
    }
  }, [])

  // Manual nudges change positions without changing the automatic layout: watch them separately.
  const nudgeKey = useMemo(
    () => (project ? project.nodes.map((n) => (n.ui ? `${n.id}:${n.ui.dx},${n.ui.dy}` : '')).join('|') : ''),
    [project],
  )

  useEffect(() => {
    const r = rendererRef.current
    const p = useStore.getState().project
    if (!r || !p || !layout) return
    r.setData(p, applyManual(p, layout, (n) => geomOf(n, p)), (n) => geomOf(n, p))
    const place = pendingPlace.current
    if (place && place.at.every((a) => layout.positions[a.id])) {
      pendingPlace.current = null
      const at = new Map(place.at.map((a) => [a.id, a]))
      // Same undo key as the creation: one Ctrl+Z removes the nodes.
      useStore.getState().edit((d) => {
        for (const n of (d as Project).nodes) {
          const a = at.get(n.id)
          if (!a) continue
          const dx = Math.round(a.x - layout.positions[n.id][0])
          const dy = Math.round(a.y - layout.positions[n.id][1])
          if (Math.abs(dx) >= 2 || Math.abs(dy) >= 2) n.ui = { dx, dy }
        }
        for (const id of place.along ?? []) followPlacement(d, place.at[0].id, id)
      }, place.key)
    }
    if (firstFit.current && p.nodes.length) {
      firstFit.current = false
      const start = p.start ?? p.nodes[0].id
      const rect = r.nodeRect(start)
      if (rect) r.setCamera(r.cameraFor(rect.x - 600, rect.y, rect.w + 1200, 900, 0.75))
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [layout, nudgeKey, rendererRef.current])

  useEffect(() => {
    if (project) rendererRef.current?.refreshNodes(project, (n) => geomOf(n, project))
  }, [project])

  const errorSets = useMemo(() => {
    const errors = new Set<string>()
    const warnings = new Set<string>()
    for (const p of problems) if (p.node) (p.severity === 'error' ? errors : warnings).add(p.node)
    return { errors, warnings }
  }, [problems])

  useEffect(() => {
    rendererRef.current?.setOverlay({ selection, selected, highlight, playNode, gameNode, breakpoints, ...errorSets })
  }, [selection, selected, highlight, playNode, gameNode, breakpoints, errorSets, layout])

  useEffect(() => {
    if (focus) rendererRef.current?.flyTo(focus.id)
  }, [focus])

  // Follow the playtest.
  useEffect(() => {
    if (playNode) rendererRef.current?.flyTo(playNode, Math.max(rendererRef.current.camera.s, 0.75))
  }, [playNode])

  // Follow the running game (when asked to).
  useEffect(() => {
    if (gameNode && followGame) rendererRef.current?.flyTo(gameNode, Math.max(rendererRef.current.camera.s, 0.75))
  }, [gameNode, followGame])

  // ---- pointer input ----
  // Dragging a node moves it, at any zoom; dragging empty canvas (or with the middle button) pans.
  // Shift+drag draws a selection box. Dragging one of several selected nodes moves them all.
  const drag = useRef<{
    x: number
    y: number
    moved: boolean
    button: number
    /** Pressed node, and once it moves: everything that moves with it, where it started. */
    node?: string
    group?: { nodes: { id: string; x: number; y: number; h: number }[]; min: number; max: number; cx: number; cy: number }
    /** Selection box: the start corner (world) and the nodes to keep selected (Ctrl+Shift). */
    box?: { x: number; y: number; keep: string[] }
  } | null>(null)

  const startGroupDrag = (id: string, cx: number, cy: number) => {
    const r = rendererRef.current
    const s = useStore.getState()
    if (!r || !s.project || !layout) return undefined
    if (!s.selected.includes(id)) s.select(id)
    const nodes = useStore.getState().selected.flatMap((x) => {
      const rect = r.nodeRect(x)
      return rect ? [{ id: x, x: rect.x, y: rect.y, h: rect.h }] : []
    })
    return { nodes, ...verticalMoveRange(nodes, drawnLinks(s.project, layout), (x) => r.nodeRect(x)), cx, cy }
  }

  const commitGroupDrag = (ids: string[]) => {
    const r = rendererRef.current
    if (!r || !layout) return
    const moved = new Set(ids)
    edit((p) => {
      for (const n of (p as Project).nodes) {
        const rect = moved.has(n.id) ? r.nodeRect(n.id) : null
        const auto = layout.positions[n.id]
        if (!rect || !auto) continue
        const dx = Math.round(rect.x - auto[0])
        const dy = Math.round(rect.y - auto[1])
        if (Math.abs(dx) < 2 && Math.abs(dy) < 2) delete n.ui
        else n.ui = { dx, dy }
      }
    })
  }

  const toWorld = (x: number, y: number) => {
    const c = rendererRef.current!.camera
    return [c.x + x / c.s, c.y + y / c.s] as const
  }

  const local = (e: { clientX: number; clientY: number }) => {
    const rect = host.current!.getBoundingClientRect()
    return [e.clientX - rect.left, e.clientY - rect.top] as const
  }

  const onWheel = (e: React.WheelEvent) => {
    const r = rendererRef.current
    if (!r) return
    const [x, y] = local(e)
    if (e.shiftKey) r.panBy(-e.deltaY, 0)
    else r.zoomAt(x, y, Math.exp(-e.deltaY * 0.0015))
  }

  const onPointerDown = (e: React.PointerEvent) => {
    if (e.button === 2) return
    setMenu(null)
    ;(e.target as Element).setPointerCapture(e.pointerId)
    const r = rendererRef.current
    drag.current = { x: e.clientX, y: e.clientY, moved: false, button: e.button }
    if (!r || e.button !== 0) return
    const [x, y] = local(e)
    if (e.shiftKey) {
      const [wx, wy] = toWorld(x, y)
      drag.current.box = { x: wx, y: wy, keep: e.ctrlKey || e.metaKey ? useStore.getState().selected : [] }
    } else {
      const hit = r.hitTest(x, y)
      if (hit.kind === 'node') drag.current.node = hit.id
    }
  }

  const onPointerMove = (e: React.PointerEvent) => {
    const r = rendererRef.current
    if (!r) return
    const d = drag.current
    mouse.current = local(e)
    if (d) {
      const dx = e.clientX - d.x
      const dy = e.clientY - d.y
      if (d.moved || Math.abs(dx) + Math.abs(dy) > 3) {
        if (d.box) {
          d.moved = true
          const [x1, y1] = toWorld(...local(e))
          r.setOverlay({ box: { x0: d.box.x, y0: d.box.y, x1, y1 } })
          host.current!.style.cursor = 'crosshair'
          return
        }
        if (!d.moved && d.node) {
          d.group = startGroupDrag(d.node, d.x, d.y)
          if (d.group) r.setOverlay({ dragging: d.group.nodes.map((n) => n.id) })
        }
        d.moved = true
        if (d.group) {
          const g = d.group
          const mx = (e.clientX - g.cx) / r.camera.s
          const my = Math.min(Math.max((e.clientY - g.cy) / r.camera.s, g.min), g.max)
          r.previewMove(g.nodes.map((n) => ({ id: n.id, x: n.x + mx, y: n.y + my })))
          host.current!.style.cursor = 'grabbing'
          return
        }
        r.panBy(dx, dy)
        d.x = e.clientX
        d.y = e.clientY
      }
      return
    }
    const [x, y] = local(e)
    const stub = r.stubAt(x, y)
    const hit = r.hitTest(x, y)
    r.setOverlay({ hoverStub: stub, hoverNode: hit.kind === 'node' || hit.kind === 'port' ? hit.id ?? null : null })
    host.current!.style.cursor = hit.kind === 'stub' ? 'pointer' : hit.kind === 'node' || hit.kind === 'port' ? 'move' : 'grab'
  }

  const onPointerUp = (e: React.PointerEvent) => {
    const r = rendererRef.current
    const d = drag.current
    drag.current = null
    if (r && d?.box && d.moved) {
      r.setOverlay({ box: null })
      const [x1, y1] = toWorld(...local(e))
      const inside = r.nodesIn(Math.min(d.box.x, x1), Math.min(d.box.y, y1), Math.max(d.box.x, x1), Math.max(d.box.y, y1))
      useStore.getState().selectMany([...new Set([...d.box.keep, ...inside])])
      return
    }
    if (d?.group && d.moved) {
      r?.setOverlay({ dragging: [] })
      commitGroupDrag(d.group.nodes.map((n) => n.id))
      return
    }
    if (!r || !d || d.moved || d.button !== 0) return
    const [x, y] = local(e)
    const hit = r.hitTest(x, y)
    const s = useStore.getState()
    if (e.ctrlKey || e.metaKey) {
      // Adds or removes a node; a near miss must not lose the selection.
      if (hit.id) s.toggleSelected(hit.id)
    } else if (hit.kind === 'stub' && hit.stubTo) {
      s.select(hit.stubTo)
      r.flyTo(hit.stubTo)
    } else if ((hit.kind === 'node' || hit.kind === 'port') && hit.id) {
      s.select(hit.id)
    } else {
      s.select(null)
      s.setHighlight([])
    }
  }

  const onDoubleClick = (e: React.MouseEvent) => {
    const r = rendererRef.current
    if (!r) return
    const [x, y] = local(e)
    const hit = r.hitTest(x, y)
    if (hit.kind === 'node' && hit.id) r.flyTo(hit.id, Math.max(1, r.camera.s))
    else r.zoomAt(x, y, 2)
  }

  const onContextMenu = (e: React.MouseEvent) => {
    e.preventDefault()
    const r = rendererRef.current
    if (!r) return
    const [x, y] = local(e)
    const hit = r.hitTest(x, y)
    if (hit.id) {
      // Right-clicking one of several selected nodes acts on all of them.
      if (!useStore.getState().selected.includes(hit.id)) useStore.getState().select(hit.id)
      setMenu({ kind: 'node', x, y, node: hit.id })
    } else {
      const c = r.camera
      setMenu({ kind: 'canvas', x, y, wx: c.x + x / c.s, wy: c.y + y / c.s })
    }
  }

  /** Creates a node from the empty-canvas menu and puts it at the clicked point. */
  const createHere = (wx: number, wy: number, make: (key: string) => string) => {
    setMenu(null)
    const key = `place:${Date.now()}`
    const before = new Set(useStore.getState().project!.nodes.map((n) => n.id))
    const id = make(key)
    // A function or conversation starts with more than one node: the rest come along.
    const along = useStore.getState().project!.nodes.flatMap((n) => (n.id !== id && !before.has(n.id) ? [n.id] : []))
    if (id) pendingPlace.current = { at: [{ id, x: wx, y: wy }], along, key }
  }

  const createEventHere = (key: string) => {
    let id = ''
    edit((d) => {
      const n = makeNode(d as Project, 'event')
      ;(d as Project).nodes.push(n)
      id = n.id
    }, key)
    useStore.getState().select(id)
    return id
  }

  // ---- graph actions ----
  const edit = useStore((s) => s.edit)

  // ---- copy, paste, duplicate (App's shortcuts and the node menu use these) ----

  /** The selected nodes as they are now, and where they are. */
  const takeSelection = () => {
    const { project: p, selected: ids } = useStore.getState()
    const chosen = new Set(ids)
    const nodes = p?.nodes.filter((n) => chosen.has(n.id)) ?? []
    const at: Record<string, [number, number]> = {}
    for (const n of nodes) {
      const rect = rendererRef.current?.nodeRect(n.id)
      if (rect) at[n.id] = [rect.x, rect.y]
    }
    return { nodes, at }
  }

  /** Adds copies, shifted by what `move` returns for the originals' top-left corner, and selects them. */
  const addCopies = ({ nodes, at }: ReturnType<typeof takeSelection>, move: (x: number, y: number) => readonly [number, number]) => {
    if (!nodes.length) return
    const spots = Object.values(at)
    const [dx, dy] = spots.length ? move(Math.min(...spots.map((s) => s[0])), Math.min(...spots.map((s) => s[1]))) : [0, 0]
    const key = `place:${Date.now()}`
    let ids = new Map<string, string>()
    edit((d) => {
      ids = copyNodes(d as Project, nodes)
    }, key)
    pendingPlace.current = { at: nodes.filter((n) => at[n.id]).map((n) => ({ id: ids.get(n.id)!, x: at[n.id][0] + dx, y: at[n.id][1] + dy })), key }
    useStore.getState().selectMany([...ids.values()])
  }

  const copySelected = () => {
    const taken = takeSelection()
    if (taken.nodes.length) useStore.setState({ clip: taken })
  }

  const paste = () => {
    const r = rendererRef.current
    const clip = useStore.getState().clip
    if (!r || !clip) return
    const [wx, wy] = toWorld(...(mouse.current ?? ([r.size.w / 2, r.size.h / 2] as const)))
    addCopies(clip, (x, y) => [wx - x, wy - y])
  }

  const duplicateSelected = () => {
    const taken = takeSelection()
    // Next to the originals, on their right.
    const rects = taken.nodes.flatMap((n) => rendererRef.current?.nodeRect(n.id) ?? [])
    const right = Math.max(...rects.map((r) => r.x + r.w))
    addCopies(taken, (x) => [right + 60 - x, 0])
  }

  const deleteSelected = async () => {
    const { nodes } = takeSelection()
    if (!nodes.length) return
    const what = nodes.length === 1 ? `“${nodeLabel(nodes[0])}”` : `${nodes.length} nodes`
    if (await confirmDialog(`Delete ${what}? Connections to ${nodes.length === 1 ? 'it' : 'them'} are cleared. You can undo with Ctrl+Z.`)) {
      edit((d) => deleteNodes(d as Project, nodes.map((n) => n.id)))
      useStore.getState().select(null)
    }
  }

  useEffect(() => {
    selectionActions.current = { copy: copySelected, paste, duplicate: duplicateSelected, remove: deleteSelected }
    return () => {
      selectionActions.current = null
    }
  })

  const nodeMenuItems = (id: string) => {
    const p = useStore.getState().project!
    const n = findNode(p, id)
    if (!n) return []
    const count = useStore.getState().selected.filter((x) => findNode(p, x)).length
    if (count > 1)
      return [
        { label: `Copy ${count} nodes (Ctrl+C)`, run: copySelected },
        { label: `Duplicate ${count} nodes (Ctrl+D)`, run: duplicateSelected },
        { label: `Delete ${count} nodes`, danger: true, run: deleteSelected },
      ]
    const items: { label: string; run: () => void; danger?: boolean }[] = []
    // The debugger never stops inside a story function.
    if (breakpoints.includes(id) || !inFunction(p, id))
      items.push({ label: breakpoints.includes(id) ? '● Remove breakpoint (F9)' : '● Toggle breakpoint (F9)', run: () => useStore.getState().toggleBreakpoint(id) })
    items.push({ label: 'Copy (Ctrl+C)', run: copySelected })
    if (DUPLICABLE.includes(n.type) && p.start !== id) items.push({ label: 'Duplicate (Ctrl+D)', run: duplicateSelected })
    if (n.ui)
      items.push({
        label: '↺ Reset position',
        run: () =>
          edit((d) => {
            const x = findNode(d as Project, id)
            if (x) delete x.ui
          }),
      })
    items.push({
      label: 'Delete',
      danger: true,
      run: deleteSelected,
    })
    return items
  }

  const selectedRect = selection && camera ? rendererRef.current?.nodeRect(selection) : null
  const toolbarPos = selectedRect && rendererRef.current ? rendererRef.current.worldToScreen(selectedRect.x, selectedRect.y) : null
  const selectedNode = project && selection ? findNode(project, selection) : undefined

  return (
    <div className="canvas-wrap">
      <div
        ref={host}
        className="canvas-host"
        onWheel={onWheel}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerLeave={() => (mouse.current = null)}
        onDoubleClick={onDoubleClick}
        onContextMenu={onContextMenu}
      />
      {project && !project.nodes.length && <div className="canvas-empty">Your story is empty. Right-click here to add the first dialogue.</div>}

      {toolbarPos && selectedNode && selected.length < 2 && (
        <div className="node-toolbar" style={{ left: toolbarPos[0], top: toolbarPos[1] - 40 }}>
          <span className="node-toolbar-title">{TYPE_LABEL[selectedNode.type]}</span>
          {project && canPlayFrom(project, selectedNode) && <button onClick={() => startPlay(selectedNode.id)}>▶ Play</button>}
        </div>
      )}

      {menu?.kind === 'node' && project && findNode(project, menu.node) && (
        <div className="menu" style={{ left: menu.x, top: menu.y }}>
          {nodeMenuItems(menu.node).map((it: { label: string; run: () => void; danger?: boolean }) => (
            <button
              key={it.label}
              className={it.danger ? 'danger' : ''}
              onClick={() => {
                setMenu(null)
                it.run()
              }}
            >
              {it.label}
            </button>
          ))}
        </div>
      )}

      {menu?.kind === 'canvas' && project && (
        <div className="menu" style={{ left: menu.x, top: menu.y }}>
          <div className="menu-title">New here</div>
          <button onClick={() => createHere(menu.wx, menu.wy, (key) => createRootDialogue({ key, fly: false }))}>
            <MenuIcon name="dialogue" />
            Dialogue scene{project.start ? '' : ' (start)'}
          </button>
          <button onClick={() => createHere(menu.wx, menu.wy, createEventHere)}>
            <MenuIcon name="event" />
            Game event
          </button>
          <button onClick={() => createHere(menu.wx, menu.wy, (key) => createFunction({ key, fly: false }))}>
            <MenuIcon name="functions" />
            Story function
          </button>
          {project.characters.filter((c) => !project.nodes.some((n) => n.character === c.id)).length > 0 && <div className="menu-title">Conversation for…</div>}
          {project.characters
            .filter((c) => !project.nodes.some((n) => n.character === c.id))
            .map((c) => (
              <button key={c.id} onClick={() => createHere(menu.wx, menu.wy, (key) => createConversation(c.id, { key, fly: false }))}>
                <MenuIcon name="characters" />
                {c.displayName}
              </button>
            ))}
        </div>
      )}

      <Minimap camera={camera} />
      <ZoomBadge camera={camera} />
    </div>
  )
}

function ZoomBadge({ camera }: { camera: Camera | null }) {
  const placed = useStore((s) => !!s.project?.nodes.some((n) => n.ui))
  if (!camera) return null
  return (
    <div className="zoom-badge">
      <button title="Zoom out" onClick={() => rendererRef.current?.zoomAt(rendererRef.current.size.w / 2, rendererRef.current.size.h / 2, 0.6)}>
        −
      </button>
      <span>
        {Math.round(camera.s * 100)}%
      </span>
      <button title="Zoom in" onClick={() => rendererRef.current?.zoomAt(rendererRef.current.size.w / 2, rendererRef.current.size.h / 2, 1.6)}>
        +
      </button>
      <button title="Fit whole story (F)" onClick={() => rendererRef.current?.fit()}>
        ⤢
      </button>
      {placed && (
        <button
          title="Reset every hand-placed node to the automatic layout"
          onClick={async () => {
            const s = useStore.getState()
            const n = s.project?.nodes.filter((x) => x.ui).length ?? 0
            if (await confirmDialog(`Put ${n} hand-placed node${n === 1 ? '' : 's'} back in the automatic layout? You can undo with Ctrl+Z.`, 'Reset'))
              s.edit((p) => {
                for (const x of (p as Project).nodes) delete x.ui
              })
          }}
        >
          ↺
        </button>
      )}
    </div>
  )
}

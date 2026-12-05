// WebGL canvas for the whole story graph.
//
// Every zoom shows the same fully detailed nodes (text, choices, tags, notes, ports), only smaller.
//   near (s >= SNAP_BELOW)  live node views, built only for visible nodes
//   far  (s <  SNAP_BELOW)  each 6000-unit tile is rendered once into a texture at the nearest
//                           resolution level >= zoom (a mip chain), so 10k+ nodes stay smooth.
//                           Tiles still waiting for a snapshot briefly show plain node blocks.
// Connections are static GPU geometry built once per layout.

import { Application, BitmapText, Container, Graphics, RenderTexture, Sprite, Text } from 'pixi.js'
import Flatbush from 'flatbush'
import { COLORS, FONT_FAMILY, FONT_SIZE, HEADER_H, NOTE_GAP, NOTE_W, PAD, measure, noteHeight, type NodeGeom } from '../model/geometry'
import { nodeLabel, storyRegions } from '../model/ops'
import type { DNode, LayoutOutput, Project } from '../model/types'

/** Below this zoom nodes are drawn from tile snapshots instead of live views. */
export const SNAP_BELOW = 0.25
/** Snapshot resolutions (world → texture scale); each is half the previous. */
const LEVELS = [0.25, 0.125, 0.0625, 0.03125, 0.015625, 0.0078125]
/** From this level on text is under ~2px tall, so snapshots draw it as bars (see buildDetail). */
const GREEK_FROM = 1
/** Snapshot texture memory budget in pixels (~200 MB of RGBA). */
const SNAP_PIXELS = 50_000_000
/** Time a frame may spend building snapshots (at least one is built). */
const SNAP_BUDGET_MS = 10
/** Connections switch to 1px hairlines once their 2-unit width would be under a pixel. */
const HAIRLINE_BELOW = 0.5

/** Smallest snapshot level whose resolution is still >= the zoom (index into LEVELS). */
function levelFor(s: number): number {
  let k = 0
  while (k + 1 < LEVELS.length && LEVELS[k + 1] >= s) k++
  return k
}

interface Snap {
  sprite: Sprite
  rt: RenderTexture
  used: number
}

interface Tile {
  key: string
  // cull bounds: nodes + connections
  x0: number
  y0: number
  x1: number
  y1: number
  // snapshot bounds: nodes, notes and stubs owned by this tile
  cx0: number
  cy0: number
  cx1: number
  cy1: number
  owners: Placed[]
  stubs: StubRect[]
  edges: EdgeRec[]
  snaps: (Snap | undefined)[]
  nodes: Graphics
  thin: Graphics
  thick: Graphics
}

export interface Camera {
  x: number
  y: number
  s: number
}

export interface Hit {
  kind: 'none' | 'node' | 'port' | 'stub'
  id?: string
  port?: string
  stubTo?: string
}

interface Placed {
  node: DNode
  geom: NodeGeom
  x: number
  y: number
}

interface StubRect {
  id: string
  from: string
  to: string
  x: number
  y: number
  w: number
  h: number
  label: string
  port: string
  /** index among the node's include stubs (stacked on the right) */
  k: number
}

/** A drawn connection, kept so the ones touching a dragged node can be redrawn live. */
interface EdgeRec {
  from: Placed
  to: Placed
  port: string
  mid: [number, number][]
  color: number
  tile: Tile
}

export interface OverlayState {
  selection: string | null
  selected: string[]
  /** The selection box being drawn, in world coordinates. */
  box: { x0: number; y0: number; x1: number; y1: number } | null
  highlight: string[]
  errors: Set<string>
  warnings: Set<string>
  playNode: string | null
  /** The node the running game is on. */
  gameNode: string | null
  /** Node ids drawn with a red dot. */
  breakpoints: string[]
  hoverStub: StubRect | null
  hoverNode: string | null
  /** Nodes being dragged together. */
  dragging: string[]
}

const BITMAP_SIZE = 26 // glyphs rendered at 2x, displayed at 13 world units
const TEXT_STYLE = { fontFamily: FONT_FAMILY, fontSize: BITMAP_SIZE, fill: 0xffffff }

function btext(s: string, color: number, size = 13): BitmapText {
  const t = new BitmapText({ text: s, style: TEXT_STYLE })
  t.tint = color
  t.scale.set(size / BITMAP_SIZE)
  return t
}

/** The name of a box on the canvas (scene, conversation, function or group): thin, widely spaced
 *  capitals, like a blueprint. It lives in world space, so it shrinks with the nodes instead of piling
 *  up on screen. */
function regionTitle(s: string, color: number, maxW: number): Text {
  // Not the system's locale (a Turkish one would dot every I); the function sign stays lower case.
  const caps = s.toUpperCase().replaceAll('Ƒ', 'ƒ')
  const t = new Text({ text: caps, style: { fontFamily: 'Bahnschrift, sans-serif', fontWeight: '300', fontSize: 30, letterSpacing: 5, fill: color }, resolution: 2 })
  if (t.width > maxW) t.scale.set(maxW / t.width)
  return t
}

interface InkOptions {
  maxW?: number
  alpha?: number
  /** x is the right edge */
  right?: boolean
}

/** Writes text into a node view and returns its width. In greek mode each text becomes one bar of the
 *  same size and colour (all bars share one Graphics, added on top by `done()`). */
function textWriter(c: Container, greek: boolean) {
  const bars = greek ? new Graphics() : null
  const ink = (s: string, color: number, size: number, x: number, y: number, o: InkOptions = {}): number => {
    if (!s) return 0
    const alpha = o.alpha ?? 1
    if (bars) {
      const w = Math.min(o.maxW ?? Infinity, measure(s) * (size / FONT_SIZE))
      bars.rect(o.right ? x - w : x, y + size * 0.3, w, size * 0.55).fill({ color, alpha: alpha * 0.6 })
      return w
    }
    const t = btext(s, color, size)
    t.alpha = alpha
    if (o.maxW !== undefined && t.width > o.maxW) t.scale.set((size / BITMAP_SIZE) * (Math.max(1, o.maxW) / t.width))
    t.position.set(o.right ? x - t.width : x, y)
    c.addChild(t)
    return t.width
  }
  ink.done = () => {
    if (bars) c.addChild(bars)
  }
  return ink
}

export class CanvasRenderer {
  app = new Application()
  world = new Container()
  camera: Camera = { x: -200, y: -100, s: 0.6 }
  onCamera: ((c: Camera) => void) | null = null

  private regionLayer = new Container()
  private staticNodes = new Container()
  private edgesThin = new Container()
  private edgesThick = new Container()
  /** Connections of the node being dragged, redrawn on every move. */
  private dragEdges = new Graphics()
  private dragRecs: EdgeRec[] = []
  private snapLayer = new Container()
  private notesLayer = new Container() // under every node: a note never covers a node
  private viewsLayer = new Container()
  private stubLayer = new Container()
  private overlay = new Graphics()

  private placed: Placed[] = []
  private byId = new Map<string, Placed>()
  private index: Flatbush | null = null
  private stubs: StubRect[] = []
  private stubIndex: Flatbush | null = null
  private views = new Map<string, { view: Container; note: Container | null; geom: NodeGeom }>()
  private stubViews = new Map<string, Container>()
  private ownerTile = new Map<string, Tile>()
  private frame = 0
  private overlayState: OverlayState = { selection: null, selected: [], box: null, highlight: [], errors: new Set(), warnings: new Set(), playNode: null, gameNode: null, breakpoints: [], hoverStub: null, hoverNode: null, dragging: [] }
  private renderQueued = false
  private anim: number | null = null
  private ready = false
  bounds = { x: 0, y: 0, w: 1, h: 1 }

  async init(host: HTMLElement) {
    await this.app.init({
      resizeTo: host,
      // See-through: the night-blue canvas background comes from the page's CSS (.canvas-host).
      backgroundAlpha: 0,
      antialias: true,
      autoStart: false,
      resolution: Math.min(window.devicePixelRatio || 1, 2),
      autoDensity: true,
      preference: 'webgl',
    })
    host.appendChild(this.app.canvas)
    this.world.addChild(this.regionLayer, this.edgesThin, this.edgesThick, this.dragEdges, this.staticNodes, this.snapLayer, this.notesLayer, this.viewsLayer, this.stubLayer, this.overlay)
    this.app.stage.addChild(this.world)
    this.ready = true
    new ResizeObserver(() => this.requestRender()).observe(host)
    this.requestRender()
  }

  destroy() {
    this.ready = false
    if (this.anim) cancelAnimationFrame(this.anim)
    this.app.destroy(true, { children: true })
  }

  /** Live node views (and ports) are in use at this zoom. */
  get near(): boolean {
    return this.camera.s >= SNAP_BELOW
  }

  get size() {
    // app.screen is in CSS pixels (renderer.width already is too in Pixi v8).
    return { w: this.app.screen?.width || 1, h: this.app.screen?.height || 1 }
  }

  // ---------------- data ----------------

  setData(project: Project, layout: LayoutOutput, geomOf: (n: DNode) => NodeGeom) {
    this.placed = []
    this.byId.clear()
    for (const n of project.nodes) {
      const pos = layout.positions[n.id]
      if (!pos) continue
      const p: Placed = { node: n, geom: geomOf(n), x: pos[0], y: pos[1] }
      this.placed.push(p)
      this.byId.set(n.id, p)
    }
    this.index = null
    if (this.placed.length) {
      const idx = new Flatbush(this.placed.length)
      for (const p of this.placed) idx.add(p.x, p.y, p.x + p.geom.w, p.y + p.geom.h)
      idx.finish()
      this.index = idx
    }
    let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity]
    for (const p of this.placed) {
      x0 = Math.min(x0, p.x)
      y0 = Math.min(y0, p.y)
      x1 = Math.max(x1, p.x + p.geom.w)
      y1 = Math.max(y1, p.y + p.geom.h)
    }
    this.bounds = this.placed.length ? { x: x0, y: y0, w: Math.max(1, x1 - x0), h: Math.max(1, y1 - y0) } : { x: 0, y: 0, w: 1, h: 1 }

    this.buildStatic(project, layout)
    this.buildStubs(project, layout)
    this.buildRegions(project)
    for (const v of this.views.values()) this.destroyView(v)
    this.views.clear()
    for (const v of this.stubViews.values()) v.destroy({ children: true })
    this.stubViews.clear()
    this.requestRender()
  }

  /** Live positions while nodes are being dragged (committed on drop, then setData rebuilds edges). */
  previewMove(moves: { id: string; x: number; y: number }[]) {
    const moved = new Map<string, Placed>()
    for (const { id, x, y } of moves) {
      const p = this.byId.get(id)
      if (!p) continue
      p.x = x
      p.y = y
      moved.set(id, p)
      const v = this.views.get(id)
      if (v) {
        v.view.position.set(x, y)
        v.note?.position.set(x, y)
      }
    }
    for (const s of this.stubs) {
      const p = moved.get(s.from)
      if (!p) continue
      ;[s.x, s.y] = this.stubPos(p, s.port, s.k, s.w)
      this.stubViews.get(s.id)?.position.set(s.x, s.y)
    }
    this.drawDragEdges()
    this.requestRender()
  }

  /** Nodes that touch a world rectangle. */
  nodesIn(x0: number, y0: number, x1: number, y1: number): string[] {
    return this.index ? this.index.search(x0, y0, x1, y1).map((i) => this.placed[i].node.id) : []
  }

  /** Content edits that did not move anything: swap node data, rebuild only changed views. */
  refreshNodes(project: Project, geomOf: (n: DNode) => NodeGeom) {
    const byId = new Map(project.nodes.map((n) => [n.id, n]))
    let changed = false
    for (const p of this.placed) {
      const n = byId.get(p.node.id)
      if (n && n !== p.node) {
        p.node = n
        p.geom = geomOf(n)
        changed = true
        const t = this.ownerTile.get(n.id)
        if (t) this.dropSnaps(t)
      }
    }
    if (changed) this.requestRender()
  }

  private portPoint(p: Placed, port: string): [number, number] {
    const pg = p.geom.ports.find((x) => x.key === port)
    return [p.x + (pg ? pg.x : p.geom.w / 2), p.y + p.geom.h]
  }

  /** Static geometry is split into world tiles so off-screen tiles are culled, and each tile's
   *  geometry is uploaded to the GPU once (no per-frame batching). */
  private tiles: Tile[] = []

  private tileFor(x: number, y: number): Tile {
    const T = 6000
    const key = `${Math.floor(x / T)}:${Math.floor(y / T)}`
    let t = this.tileMap.get(key)
    if (!t) {
      const mk = () => {
        const g = new Graphics()
        g.context.batchMode = 'no-batch'
        return g
      }
      t = {
        key,
        x0: Infinity, y0: Infinity, x1: -Infinity, y1: -Infinity,
        cx0: Infinity, cy0: Infinity, cx1: -Infinity, cy1: -Infinity,
        owners: [], stubs: [], edges: [], snaps: [],
        nodes: mk(), thin: mk(), thick: mk(),
      }
      this.tileMap.set(key, t)
      this.tiles.push(t)
      this.staticNodes.addChild(t.nodes)
      this.edgesThin.addChild(t.thin)
      this.edgesThick.addChild(t.thick)
    }
    return t
  }
  private tileMap = new Map<string, Tile>()

  private grow(t: Tile, x0: number, y0: number, x1: number, y1: number) {
    t.x0 = Math.min(t.x0, x0)
    t.y0 = Math.min(t.y0, y0)
    t.x1 = Math.max(t.x1, x1)
    t.y1 = Math.max(t.y1, y1)
  }

  private growContent(t: Tile, x0: number, y0: number, x1: number, y1: number) {
    t.cx0 = Math.min(t.cx0, x0)
    t.cy0 = Math.min(t.cy0, y0)
    t.cx1 = Math.max(t.cx1, x1)
    t.cy1 = Math.max(t.cy1, y1)
    this.grow(t, x0, y0, x1, y1)
  }

  private buildStatic(project: Project, layout: LayoutOutput) {
    for (const t of this.tiles) {
      this.dropSnaps(t)
      t.nodes.destroy()
      t.thin.destroy()
      t.thick.destroy()
    }
    this.tiles = []
    this.tileMap.clear()
    this.ownerTile.clear()
    this.dragRecs = []
    this.dragEdges.clear()
    for (const p of this.placed) {
      const fill = fillOf(p.node)
      const t = this.tileFor(p.x, p.y)
      t.owners.push(p)
      this.ownerTile.set(p.node.id, t)
      // Notes sit to the right of the node (see buildDetail).
      const noteH = p.node.note ? noteHeight(p.node.note) : 0
      this.growContent(t, p.x - 4, p.y - 4, p.x + p.geom.w + (p.node.note ? NOTE_GAP + NOTE_W + 4 : 4), p.y + Math.max(p.geom.h, noteH) + 4)
      t.nodes.roundRect(p.x, p.y, p.geom.w, p.geom.h, 10).fill(fill)
      t.nodes.rect(p.x, p.y, p.geom.w, Math.min(HEADER_H, p.geom.h)).fill(p.geom.headerColor)
    }

    const nodeIds = new Set(project.nodes.map((n) => n.id))
    for (const e of layout.edges) {
      const sep = e.id.indexOf(':')
      const from = this.byId.get(e.id.slice(0, sep))
      const port = e.id.slice(sep + 1)
      const src = from?.node
      if (!from || !src) continue
      const toId = targetOf(src, port)
      const to = toId && nodeIds.has(toId) ? this.byId.get(toId) : undefined
      if (!to) continue
      const tile = this.tileFor(from.x, from.y)
      const rec: EdgeRec = { from, to, port, mid: e.points, color: port === 'target' ? COLORS.call : COLORS.edge, tile }
      for (const [px, py] of this.edgePoints(rec)) this.grow(tile, px - 10, py - 10, px + 10, py + 10)
      tile.edges.push(rec)
    }
    for (const t of this.tiles) this.drawTileEdges(t)
  }

  private edgePoints(e: EdgeRec, withMid = true): [number, number][] {
    return [this.portPoint(e.from, e.port), ...(withMid ? e.mid : []), [e.to.x + e.to.geom.w / 2, e.to.y]]
  }

  private strokeEdge(gr: Graphics, pts: [number, number][], color: number, hair: boolean) {
    gr.moveTo(pts[0][0], pts[0][1])
    for (let i = 1; i < pts.length; i++) {
      const [ax, ay] = pts[i - 1]
      const [bx, by] = pts[i]
      const dy = Math.max(20, Math.abs(by - ay) / 2)
      gr.bezierCurveTo(ax, ay + dy, bx, by - dy, bx, by)
    }
    gr.stroke(hair ? { width: 1, color, alpha: 0.9, pixelLine: true } : { width: 2, color, alpha: 0.9 })
    const [ex, ey] = pts[pts.length - 1]
    gr.poly([ex - 6, ey - 10, ex + 6, ey - 10, ex, ey]).fill(color)
  }

  /** (Re)draws a tile's connections, leaving out those touching `skip` (drawn live while dragging). */
  private drawTileEdges(t: Tile, skip: Set<string> | null = null) {
    t.thin.clear()
    t.thick.clear()
    for (const e of t.edges) {
      if (skip && (skip.has(e.from.node.id) || skip.has(e.to.node.id))) continue
      const pts = this.edgePoints(e)
      this.strokeEdge(t.thin, pts, e.color, true)
      this.strokeEdge(t.thick, pts, e.color, false)
    }
  }

  /** Live connections of the dragged nodes: straight from its port to its target (routing comes on drop). */
  private drawDragEdges() {
    const g = this.dragEdges
    g.clear()
    const hair = this.camera.s < HAIRLINE_BELOW
    for (const e of this.dragRecs) this.strokeEdge(g, this.edgePoints(e, false), e.color, hair)
  }

  private stubPos(from: Placed, port: string, k: number, w: number): [number, number] {
    if (port.startsWith('inc:')) {
      // Stacked on the right, below the writer's note if there is one.
      const top = from.node.note ? noteHeight(from.node.note) + 10 : 8
      return [from.x + from.geom.w + 8, from.y + top + k * 26]
    }
    const [px, py] = this.portPoint(from, port)
    return [px - w / 2, py + 10]
  }

  private buildStubs(project: Project, layout: LayoutOutput) {
    this.stubs = []
    const perNode = new Map<string, number>()
    for (const s of layout.stubs) {
      const from = this.byId.get(s.from)
      const to = project.nodes.find((n) => n.id === s.to)
      if (!from || !to) continue
      const port = s.id.slice(s.id.indexOf(':') + 1)
      const isInclude = port.startsWith('inc:')
      const label = `${isInclude ? '⇶' : port === 'target' ? '↪' : '↱'} ${nodeLabel(to)}`
      const w = Math.min(220, 26 + label.length * 7)
      const k = isInclude ? perNode.get(s.from) ?? 0 : 0
      if (isInclude) perNode.set(s.from, k + 1)
      const [x, y] = this.stubPos(from, port, k, w)
      const rect: StubRect = { id: s.id, from: s.from, to: s.to, x, y, w, h: 22, label, port, k }
      this.stubs.push(rect)
      const t = this.ownerTile.get(s.from)
      if (t) {
        t.stubs.push(rect)
        this.growContent(t, x - 2, y - 2, x + w + 2, y + 24)
      }
    }
    this.stubIndex = null
    if (this.stubs.length) {
      const idx = new Flatbush(this.stubs.length)
      for (const s of this.stubs) idx.add(s.x, s.y, s.x + s.w, s.y + s.h)
      idx.finish()
      this.stubIndex = idx
    }
  }

  private buildRegions(project: Project) {
    this.regionLayer.removeChildren().forEach((c) => c.destroy({ children: true }))
    const g = new Graphics()
    this.regionLayer.addChild(g)
    // Automatic boxes: each scene, character conversation and story function with its nodes.
    for (const reg of storyRegions(project)) {
      const members = reg.nodes.map((id) => this.byId.get(id)).filter((x): x is Placed => !!x)
      if (!members.length) continue
      const right = (m: Placed) => m.x + m.geom.w + (m.node.note ? NOTE_GAP + NOTE_W : 0)
      const x0 = Math.min(...members.map((m) => m.x)) - 56
      const y0 = Math.min(...members.map((m) => m.y)) - 84
      const x1 = Math.max(...members.map(right)) + 56
      const y1 = Math.max(...members.map((m) => m.y + m.geom.h)) + 64
      g.roundRect(x0, y0, x1 - x0, y1 - y0, 48).fill({ color: reg.color, alpha: 0.045 }).stroke({ width: 2, color: reg.color, alpha: 0.3 })
      const label = regionTitle(reg.label, reg.color, x1 - x0 - 60)
      label.position.set(x0 + 30, y0 + 20)
      this.regionLayer.addChild(label)
    }
    // The writer's own groups, on top.
    for (const grp of project.groups) {
      const members = grp.nodes.map((id) => this.byId.get(id)).filter((x): x is Placed => !!x)
      if (!members.length) continue
      const x0 = Math.min(...members.map((m) => m.x)) - 40
      const y0 = Math.min(...members.map((m) => m.y)) - 60
      const x1 = Math.max(...members.map((m) => m.x + m.geom.w)) + 40
      const y1 = Math.max(...members.map((m) => m.y + m.geom.h)) + 40
      const color = parseInt(grp.color.replace('#', ''), 16) || COLORS.accent
      g.roundRect(x0, y0, x1 - x0, y1 - y0, 40).fill({ color, alpha: 0.08 }).stroke({ width: 2, color, alpha: 0.4 })
      const label = regionTitle(grp.name, color, x1 - x0 - 52)
      label.position.set(x0 + 26, y0 + 15)
      this.regionLayer.addChild(label)
    }
  }

  setOverlay(s: Partial<OverlayState>) {
    // Dragged nodes are drawn live on top; their tile snapshots are redrawn without them (and with them again after).
    if (s.dragging !== undefined && s.dragging !== this.overlayState.dragging) {
      const owners = new Set([...this.overlayState.dragging, ...s.dragging].map((id) => this.ownerTile.get(id)))
      for (const t of owners) if (t) this.dropSnaps(t)
      // Their connections leave the static tiles and are drawn live until the drop.
      const ids = new Set(s.dragging)
      const touched = new Set<Tile>(this.dragRecs.map((e) => e.tile))
      this.dragRecs = ids.size ? this.tiles.flatMap((t) => t.edges.filter((e) => ids.has(e.from.node.id) || ids.has(e.to.node.id))) : []
      for (const e of this.dragRecs) touched.add(e.tile)
      for (const t of touched) this.drawTileEdges(t, ids)
      this.drawDragEdges()
    }
    this.overlayState = { ...this.overlayState, ...s }
    this.requestRender()
  }

  // ---------------- camera ----------------

  setCamera(c: Camera) {
    this.camera = { ...c, s: Math.min(3, Math.max(0.004, c.s)) }
    this.onCamera?.(this.camera)
    this.requestRender()
  }

  zoomAt(sx: number, sy: number, factor: number) {
    const c = this.camera
    const s = Math.min(3, Math.max(0.004, c.s * factor))
    const wx = c.x + sx / c.s
    const wy = c.y + sy / c.s
    this.setCamera({ s, x: wx - sx / s, y: wy - sy / s })
  }

  panBy(dx: number, dy: number) {
    this.setCamera({ ...this.camera, x: this.camera.x - dx / this.camera.s, y: this.camera.y - dy / this.camera.s })
  }

  animateTo(target: Camera, ms = 450) {
    if (this.anim) cancelAnimationFrame(this.anim)
    const from = { ...this.camera }
    const t0 = performance.now()
    const step = (now: number) => {
      const k = Math.min(1, (now - t0) / ms)
      const e = 1 - Math.pow(1 - k, 3)
      // Interpolate zoom in log space for a natural feel.
      const s = Math.exp(Math.log(from.s) + (Math.log(target.s) - Math.log(from.s)) * e)
      const { w, h } = this.size
      const cx0 = from.x + w / 2 / from.s
      const cy0 = from.y + h / 2 / from.s
      const cx1 = target.x + w / 2 / target.s
      const cy1 = target.y + h / 2 / target.s
      const cx = cx0 + (cx1 - cx0) * e
      const cy = cy0 + (cy1 - cy0) * e
      this.setCamera({ s, x: cx - w / 2 / s, y: cy - h / 2 / s })
      this.anim = k < 1 ? requestAnimationFrame(step) : null
    }
    this.anim = requestAnimationFrame(step)
  }

  /** Camera that centres a world rect at a given zoom. */
  cameraFor(x: number, y: number, w: number, h: number, s?: number): Camera {
    const { w: vw, h: vh } = this.size
    const scale = s ?? Math.min(2, Math.max(0.004, Math.min(vw / (w + 120), vh / (h + 120))))
    return { s: scale, x: x + w / 2 - vw / 2 / scale, y: y + h / 2 - vh / 2 / scale }
  }

  flyTo(id: string, zoom?: number) {
    const p = this.byId.get(id)
    if (!p) return
    const s = zoom ?? Math.max(this.camera.s, 0.9)
    this.animateTo(this.cameraFor(p.x, p.y, p.geom.w, p.geom.h, s))
  }

  fit() {
    const b = this.bounds
    this.animateTo(this.cameraFor(b.x, b.y, b.w, b.h))
  }

  nodeRect(id: string) {
    const p = this.byId.get(id)
    return p ? { x: p.x, y: p.y, w: p.geom.w, h: p.geom.h } : null
  }

  worldToScreen(x: number, y: number): [number, number] {
    return [(x - this.camera.x) * this.camera.s, (y - this.camera.y) * this.camera.s]
  }

  // ---------------- hit testing ----------------

  hitTest(sx: number, sy: number): Hit {
    const c = this.camera
    const wx = c.x + sx / c.s
    const wy = c.y + sy / c.s
    const near = this.near
    if (this.stubIndex) {
      const ids = this.stubIndex.search(wx, wy, wx, wy)
      if (ids.length) {
        const s = this.stubs[ids[0]]
        return { kind: 'stub', id: s.from, stubTo: s.to }
      }
    }
    if (!this.index) return { kind: 'none' }
    // Ports are only grabbable once a node is big enough on screen to aim at them.
    const pad = near ? 12 / c.s : 0
    const hits = this.index.search(wx, wy - pad, wx, wy)
    for (const i of hits) {
      const p = this.placed[i]
      if (near) {
        const r = Math.max(10, 10 / c.s)
        for (const port of p.geom.ports) {
          const px = p.x + port.x
          const py = p.y + p.geom.h - 8
          if ((wx - px) ** 2 + (wy - py) ** 2 <= r * r) return { kind: 'port', id: p.node.id, port: port.key }
        }
      }
      if (wy >= p.y && wy <= p.y + p.geom.h) return { kind: 'node', id: p.node.id }
    }
    return { kind: 'none' }
  }

  stubAt(sx: number, sy: number): StubRect | null {
    if (!this.stubIndex) return null
    const c = this.camera
    const wx = c.x + sx / c.s
    const wy = c.y + sy / c.s
    const ids = this.stubIndex.search(wx, wy, wx, wy)
    return ids.length ? this.stubs[ids[0]] : null
  }

  // ---------------- rendering ----------------

  requestRender() {
    if (this.renderQueued || !this.ready) return
    this.renderQueued = true
    requestAnimationFrame(() => {
      this.renderQueued = false
      if (this.ready) this.render()
    })
  }

  private visibleRect(margin = 0.15) {
    const { w, h } = this.size
    const c = this.camera
    const mw = (w / c.s) * margin
    const mh = (h / c.s) * margin
    return { x0: c.x - mw, y0: c.y - mh, x1: c.x + w / c.s + mw, y1: c.y + h / c.s + mh }
  }

  private render() {
    const c = this.camera
    const near = this.near
    this.frame++
    this.world.scale.set(c.s)
    this.world.position.set(-c.x * c.s, -c.y * c.s)

    const hair = c.s < HAIRLINE_BELOW
    this.edgesThin.visible = hair
    this.edgesThick.visible = !hair
    this.stubLayer.visible = near
    this.snapLayer.visible = !near

    // Cull static tiles outside the view.
    const vr = this.visibleRect(0.05)
    for (const t of this.tiles) {
      const on = t.x1 >= vr.x0 && t.x0 <= vr.x1 && t.y1 >= vr.y0 && t.y0 <= vr.y1
      t.thin.visible = t.thick.visible = on
      t.nodes.visible = false
    }

    if (near) {
      this.syncViews(null)
      this.syncStubs()
    } else {
      this.syncSnapshots(vr)
      this.syncViews(this.overlayState.dragging)
    }
    this.drawOverlay()
    this.app.render()
  }

  /** Far zoom: show each visible tile's snapshot at the current level, building a few per frame. */
  private syncSnapshots(vr: { x0: number; y0: number; x1: number; y1: number }) {
    const level = levelFor(this.camera.s)
    const deadline = performance.now() + SNAP_BUDGET_MS
    let built = 0
    let pending = false
    for (const t of this.tiles) {
      for (const s of t.snaps) if (s) s.sprite.visible = false
      const on = t.owners.length > 0 && t.cx1 >= vr.x0 && t.cx0 <= vr.x1 && t.cy1 >= vr.y0 && t.cy0 <= vr.y1
      if (!on) continue
      let snap = t.snaps[level]
      if (!snap && (built === 0 || performance.now() < deadline)) {
        snap = this.buildSnapshot(t, level)
        built++
      }
      if (!snap) {
        pending = true
        // Meanwhile: the sharpest other level already built, else plain node blocks.
        snap = t.snaps.find((s) => !!s)
      }
      if (snap) {
        snap.sprite.visible = true
        snap.used = this.frame
      } else t.nodes.visible = true
    }
    if (pending) this.requestRender()
    this.evictSnaps()
  }

  private buildSnapshot(t: Tile, level: number): Snap {
    const cw = t.cx1 - t.cx0
    const ch = t.cy1 - t.cy0
    const r = Math.min(LEVELS[level], 4096 / cw, 4096 / ch)
    const rt = RenderTexture.create({ width: Math.max(1, Math.ceil(cw * r)), height: Math.max(1, Math.ceil(ch * r)), resolution: 1, antialias: true })
    const root = new Container()
    const inner = new Container()
    root.addChild(inner)
    inner.scale.set(r)
    inner.position.set(-t.cx0 * r, -t.cy0 * r)
    const dragging = new Set(this.overlayState.dragging)
    const greek = level >= GREEK_FROM
    // Notes first, so nodes are drawn over them.
    for (const p of t.owners) {
      const note = dragging.has(p.node.id) ? null : this.buildNote(p, greek)
      if (note) {
        note.position.set(p.x, p.y)
        inner.addChild(note)
      }
    }
    for (const p of t.owners) {
      if (dragging.has(p.node.id)) continue
      const v = this.buildDetail(p, greek)
      v.position.set(p.x, p.y)
      inner.addChild(v)
    }
    for (const s of t.stubs) if (!dragging.has(s.from)) inner.addChild(this.buildStubView(s, greek))
    this.app.renderer.render({ container: root, target: rt, clear: true, clearColor: [0, 0, 0, 0] })
    root.destroy({ children: true })
    const sprite = new Sprite(rt)
    sprite.position.set(t.cx0, t.cy0)
    sprite.scale.set(1 / r)
    this.snapLayer.addChild(sprite)
    const snap = { sprite, rt, used: this.frame }
    t.snaps[level] = snap
    return snap
  }

  private dropSnaps(t: Tile) {
    for (const s of t.snaps) {
      if (!s) continue
      s.sprite.destroy()
      s.rt.destroy(true)
    }
    t.snaps = []
  }

  /** Keeps texture memory bounded: least recently shown snapshots go first, never ones on screen. */
  private evictSnaps() {
    const all: { t: Tile; k: number; s: Snap }[] = []
    let pixels = 0
    for (const t of this.tiles)
      t.snaps.forEach((s, k) => {
        if (!s) return
        all.push({ t, k, s })
        pixels += s.rt.width * s.rt.height
      })
    if (pixels <= SNAP_PIXELS) return
    all.sort((a, b) => a.s.used - b.s.used)
    for (const { t, k, s } of all) {
      if (pixels <= SNAP_PIXELS || s.used === this.frame) break
      pixels -= s.rt.width * s.rt.height
      s.sprite.destroy()
      s.rt.destroy(true)
      t.snaps[k] = undefined
    }
  }

  /** Live node views for visible nodes; `only` limits them to given ids (nodes dragged at far zoom). */
  private syncViews(only: string[] | null) {
    const r = this.visibleRect()
    const show = new Set<Placed>()
    if (!only && this.index) for (const i of this.index.search(r.x0, r.y0, r.x1, r.y1)) show.add(this.placed[i])
    // Dragged nodes are not where the index has them: a big group may reach into view from outside it.
    for (const id of only ?? this.overlayState.dragging) {
      const p = this.byId.get(id)
      if (p && p.x <= r.x1 && p.x + p.geom.w >= r.x0 && p.y <= r.y1 && p.y + p.geom.h >= r.y0) show.add(p)
    }
    const wanted = new Set<string>()
    for (const p of show) {
      wanted.add(p.node.id)
      const cur = this.views.get(p.node.id)
      if (cur && cur.geom === p.geom) {
        cur.view.position.set(p.x, p.y)
        cur.view.visible = true
        if (cur.note) {
          cur.note.position.set(p.x, p.y)
          cur.note.visible = true
        }
        continue
      }
      if (cur) this.destroyView(cur)
      const view = this.buildDetail(p)
      view.position.set(p.x, p.y)
      this.viewsLayer.addChild(view)
      const note = this.buildNote(p)
      if (note) {
        note.position.set(p.x, p.y)
        this.notesLayer.addChild(note)
      }
      this.views.set(p.node.id, { view, note, geom: p.geom })
    }
    for (const [id, v] of this.views) {
      if (!wanted.has(id)) {
        if (this.views.size > 700) {
          this.destroyView(v)
          this.views.delete(id)
        } else {
          v.view.visible = false
          if (v.note) v.note.visible = false
        }
      }
    }
  }

  private destroyView(v: { view: Container; note: Container | null }) {
    v.view.destroy({ children: true })
    v.note?.destroy({ children: true })
  }

  private syncStubs() {
    if (!this.stubIndex) return
    const r = this.visibleRect()
    const ids = this.stubIndex.search(r.x0, r.y0, r.x1, r.y1)
    const wanted = new Set<string>()
    for (const i of ids) {
      const s = this.stubs[i]
      wanted.add(s.id)
      let v = this.stubViews.get(s.id)
      if (!v) {
        v = this.buildStubView(s)
        this.stubLayer.addChild(v)
        this.stubViews.set(s.id, v)
      }
      v.visible = true
    }
    for (const [id, v] of this.stubViews) if (!wanted.has(id)) v.visible = false
  }

  private buildStubView(s: StubRect, greek = false): Container {
    const v = new Container()
    v.addChild(new Graphics().roundRect(0, 0, s.w, s.h, 11).fill({ color: COLORS.panel }).stroke({ width: 1, color: COLORS.stub, alpha: 0.6 }))
    const ink = textWriter(v, greek)
    ink(s.label, COLORS.stub, 12, 9, 4, { maxW: s.w - 14 })
    ink.done()
    v.position.set(s.x, s.y)
    return v
  }

  /** The writer's note to the right of a node (node-local coordinates), kept in its own layer so it
   *  always sits under the nodes. */
  private buildNote(p: Placed, greek = false): Container | null {
    const note = p.node.note
    if (!note) return null
    const c = new Container()
    const x = p.geom.w + NOTE_GAP
    c.addChild(new Graphics().roundRect(x, 0, NOTE_W, noteHeight(note), 6).fill({ color: COLORS.note, alpha: 0.92 }))
    const ink = textWriter(c, greek)
    const lines = note.match(/.{1,30}(\s|$)/g) ?? [note]
    lines.slice(0, 8).forEach((l, i) => ink(l.trim(), 0x3a3520, 12, x + 10, 8 + i * 16))
    ink.done()
    return c
  }

  /** One node, fully detailed. `greek` (small snapshots, where text is ~1px tall) draws each text
   *  as a bar of the same size and colour instead of glyphs: it looks the same and is far cheaper. */
  private buildDetail(p: Placed, greek = false): Container {
    const { geom: g, node: n } = p
    const c = new Container()
    const bg = new Graphics()
    const fill = fillOf(n)
    bg.roundRect(0, 0, g.w, g.h, 10).fill(fill).stroke({ width: 1.5, color: COLORS.border })
    bg.roundRect(0, 0, g.w, HEADER_H, 10).fill(g.headerColor)
    bg.rect(0, HEADER_H - 10, g.w, 10).fill(g.headerColor)
    c.addChild(bg)
    const ink = textWriter(c, greek)

    const subW = ink(g.subtitle, 0x1c1e20, 11, g.w - PAD, 9, { alpha: 0.7, right: true })
    ink(g.title, 0x1c1e20, 14, PAD, 7, { maxW: g.w - PAD * 3 - subW })

    for (const row of g.rows) {
      switch (row.kind) {
        case 'speaker':
          ink(row.text, row.color ?? COLORS.accent, 11, PAD, row.y + 2)
          break
        case 'text':
        case 'logic':
          ink(row.text, row.color ?? COLORS.text, 13, PAD, row.y)
          break
        case 'muted':
        case 'include':
          ink(row.text, COLORS.muted, 12, PAD, row.y + 1)
          break
        case 'tags':
          ink(row.text, 0x8fb8e8, 11, PAD, row.y + 3)
          break
        case 'divider':
          bg.moveTo(PAD, row.y + 3).lineTo(g.w - PAD, row.y + 3).stroke({ width: 1, color: COLORS.border })
          break
        case 'choice':
          bg.roundRect(PAD - 4, row.y, g.w - PAD * 2 + 8, 21, 6).fill({ color: 0x3e4248 })
          ink(row.text, COLORS.accent, 13, PAD + 2, row.y + 3)
          break
      }
    }
    // Ports
    for (const port of g.ports) {
      const py = g.h - 8
      const connected = !!port.to
      bg.circle(port.x, py, 7).fill(connected ? COLORS.accent : COLORS.panel).stroke({ width: 2, color: connected ? COLORS.accent : COLORS.muted })
      if (g.ports.length > 1) ink(port.label, COLORS.muted, 10, port.x + 10, py - 7)
    }
    ink.done()
    return c
  }

  private drawOverlay() {
    const o = this.overlay
    const s = this.overlayState
    const k = 1 / this.camera.s
    o.clear()
    const outline = (id: string, color: number, width: number, alpha = 1) => {
      const p = this.byId.get(id)
      if (!p) return
      const pad = 4 * Math.max(1, k * 0.5)
      o.roundRect(p.x - pad, p.y - pad, p.geom.w + pad * 2, p.geom.h + pad * 2, 12).stroke({ width: width * Math.max(1, k), color, alpha })
    }
    // Problem and highlight outlines only for visible nodes: there can be thousands.
    if (this.index && (s.warnings.size || s.errors.size || s.highlight.length)) {
      const r = this.visibleRect(0.05)
      const hl = new Set(s.highlight)
      for (const i of this.index.search(r.x0, r.y0, r.x1, r.y1)) {
        const id = this.placed[i].node.id
        if (s.errors.has(id)) outline(id, COLORS.error, 2.5)
        else if (s.warnings.has(id) && (this.near || s.warnings.size < 500)) outline(id, COLORS.warning, 1.5, 0.7)
        if (hl.has(id)) outline(id, 0x8fb8e8, 3)
      }
    }
    if (s.hoverNode && s.hoverNode !== s.selection) outline(s.hoverNode, COLORS.accent, 2, 0.75)
    for (const id of s.breakpoints) {
      const p = this.byId.get(id)
      if (p) o.circle(p.x, p.y + HEADER_H / 2, 7 * Math.max(1, k * 0.6)).fill(0xe5484d).stroke({ width: 2 * Math.max(1, k * 0.6), color: COLORS.bg })
    }
    // Wider than the playtest outline, so both stay visible on the same node.
    if (s.gameNode) outline(s.gameNode, COLORS.game, 8)
    if (s.playNode) outline(s.playNode, COLORS.play, 4)
    const vr = this.visibleRect(0.05)
    for (const id of s.selected) {
      const p = this.byId.get(id)
      if (p && p.x <= vr.x1 && p.x + p.geom.w >= vr.x0 && p.y <= vr.y1 && p.y + p.geom.h >= vr.y0) outline(id, s.dragging.length ? COLORS.accent : 0xffffff, 2.5)
    }
    if (s.box) {
      const { x0, y0, x1, y1 } = s.box
      o.rect(Math.min(x0, x1), Math.min(y0, y1), Math.abs(x1 - x0), Math.abs(y1 - y0)).fill({ color: COLORS.accent, alpha: 0.08 }).stroke({ width: 1.5 * k, color: COLORS.accent })
    }
    if (s.hoverStub) {
      const from = this.byId.get(s.hoverStub.from)
      const to = this.byId.get(s.hoverStub.to)
      if (from && to) {
        const sx = s.hoverStub.x + s.hoverStub.w / 2
        const sy = s.hoverStub.y + s.hoverStub.h
        const ex = to.x + to.geom.w / 2
        const ey = to.y
        o.moveTo(sx, sy).bezierCurveTo(sx, sy + 200, ex, ey - 200, ex, ey).stroke({ width: 1.5 * k, color: COLORS.stub, alpha: 0.8 })
        outline(s.hoverStub.to, COLORS.stub, 2)
      }
    }
  }

  /** All placed nodes, for the minimap. */
  get allPlaced() {
    return this.placed
  }
}

function fillOf(n: DNode): number {
  switch (n.type) {
    case 'block':
      return COLORS.node
    case 'function':
      return COLORS.nodeFunction
    case 'event':
    case 'waitSignal':
      return COLORS.nodeEvent
    case 'end':
    case 'return':
      return COLORS.nodeEnd
    default:
      return COLORS.nodeLogic
  }
}

function targetOf(n: DNode, port: string): string | null {
  switch (n.type) {
    case 'block':
      if (port === 'next') return n.next
      if (port.startsWith('c:')) {
        const t = n.choices.find((c) => c.id === port.slice(2))?.to ?? null
        return t === '@back' ? null : t
      }
      return null
    case 'set':
    case 'function':
    case 'event':
      return port === 'next' ? n.next : null
    case 'condition':
      return port === 'else' ? n.else : n.branches[Number(port.slice(2))]?.to ?? null
    case 'switch':
      return port === 'default' ? n.default : n.cases[Number(port.slice(5))]?.to ?? null
    case 'call':
      return port === 'target' ? n.target : port === 'next' ? n.next : null
    case 'random':
      return n.branches[Number(port.slice(2))]?.to ?? null
    case 'waitSignal':
      return port === 'next' ? n.next : port === 'timeout' ? n.timeoutNext : null
    default:
      return null
  }
}

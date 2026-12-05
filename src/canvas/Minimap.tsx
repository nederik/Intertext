import { useEffect, useRef } from 'react'
import { rendererRef } from './CanvasView'
import { useStore } from '../model/store'
import { COLORS } from '../model/geometry'
import { cssColor } from '../model/ops'
import type { Camera } from './renderer'

const W = 220
const H = 150

/** Overview of the whole story; click or drag to move the camera. */
export function Minimap({ camera }: { camera: Camera | null }) {
  const base = useRef<HTMLCanvasElement | null>(null)
  const view = useRef<HTMLCanvasElement>(null)
  const layout = useStore((s) => s.layout)
  const fit = useRef({ s: 1, ox: 0, oy: 0, bx: 0, by: 0 })

  const drawnFor = useRef<unknown>(null)

  // Static image of all nodes, redrawn when the layout changes (or once the renderer is ready).
  useEffect(() => {
    const r = rendererRef.current
    // Keyed on the renderer's data (child effects run before the canvas receives a new layout).
    if (!r) return
    // An empty project has no layout at all: still clear the previous project's map.
    const key = layout && r.allPlaced.length ? r.allPlaced : 'empty'
    if (drawnFor.current === key) return
    drawnFor.current = key
    const c = base.current ?? document.createElement('canvas')
    base.current = c
    c.width = W * 2
    c.height = H * 2
    const g = c.getContext('2d')!
    g.scale(2, 2)
    g.clearRect(0, 0, W, H)
    if (key === 'empty') return
    const b = r.bounds
    const s = Math.min((W - 8) / b.w, (H - 8) / b.h)
    const ox = (W - b.w * s) / 2
    const oy = (H - b.h * s) / 2
    fit.current = { s, ox, oy, bx: b.x, by: b.y }
    for (const p of r.allPlaced) {
      g.fillStyle = cssColor(p.node.type === 'block' ? p.geom.headerColor : COLORS.edge)
      g.fillRect(ox + (p.x - b.x) * s, oy + (p.y - b.y) * s, Math.max(1, p.geom.w * s), Math.max(1, p.geom.h * s))
    }
  }, [layout, camera])

  useEffect(() => {
    const r = rendererRef.current
    const c = view.current
    if (!r || !c || !camera) return
    const g = c.getContext('2d')!
    g.setTransform(2, 0, 0, 2, 0, 0)
    g.clearRect(0, 0, W, H)
    if (base.current) g.drawImage(base.current, 0, 0, W, H)
    if (drawnFor.current === 'empty') return // nothing to place the view frame against
    const { s, ox, oy, bx, by } = fit.current
    const { w, h } = r.size
    g.strokeStyle = '#98e28c'
    g.lineWidth = 1.5
    g.strokeRect(ox + (camera.x - bx) * s, oy + (camera.y - by) * s, (w / camera.s) * s, (h / camera.s) * s)
  }, [camera, layout])

  const move = (e: React.PointerEvent) => {
    const r = rendererRef.current
    if (!r) return
    const rect = view.current!.getBoundingClientRect()
    const { s, ox, oy, bx, by } = fit.current
    const wx = bx + (e.clientX - rect.left - ox) / s
    const wy = by + (e.clientY - rect.top - oy) / s
    const { w, h } = r.size
    r.setCamera({ ...r.camera, x: wx - w / 2 / r.camera.s, y: wy - h / 2 / r.camera.s })
  }

  return (
    <canvas
      ref={view}
      className="minimap"
      width={W * 2}
      height={H * 2}
      style={{ width: W, height: H }}
      onPointerDown={(e) => {
        ;(e.target as Element).setPointerCapture(e.pointerId)
        move(e)
      }}
      onPointerMove={(e) => e.buttons === 1 && move(e)}
    />
  )
}

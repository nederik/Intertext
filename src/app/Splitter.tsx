import { useEffect, useRef, useState } from 'react'

export interface PanelSizes {
  left: number
  right: number
  bottom: number
}

const KEY = 'intertext.panelSizes'
const DEFAULTS: PanelSizes = { left: 300, right: 400, bottom: 320 }

const LIMITS = {
  left: (v: number) => Math.round(Math.min(Math.max(v, 220), Math.min(700, window.innerWidth * 0.4))),
  right: (v: number) => Math.round(Math.min(Math.max(v, 280), Math.min(800, window.innerWidth * 0.45))),
  bottom: (v: number) => Math.round(Math.min(Math.max(v, 140), window.innerHeight * 0.7)),
}

/** Panel sizes, remembered between sessions (a per-machine convenience). */
export function usePanelSizes() {
  const [sizes, setSizes] = useState<PanelSizes>(() => {
    try {
      return { ...DEFAULTS, ...JSON.parse(localStorage.getItem(KEY) ?? '{}') }
    } catch {
      return DEFAULTS
    }
  })
  useEffect(() => {
    try {
      localStorage.setItem(KEY, JSON.stringify(sizes))
    } catch {
      /* storage unavailable */
    }
  }, [sizes])
  return [sizes, setSizes] as const
}

/** Drag handle on a panel edge. Double-click resets to the default size. */
export function Splitter({ side, value, onChange }: { side: keyof PanelSizes; value: number; onChange: (v: number) => void }) {
  const start = useRef<{ pos: number; value: number } | null>(null)
  const [active, setActive] = useState(false)
  const vertical = side !== 'bottom'

  return (
    <div
      className={`splitter splitter-${side} ${active ? 'active' : ''}`}
      title="Drag to resize · double-click to reset"
      onPointerDown={(e) => {
        ;(e.target as Element).setPointerCapture(e.pointerId)
        start.current = { pos: vertical ? e.clientX : e.clientY, value }
        setActive(true)
      }}
      onPointerMove={(e) => {
        if (!start.current) return
        const delta = (vertical ? e.clientX : e.clientY) - start.current.pos
        // Left grows to the right; right and bottom grow towards the canvas.
        const next = side === 'left' ? start.current.value + delta : start.current.value - delta
        onChange(LIMITS[side](next))
      }}
      onPointerUp={() => {
        start.current = null
        setActive(false)
      }}
      onDoubleClick={() => onChange(DEFAULTS[side])}
    />
  )
}

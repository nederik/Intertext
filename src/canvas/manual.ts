// Manual placement on top of the automatic layout.
//
// Each node may carry `ui: { dx, dy }`, a nudge relative to its automatic position. The story must
// still read top-down, so a node is always kept at least MIN_GAP below every node that leads into it
// (drawn edges only; jump stubs don't count). Pushing a parent down pushes its children with it.

import { getPort } from '../model/ops'
import type { DNode, LayoutOutput, Project } from '../model/types'

export const MIN_GAP = 40

export interface Links {
  parents: Map<string, string[]>
  children: Map<string, string[]>
}

/** Parent/child relations of the edges the layout actually draws. */
export function drawnLinks(p: Project, layout: LayoutOutput): Links {
  const byId = new Map(p.nodes.map((n) => [n.id, n]))
  const parents = new Map<string, string[]>()
  const children = new Map<string, string[]>()
  for (const e of layout.edges) {
    const sep = e.id.indexOf(':')
    const from = e.id.slice(0, sep)
    const node = byId.get(from)
    if (!node) continue
    const to = getPort(node, e.id.slice(sep + 1))
    if (!to || !byId.has(to)) continue
    ;(parents.get(to) ?? parents.set(to, []).get(to)!).push(from)
    ;(children.get(from) ?? children.set(from, []).get(from)!).push(to)
  }
  return { parents, children }
}

/** Layout with manual nudges applied and the top-down rule enforced. */
export function applyManual(p: Project, layout: LayoutOutput, sizeOf: (n: DNode) => { w: number; h: number }): LayoutOutput {
  const nudged = p.nodes.filter((n) => n.ui && (n.ui.dx || n.ui.dy))
  if (!nudged.length) return layout
  const { parents } = drawnLinks(p, layout)
  const byId = new Map(p.nodes.map((n) => [n.id, n]))
  const order = Object.keys(layout.positions).sort((a, b) => layout.positions[a][1] - layout.positions[b][1])
  const positions: Record<string, [number, number]> = {}
  const moved = new Set<string>()
  for (const id of order) {
    const n = byId.get(id)
    const [ax, ay] = layout.positions[id]
    let x = ax + (n?.ui?.dx ?? 0)
    let y = ay + (n?.ui?.dy ?? 0)
    for (const parent of parents.get(id) ?? []) {
      const pp = positions[parent]
      const pn = byId.get(parent)
      if (pp && pn) y = Math.max(y, pp[1] + sizeOf(pn).h + MIN_GAP)
    }
    if (x !== ax || y !== ay) moved.add(id)
    positions[id] = [x, y]
  }
  // Routed bends belong to the automatic positions; moved edges are drawn as direct curves.
  const edges = layout.edges.map((e) => {
    const from = e.id.slice(0, e.id.indexOf(':'))
    const node = byId.get(from)
    const to = node ? getPort(node, e.id.slice(e.id.indexOf(':') + 1)) : null
    return moved.has(from) || (to && moved.has(to)) ? { ...e, points: [] } : e
  })
  return { ...layout, positions, edges }
}

/**
 * How far nodes dragged together may move up (`min`, ≤ 0) and down (`max`, ≥ 0): every one of them stays
 * below its parents and above its children. Links inside the group don't limit it, as it moves as one.
 */
export function verticalMoveRange(group: { id: string; y: number; h: number }[], links: Links, rectOf: (id: string) => { y: number; h: number } | null) {
  const inside = new Set(group.map((n) => n.id))
  let min = -Infinity
  let max = Infinity
  for (const n of group) {
    for (const parent of links.parents.get(n.id) ?? []) {
      const r = inside.has(parent) ? null : rectOf(parent)
      if (r) min = Math.max(min, r.y + r.h + MIN_GAP - n.y)
    }
    for (const child of links.children.get(n.id) ?? []) {
      const r = inside.has(child) ? null : rectOf(child)
      if (r) max = Math.min(max, r.y - MIN_GAP - n.h - n.y)
    }
  }
  return { min: Math.min(min, 0), max: Math.max(max, 0) }
}

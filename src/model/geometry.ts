// Node geometry: size and content rows. Single source for layout sizes and canvas drawing.

import { exprText, nodeLabel, plainText, portsOf, randomChances, TYPE_LABEL, charColor, type Port } from './ops'
import type { DNode, Project } from './types'

export const FONT_FAMILY = 'Segoe UI, system-ui, sans-serif'
export const BLOCK_W = 340
export const LOGIC_W = 240
export const PAD = 12
export const HEADER_H = 30
export const LINE_H = 18
export const SPEAKER_H = 17
export const TAG_H = 20
export const CHOICE_H = 24
export const PORT_ZONE = 16
export const FONT_SIZE = 13
/** Writer's note box, drawn to the right of its node; the layout keeps NOTE_ROOM free there. */
export const NOTE_GAP = 14
export const NOTE_W = 200
export const NOTE_ROOM = NOTE_GAP + NOTE_W + 16
export const noteHeight = (note: string) => 24 + Math.ceil(note.length / 30) * 16
const MAX_TEXT_LINES = 14

export type RowKind = 'speaker' | 'text' | 'tags' | 'divider' | 'choice' | 'include' | 'logic' | 'muted'

export interface Row {
  kind: RowKind
  y: number
  text: string
  color?: number
  /** choice index for choice rows */
  index?: number
}

export interface PortGeom extends Port {
  x: number
}

export interface NodeGeom {
  w: number
  h: number
  title: string
  subtitle: string
  headerColor: number
  rows: Row[]
  ports: PortGeom[]
}

// ---- text measurement ----

let ctx: CanvasRenderingContext2D | null = null
const widthCache = new Map<string, number>()

export function measure(s: string): number {
  let w = widthCache.get(s)
  if (w !== undefined) return w
  if (!ctx) {
    ctx = document.createElement('canvas').getContext('2d')!
    ctx.font = `${FONT_SIZE}px ${FONT_FAMILY}`
  }
  w = ctx.measureText(s).width
  if (widthCache.size > 50000) widthCache.clear()
  widthCache.set(s, w)
  return w
}

export function wrap(textIn: string, maxW: number, maxLines = MAX_TEXT_LINES): string[] {
  const lines: string[] = []
  for (const para of textIn.split('\n')) {
    const words = para.split(/(\s+)/).filter((w) => w.length > 0)
    let cur = ''
    for (const w of words) {
      const cand = cur + w
      if (measure(cand) <= maxW || cur.trim() === '') {
        if (measure(cand) > maxW && cur.trim() === '') {
          // single very long word: hard-break
          let chunk = ''
          for (const ch of cand) {
            if (measure(chunk + ch) > maxW) {
              lines.push(chunk)
              chunk = ''
            }
            chunk += ch
          }
          cur = chunk
        } else cur = cand
      } else {
        lines.push(cur.trimEnd())
        cur = w.trimStart()
      }
    }
    lines.push(cur.trimEnd())
  }
  if (lines.length > maxLines) {
    const cut = lines.slice(0, maxLines)
    cut[maxLines - 1] = ellipsize(cut[maxLines - 1] + ' …', maxW)
    return cut
  }
  return lines
}

export function ellipsize(s: string, maxW: number): string {
  if (measure(s) <= maxW) return s
  let lo = 0
  let hi = s.length
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1
    if (measure(s.slice(0, mid) + '…') <= maxW) lo = mid
    else hi = mid - 1
  }
  return s.slice(0, lo) + '…'
}

// ---- colors ----

export const COLORS = {
  bg: 0x26282b,
  panel: 0x2f3236,
  node: 0x34373c,
  nodeLogic: 0x2c3a33,
  nodeFunction: 0x343046,
  nodeEnd: 0x3d2f31,
  nodeEvent: 0x3d3529,
  border: 0x4a4e54,
  text: 0xdfe2e5,
  muted: 0x9aa0a6,
  accent: 0x98e28c,
  accentDim: 0x5f9b57,
  edge: 0x6c7279,
  call: 0x8fb8e8,
  stub: 0xc5ccd3,
  error: 0xf07a6e,
  warning: 0xe8c46a,
  play: 0x98e28c,
  game: 0xffb020,
  note: 0xe9df9a,
}

function headerColorOf(n: DNode, p: Project): number {
  if (n.character) return charColor(p.characters.find((c) => c.id === n.character), COLORS.accent)
  switch (n.type) {
    case 'block':
      return COLORS.accentDim
    case 'function':
      return 0x9b8fd6
    case 'event':
      return 0xe0a95e
    case 'waitSignal':
      return 0x8fb8e8
    case 'random':
      return 0xc79be0
    case 'end':
    case 'return':
      return 0xc48b84
    default:
      return 0x6fae8f
  }
}

export function speakerName(p: Project, id: string): string {
  return p.characters.find((c) => c.id === id)?.displayName ?? id
}

/** Geometry of a node at full detail (zoom level 4). */
export function nodeGeom(n: DNode, p: Project): NodeGeom {
  const isBlock = n.type === 'block'
  const w = isBlock ? BLOCK_W : LOGIC_W
  const inner = w - PAD * 2
  const rows: Row[] = []
  let y = HEADER_H + 8
  const push = (kind: RowKind, text: string, h: number, extra: Partial<Row> = {}) => {
    rows.push({ kind, y, text, ...extra })
    y += h
  }
  const nameOf = (id: string) => {
    const t = p.nodes.find((x) => x.id === id)
    return t ? nodeLabel(t) : id
  }

  let subtitle: string = TYPE_LABEL[n.type]
  if (n.type === 'block' && n.trigger) subtitle = `⚡ ${n.trigger} · ${subtitle}`
  if (n.character) subtitle = `Conversation · ${speakerName(p, n.character)}`
  if (p.start === n.id) subtitle = `▶ Start · ${subtitle}`

  switch (n.type) {
    case 'block': {
      if (n.params.length) push('muted', `params: ${n.params.map((x) => (x.ref ? 'ref ' : '') + x.name).join(', ')}`, LINE_H)
      for (const l of n.lines) {
        if (l.speaker.kind === 'char') {
          const c = p.characters.find((c) => c.id === (l.speaker as { id: string }).id)
          push('speaker', (c?.displayName ?? l.speaker.id).toUpperCase(), SPEAKER_H, { color: charColor(c, COLORS.accent) })
        } else if (l.speaker.kind === 'var') {
          push('speaker', `{${l.speaker.name}}`, SPEAKER_H, { color: COLORS.muted })
        }
        const body = plainText(l.text) || (l.speaker.kind === 'none' ? '(empty line)' : '…')
        for (const t of wrap(body + (l.glue ? ' ⌁' : ''), inner)) push('text', t, LINE_H, { color: l.speaker.kind === 'none' ? 0xc4c9ce : COLORS.text })
        if (l.tags.length) push('tags', l.tags.map((t) => `#${t.key}:${t.value}`).join('  '), TAG_H)
        y += 4
      }
      if (n.includes.length) push('include', `⇶ includes ${n.includes.map(nameOf).join(', ')}`, LINE_H)
      if (n.choices.length) {
        push('divider', '', 8)
        n.choices.forEach((c, i) => {
          const flags = [c.sticky ? '+' : '', c.cond ? '?' : '', c.fallback ? '↯' : ''].join('')
          const label = c.fallback ? '(fallback)' : plainText(c.shown) || '(no text)'
          push('choice', ellipsize(`${i + 1}${flags ? ' ' + flags : ''}  ${label}`, inner), CHOICE_H, { index: i })
        })
      }
      break
    }
    case 'set':
      for (const o of n.ops) push('logic', ellipsize(`${o.target || '?'} ${o.op} ${exprText(o.value, nameOf)}`, inner), LINE_H)
      if (!n.ops.length) push('muted', '(nothing yet)', LINE_H)
      break
    case 'condition':
      n.branches.forEach((b, i) => push('logic', ellipsize(`${i + 1}. if ${exprText(b.cond, nameOf)}`, inner), LINE_H))
      push('muted', 'else', LINE_H)
      break
    case 'switch':
      push('logic', ellipsize(`switch ${exprText(n.value, nameOf)}`, inner), LINE_H)
      n.cases.forEach((c, i) => push('muted', ellipsize(`${i + 1}. = ${exprText(c.match, nameOf)}`, inner), LINE_H))
      break
    case 'call':
      push('logic', ellipsize(`call ${n.target ? nameOf(n.target) : '?'}(${n.args.map((a) => exprText(a, nameOf)).join(', ')})`, inner), LINE_H)
      break
    case 'return':
      push('logic', n.value ? ellipsize(`return ${exprText(n.value, nameOf)}`, inner) : '↩ back to caller', LINE_H)
      break
    case 'jumpVar':
      push('logic', `jump to {${n.var || '?'}}`, LINE_H)
      break
    case 'end':
      push('logic', '■ end of dialogue', LINE_H)
      break
    case 'function':
      push('logic', ellipsize(`${n.name}(${n.params.map((x) => (x.ref ? 'ref ' : '') + x.name).join(', ')})`, inner), LINE_H)
      break
    case 'event':
      for (const c of n.commands) {
        if (!c.name) {
          push('muted', '▶ (choose a game event)', LINE_H)
          continue
        }
        // Files show by name only: res://assets/audio/ambience/rain.ogg → rain.ogg
        const args = c.args.map((a) => ('lit' in a && 'str' in a.lit && a.lit.str.startsWith('res://') ? a.lit.str.split('/').pop() ?? '' : exprText(a, nameOf)))
        push('logic', ellipsize(`${c.wait ? '⏸' : '▶'} ${c.name || '?'}  ${args.join(', ')}`, inner), LINE_H, { color: 0xf0c890 })
      }
      if (!n.commands.length) push('muted', '(no commands yet)', LINE_H)
      break
    case 'random': {
      const chances = randomChances(n)
      n.branches.forEach((b, i) => {
        const pct = chances ? `${Math.round(chances[i])}%` : `weight ${exprText(b.weight, nameOf)}`
        push('logic', ellipsize(`${i + 1}. ${pct}${b.to ? ' → ' + nameOf(b.to) : ''}`, inner), LINE_H)
      })
      if (!n.branches.length) push('muted', '(no branches yet)', LINE_H)
      if (n.noRepeat) push('muted', "doesn't repeat the last pick", LINE_H)
      break
    }
    case 'waitSignal':
      push('logic', n.signal ? `⏳ wait for ${n.signal}` : '⏳ (choose a signal)', LINE_H, { color: 0xb8d0f0 })
      if (n.timeout != null) push('muted', `timeout after ${n.timeout} s`, LINE_H)
      break
  }

  const ports = portsOf(n)
  const h = y + 6 + (ports.length ? PORT_ZONE : 0)
  const portGeoms: PortGeom[] = ports.map((pt, i) => ({ ...pt, x: (w * (i + 0.5)) / ports.length }))
  return { w, h, title: nodeLabel(n), subtitle, headerColor: headerColorOf(n, p), rows, ports: portGeoms }
}

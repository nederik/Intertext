// Display helpers over the project graph (ports, text, labels, colors). The editing rules and the
// questions about the story (scenes, regions, variable use) are in Rust: see core.ts.

import { coreRegions, sceneIds } from './core'
import type { BlockNode, DNode, EventCommand, Expr, GameEvent, GameEventParam, NodeType, Project, Token, Value } from './types'

// ---------------- names ----------------

export function nodeLabel(n: DNode): string {
  return n.title?.trim() || n.name || n.id
}

/** For searching: ignores case and accents. */
export const fold = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()

export const TYPE_LABEL: Record<NodeType, string> = {
  block: 'Dialogue',
  set: 'Set',
  condition: 'Condition',
  switch: 'Switch',
  call: 'Call & return',
  return: 'Return',
  jumpVar: 'Jump to variable',
  end: 'End',
  function: 'Function',
  event: 'Game event',
  random: 'Random',
  waitSignal: 'Wait for signal',
}

// ---------------- text ----------------

export const text = (v: string): Token[] => (v ? [{ t: 'text', v }] : [])

export function plainText(tokens: Token[] | undefined): string {
  if (!tokens) return ''
  return tokens
    .map((t) => {
      switch (t.t) {
        case 'text':
          return t.v
        case 'expr':
          return `{${exprText(t.e)}}`
        case 'cond':
          return `{${exprText(t.c)} ? ${plainText(t.then)} : ${plainText(t.else)}}`
        case 'vary':
          return `{${t.items.map(plainText).join(' | ')}}`
      }
    })
    .join('')
}

export function valueText(v: Value): string {
  if ('int' in v) return String(v.int)
  if ('float' in v) return Number.isInteger(v.float) ? v.float.toFixed(1) : String(v.float)
  if ('bool' in v) return v.bool ? 'true' : 'false'
  if ('str' in v) return JSON.stringify(v.str)
  if ('node' in v) return v.node ? `→${v.node}` : '→none'
  if ('list' in v) return `(${v.list.map((i) => i.split('.').slice(1).join('.') || i).join(', ')})`
  return '?'
}

const OP_TEXT: Record<string, string> = { and: 'and', or: 'or', has: 'has', hasnt: 'lacks' }

export function exprText(e: Expr | null | undefined, names?: (id: string) => string): string {
  if (!e) return '…'
  const nm = names ?? ((id: string) => id)
  if ('lit' in e) return valueText(e.lit)
  if ('var' in e) return e.var
  if ('un' in e) return e.un === 'not' ? `not ${exprText(e.a, names)}` : `-${exprText(e.a, names)}`
  if ('bin' in e) return `${exprText(e.a, names)} ${OP_TEXT[e.bin] ?? e.bin} ${exprText(e.b, names)}`
  if ('fn' in e) return `${e.fn}(${e.args.map((a) => exprText(a, names)).join(', ')})`
  if ('visits' in e) return `visits(${nm(e.visits)})`
  if ('turnsSince' in e) return `turnsSince(${nm(e.turnsSince)})`
  if ('turns' in e) return 'turns'
  if ('choiceCount' in e) return `picked(${nm(e.choiceCount.node)}/${e.choiceCount.choice})`
  if ('call' in e) return `${nm(e.call)}(${e.args.map((a) => exprText(a, names)).join(', ')})`
  if ('gcall' in e) return `${e.gcall}(${e.args.map((a) => exprText(a, names)).join(', ')})`
  if ('signalCount' in e) return `signalCount(${e.signalCount})`
  return '?'
}

// ---------------- ports & edges ----------------

export interface Port {
  /** Stable port key, e.g. `c:<choiceId>`, `next`, `b:0`, `else`, `target`. */
  key: string
  label: string
  to: string | null
  kind: 'flow' | 'call' | 'include'
}

/** Output ports drawn at the bottom of a node, left to right. */
export function portsOf(n: DNode): Port[] {
  switch (n.type) {
    case 'block': {
      const ports: Port[] = n.choices.map((c, i) => ({
        key: `c:${c.id}`,
        label: c.fallback ? 'fallback' : String(i + 1),
        to: c.to === '@back' ? null : c.to,
        kind: 'flow',
      }))
      if (n.choices.length === 0 && n.includes.length === 0) ports.push({ key: 'next', label: 'next', to: n.next, kind: 'flow' })
      return ports
    }
    case 'set':
    case 'function':
    case 'event':
      return [{ key: 'next', label: 'next', to: n.next, kind: 'flow' }]
    case 'condition':
      return [
        ...n.branches.map((b, i) => ({ key: `b:${i}`, label: `if ${i + 1}`, to: b.to, kind: 'flow' as const })),
        { key: 'else', label: 'else', to: n.else, kind: 'flow' },
      ]
    case 'switch':
      return [
        ...n.cases.map((c, i) => ({ key: `case:${i}`, label: `case ${i + 1}`, to: c.to, kind: 'flow' as const })),
        { key: 'default', label: 'default', to: n.default, kind: 'flow' },
      ]
    case 'call':
      return [
        { key: 'target', label: 'calls', to: n.target, kind: 'call' },
        { key: 'next', label: 'then', to: n.next, kind: 'flow' },
      ]
    case 'random':
      return n.branches.map((b, i) => ({ key: `r:${i}`, label: randomPortLabel(n, i), to: b.to, kind: 'flow' as const }))
    case 'waitSignal':
      return [
        { key: 'next', label: 'then', to: n.next, kind: 'flow' },
        ...(n.timeout != null || n.timeoutNext ? [{ key: 'timeout', label: 'timeout', to: n.timeoutNext, kind: 'flow' as const }] : []),
      ]
    default:
      return []
  }
}

/** Plain-number weight of a Random branch, or null when it is an expression. */
export function literalWeight(e: Expr): number | null {
  if (!('lit' in e)) return null
  if ('int' in e.lit) return Math.max(0, e.lit.int)
  if ('float' in e.lit) return Math.max(0, Math.trunc(e.lit.float))
  return 0
}

/** Each branch's chance in percent when every weight is a plain number (null otherwise). Ignores "don't repeat". */
export function randomChances(n: { branches: { weight: Expr }[] }): number[] | null {
  const w = n.branches.map((b) => literalWeight(b.weight))
  if (w.some((x) => x === null)) return null
  const total = (w as number[]).reduce((a, b) => a + b, 0)
  if (total <= 0) return w.map((_, i) => (i === 0 ? 100 : 0))
  return (w as number[]).map((x) => (x * 100) / total)
}

function randomPortLabel(n: { branches: { weight: Expr }[] }, i: number): string {
  const c = randomChances(n)
  return c ? `${Math.round(c[i])}%` : String(i + 1)
}

/** All outgoing references used for layout (ports + includes). */
export function edgesOf(n: DNode): { id: string; from: string; to: string; kind: 'flow' | 'call' | 'include'; port: string }[] {
  const out = portsOf(n)
    .filter((p) => p.to)
    .map((p) => ({ id: `${n.id}:${p.key}`, from: n.id, to: p.to as string, kind: p.kind, port: p.key }))
  if (n.type === 'block') {
    n.includes.forEach((inc, i) => out.push({ id: `${n.id}:inc:${i}`, from: n.id, to: inc, kind: 'include', port: `inc:${i}` }))
  }
  return out
}

export function getPort(n: DNode, key: string): string | null {
  return portsOf(n).find((p) => p.key === key)?.to ?? null
}

// ---------------- node factories ----------------

/** A command with no game event chosen yet. */
export function emptyCommand(): EventCommand {
  return { name: '', args: [], wait: false }
}

/** A command for game event `ev` with default arguments (first file / first enum value / zero). */
export function newCommand(ev: GameEvent): EventCommand {
  return { name: ev.name, args: ev.params.map(defaultArg), wait: ev.wait }
}

export function defaultArg(p: GameEventParam): Expr {
  if (p.kind === 'asset' || p.kind === 'enum') return { lit: { str: p.options[0] ?? '' } }
  switch (p.type) {
    case 'float':
      return { lit: { float: 0 } }
    case 'bool':
      return { lit: { bool: false } }
    case 'str':
      return { lit: { str: '' } }
    default:
      return { lit: { int: 0 } }
  }
}

/** Node types that can be duplicated (functions would lose their body; start/end markers make no sense twice). */
export const DUPLICABLE: NodeType[] = ['block', 'set', 'condition', 'switch', 'call', 'event', 'jumpVar', 'random', 'waitSignal']

// ---------------- what makes sense where ----------------
// Controls that could never do anything on a node are not shown.

/** Node types a story function's body may use. */
export const BODY_TYPES: NodeType[] = ['set', 'condition', 'switch', 'return']

/** A story function or a node of its body: computed inside expressions, never played as a scene. */
export function inFunction(p: Project, id: string): boolean {
  return coreRegions(p).some((r) => r.kind === 'function' && r.nodes.includes(id))
}

/** Whether playing or starting the story at this node would show anything. */
export function canPlayFrom(p: Project, n: DNode): boolean {
  return n.type !== 'end' && n.type !== 'return' && !inFunction(p, n.id)
}

/** A Return's value is only read when a story function returns; conversations ignore it. */
export function canReturnValue(p: Project, id: string): boolean {
  const regions = coreRegions(p).filter((r) => r.nodes.includes(id))
  // Not connected to anything yet: it may become part of a function.
  return !regions.length || regions.some((r) => r.kind === 'function')
}

export function findNode(p: Project, id: string | null | undefined): DNode | undefined {
  if (!id) return undefined
  return p.nodes.find((n) => n.id === id)
}

/** Calls `cb` for every expression (recursively) in a node. */
export function forEachExpr(n: DNode, cb: (e: Expr) => void) {
  const ex = (e: Expr | null | undefined) => {
    if (!e) return
    cb(e)
    if ('a' in e) ex(e.a)
    if ('b' in e) ex(e.b)
    if ('args' in e) e.args.forEach(ex)
  }
  const toks = (ts: Token[] | undefined) => {
    for (const t of ts ?? []) {
      if (t.t === 'expr') ex(t.e)
      else if (t.t === 'cond') {
        ex(t.c)
        toks(t.then)
        toks(t.else)
      } else if (t.t === 'vary') t.items.forEach(toks)
    }
  }
  switch (n.type) {
    case 'block':
      n.lines.forEach((l) => toks(l.text))
      n.choices.forEach((c) => {
        toks(c.shown)
        toks(c.after)
        ex(c.cond)
      })
      break
    case 'set':
      n.ops.forEach((o) => ex(o.value))
      break
    case 'condition':
      n.branches.forEach((b) => ex(b.cond))
      break
    case 'random':
      n.branches.forEach((b) => ex(b.weight))
      break
    case 'switch':
      ex(n.value)
      n.cases.forEach((c) => ex(c.match))
      break
    case 'call':
      n.args.forEach(ex)
      break
    case 'return':
      ex(n.value)
      break
    case 'event':
      n.commands.forEach((c) => c.args.forEach(ex))
      break
  }
}

export function isBlock(n: DNode | undefined): n is BlockNode {
  return n?.type === 'block'
}

export function charColor(c: { color: [number, number, number, number] } | undefined, fallback = 0x9aa0a6): number {
  if (!c) return fallback
  const [r, g, b] = c.color
  return (Math.round(r * 255) << 16) | (Math.round(g * 255) << 8) | Math.round(b * 255)
}

export function cssColor(n: number): string {
  return '#' + n.toString(16).padStart(6, '0')
}

// ---------------- story regions ----------------

/**
 * Dialogue scenes: every dialogue block nothing leads into (so the game starts it by name), plus the
 * start node, start first. Character conversation entries are not scenes.
 */
export function dialogueScenes(p: Project): DNode[] {
  return sceneIds(p).flatMap((id) => findNode(p, id) ?? [])
}

export interface StoryRegion {
  /** the scene / conversation entry / function node */
  root: string
  kind: 'scene' | 'conversation' | 'function'
  label: string
  color: number
  nodes: string[]
}

/**
 * What each part of the canvas belongs to: every scene, character conversation and story function with
 * the nodes reached from it (arrows and node values), not entering another region's root. A node reached
 * from several places belongs to the first region that reaches it (start scene first).
 */
export function storyRegions(p: Project): StoryRegion[] {
  return coreRegions(p).flatMap(({ root, kind, nodes }) => {
    const node = findNode(p, root)
    if (!node) return []
    const character = node.character ? p.characters.find((c) => c.id === node.character) : undefined
    return [{
      root,
      kind,
      label: kind === 'scene' ? `${root === p.start ? '▶ ' : ''}${nodeLabel(node)}` : kind === 'conversation' ? `Conversation · ${character?.displayName ?? node.character}` : `ƒ ${nodeLabel(node)}`,
      color: kind === 'scene' ? 0x98e28c : kind === 'conversation' ? charColor(character, 0x8fb8e8) : 0x9b8fd6,
      nodes,
    }]
  })
}

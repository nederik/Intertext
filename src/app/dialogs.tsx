import { useEffect, useRef, useState } from 'react'
import { create } from 'zustand'

type Dialog =
  | { kind: 'confirm'; message: string; ok: string; resolve: (v: boolean) => void }
  | { kind: 'choice'; message: string; options: string[]; resolve: (v: number) => void }
  | { kind: 'prompt'; message: string; value: string; resolve: (v: string | null) => void }

const useDialogs = create<{ current: Dialog | null }>(() => ({ current: null }))

export function confirmDialog(message: string, ok = 'OK'): Promise<boolean> {
  return new Promise((resolve) => useDialogs.setState({ current: { kind: 'confirm', message, ok, resolve } }))
}

/** Buttons left to right; resolves with the chosen index, or -1 (Escape / click outside). */
export function choiceDialog(message: string, options: string[]): Promise<number> {
  return new Promise((resolve) => useDialogs.setState({ current: { kind: 'choice', message, options, resolve } }))
}

export function promptDialog(message: string, value = ''): Promise<string | null> {
  return new Promise((resolve) => useDialogs.setState({ current: { kind: 'prompt', message, value, resolve } }))
}

export function DialogHost() {
  const d = useDialogs((s) => s.current)
  const [value, setValue] = useState('')
  const input = useRef<HTMLInputElement>(null)
  useEffect(() => {
    if (d?.kind === 'prompt') {
      setValue(d.value)
      setTimeout(() => input.current?.select(), 0)
    }
  }, [d])
  // Confirm dialogs: Enter accepts, Escape cancels (the button itself is not focused, so no ring shows).
  useEffect(() => {
    if (d?.kind !== 'confirm' && d?.kind !== 'choice') return
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Enter' && e.key !== 'Escape') return
      e.preventDefault()
      useDialogs.setState({ current: null })
      if (d.kind === 'confirm') d.resolve(e.key === 'Enter')
      else d.resolve(e.key === 'Enter' ? 0 : -1)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [d])
  if (!d) return null
  const close = (v: boolean) => {
    useDialogs.setState({ current: null })
    if (d.kind === 'confirm') d.resolve(v)
    else if (d.kind === 'choice') d.resolve(v ? 0 : -1)
    else d.resolve(v ? value.trim() || null : null)
  }
  return (
    <div className="modal-back" onPointerDown={() => close(false)}>
      <div className="modal" onPointerDown={(e) => e.stopPropagation()}>
        <p>{d.message}</p>
        {d.kind === 'prompt' && (
          <input
            ref={input}
            autoFocus
            value={value}
            onChange={(e) => setValue(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') close(true)
              if (e.key === 'Escape') close(false)
            }}
          />
        )}
        {d.kind === 'choice' ? (
          <div className="modal-actions">
            {d.options.map((o, i) => (
              <button
                key={o}
                onClick={() => {
                  useDialogs.setState({ current: null })
                  d.resolve(i)
                }}
              >
                {o}
              </button>
            ))}
          </div>
        ) : (
          <div className="modal-actions">
            <button onClick={() => close(false)}>Cancel</button>
            <button onClick={() => close(true)}>{d.kind === 'confirm' ? d.ok : 'OK'}</button>
          </div>
        )}
      </div>
    </div>
  )
}

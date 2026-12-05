import { useEffect, useState } from 'react'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { inTauri } from '../model/api'

/** Minimize / maximize / close for the frameless window (the top bar replaces the OS title bar). */
export function WindowControls() {
  const [maximized, setMaximized] = useState(true)

  useEffect(() => {
    if (!inTauri) return
    const w = getCurrentWindow()
    const sync = () => w.isMaximized().then(setMaximized)
    sync()
    const un = w.onResized(sync)
    return () => {
      un.then((f) => f())
    }
  }, [])

  // With fractional display scaling the page is laid out a fraction of a pixel narrower than the
  // window, so the very last pixel column/row (the screen corner when maximized) belongs to no
  // element and clicks there hit <html>. Send such clicks to the window button under them.
  useEffect(() => {
    if (!inTauri) return
    const onClick = (e: MouseEvent) => {
      if (e.target !== document.documentElement && e.target !== document.body) return
      const x = Math.min(Math.max(e.clientX, 0), window.innerWidth - 1)
      const y = Math.min(Math.max(e.clientY, 0), window.innerHeight - 1)
      const btn = document.elementFromPoint(x, y)?.closest('.win-controls button') as HTMLButtonElement | null
      btn?.click()
    }
    document.addEventListener('click', onClick)
    return () => document.removeEventListener('click', onClick)
  }, [])

  if (!inTauri) return null
  const w = getCurrentWindow()
  return (
    <div className="win-controls">
      <button title="Minimize" onClick={() => w.minimize()}>
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
          <path d="M0 5h10" stroke="currentColor" strokeWidth="1" />
        </svg>
      </button>
      <button title={maximized ? 'Restore' : 'Maximize'} onClick={() => w.toggleMaximize()}>
        {maximized ? (
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
            <path d="M2.5 0.5h7v7M0.5 2.5h7v7h-7z" fill="none" stroke="currentColor" strokeWidth="1" />
          </svg>
        ) : (
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
            <rect x="0.5" y="0.5" width="9" height="9" fill="none" stroke="currentColor" strokeWidth="1" />
          </svg>
        )}
      </button>
      <button className="win-close" title="Close" onClick={() => w.close()}>
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
          <path d="M0 0l10 10M10 0L0 10" stroke="currentColor" strokeWidth="1" />
        </svg>
      </button>
    </div>
  )
}

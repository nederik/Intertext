import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { App } from './app/App'
import { installWindowDrag } from './app/windowDrag'
import { api, inTauri } from './model/api'
import { isDirty, useStore } from './model/store'
import { initCore } from './model/core'
import './app/theme.css'

if (inTauri) installWindowDrag(getCurrentWindow())

// The webview's own page menu (back, reload, print…) has no place in the app. Text fields keep theirs,
// for cut, copy and paste.
const TEXT_FIELDS = 'textarea, input:not([type=checkbox]):not([type=color]), [contenteditable=true]'
document.addEventListener('contextmenu', (e) => {
  if (!(e.target instanceof Element && e.target.closest(TEXT_FIELDS))) e.preventDefault()
})

// The editing rules (Rust, as WebAssembly) are needed from the first render on.
await initCore()

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)

/** Shown inside the Godot editor's Intertext tab (the addon places the window there): no own window buttons. */
function trackEmbedding() {
  if (!inTauri) return
  const w = getCurrentWindow()
  void w.listen<boolean>('embedded', (e) => document.documentElement.classList.toggle('embedded', e.payload))
  // Let go by the addon: close if the editor is quitting and nothing is unsaved, else become a normal window.
  void w.listen<boolean>('released', async (e) => {
    if (e.payload && !isDirty(useStore.getState())) {
      await w.destroy()
      return
    }
    await w.maximize().catch(() => {})
    await w.show().catch(() => {})
    await w.setFocus().catch(() => {})
  })
}
trackEmbedding()

/** The window starts hidden: maximize it to the work area, then show it and fade the UI in. Started for the
 * Godot addon's tab, it stays hidden until the addon places it. */
async function reveal() {
  if (inTauri && !(await api.startupEmbedded().catch(() => false))) {
    const w = getCurrentWindow()
    try {
      await w.maximize()
      await w.show()
      await w.setFocus()
    } catch {
      await w.show().catch(() => {})
    }
  }
  requestAnimationFrame(() => document.documentElement.classList.add('shown'))
}
requestAnimationFrame(() => requestAnimationFrame(reveal))

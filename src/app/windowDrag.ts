/**
 * Moving the frameless window by its bar. Elements marked `data-window-drag` (only direct hits,
 * not their children) drag the window; a double-click maximizes or restores it.
 *
 * This replaces Tauri's `data-tauri-drag-region`, which starts the OS drag on mouse-down. On
 * Windows the window library (tao) posts that drag with a wrong cursor position, so a maximized
 * window took a plain click for a drag and restored itself. Here the drag starts only once the
 * pointer has really moved.
 */

export interface DraggableWindow {
  startDragging(): Promise<void>
  toggleMaximize(): Promise<void>
}

/** Pixels the pointer must travel with the button held before it counts as a drag. */
const THRESHOLD = 4

export function installWindowDrag(w: DraggableWindow, doc: Document = document): () => void {
  let cancel = () => {}

  const onDown = (e: MouseEvent) => {
    cancel()
    if (e.button !== 0 || !(e.target instanceof Element) || !e.target.hasAttribute('data-window-drag')) return
    // Inside the Godot editor's tab the window is part of the editor: it is not moved or maximized.
    if (doc.documentElement.classList.contains('embedded')) return
    // No text selection or caret from dragging the bar.
    e.preventDefault()
    if (e.detail === 2) {
      void w.toggleMaximize()
      return
    }
    if (e.detail !== 1) return

    const { clientX, clientY } = e
    const onMove = (m: MouseEvent) => {
      // The button was released somewhere that sent no mouseup.
      if (!(m.buttons & 1)) return cancel()
      if (Math.hypot(m.clientX - clientX, m.clientY - clientY) < THRESHOLD) return
      cancel()
      void w.startDragging()
    }
    const onUp = () => cancel()
    cancel = () => {
      doc.removeEventListener('mousemove', onMove)
      doc.removeEventListener('mouseup', onUp)
    }
    doc.addEventListener('mousemove', onMove)
    doc.addEventListener('mouseup', onUp)
  }

  doc.addEventListener('mousedown', onDown)
  return () => {
    cancel()
    doc.removeEventListener('mousedown', onDown)
  }
}

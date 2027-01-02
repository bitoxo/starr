import { useEffect } from 'react'

const TOASTS = '[data-sonner-toaster]'

const isIn = (target: EventTarget | null) => target instanceof Element && !!target.closest(TOASTS)

/**
 * Messages can be used while a dialog or a sheet is open, above all their Undo. Such a layer holds
 * the focus and takes a press beside it as the wish to close; it listens at the document, so it does
 * not hear of what happens in a message. React listens further in. That the page beside a layer lets
 * presses through is undone for messages in `index.css`.
 */
export function useToastsInReach() {
  useEffect(() => {
    const root = document.documentElement
    const keep = (e: Event) => {
      // Only the way in: the way out is heard, so that the layer takes the focus back.
      const into = e instanceof FocusEvent && e.type === 'focusout' ? e.relatedTarget : e.target
      if (isIn(into)) e.stopPropagation()
    }
    const events = ['pointerdown', 'focusin', 'focusout']
    for (const name of events) root.addEventListener(name, keep)
    return () => {
      for (const name of events) root.removeEventListener(name, keep)
    }
  }, [])
}

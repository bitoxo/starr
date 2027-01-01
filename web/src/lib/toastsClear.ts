import { useEffect, useRef } from 'react'
import { useSonner } from 'sonner'

/** Between the button and a message above it. */
const GAP = 12
/** A dialog's button goes with the dialog: then the one that opened it counts, and so on. */
const KEPT = 5

/** A dialog or menu that is on its way out. */
const LEAVING = ':is([role="dialog"], [role="alertdialog"], [role="menu"])[data-state="closed"]'

/**
 * The newest message does not lie over the button that was just pressed: where it would, it stands
 * above the button instead (`--over-pressed`, which `Toaster` takes into its lower edge).
 */
export function useToastsClearOfPressed() {
  const { toasts } = useSonner()
  const pressed = useRef<Element[]>([])
  const seen = useRef(new Set<string | number>())

  useEffect(() => {
    const press = (event: MouseEvent) => {
      const button =
        event.target instanceof Element &&
        event.target.closest('button, a, label, summary, [role^="menuitem"]')
      if (!button || button.closest('[data-sonner-toaster]')) return
      pressed.current = [button, ...pressed.current.filter((b) => b !== button)].slice(0, KEPT)
    }
    const measure = () => makeRoom(pressed.current)
    document.addEventListener('click', press, true)
    window.addEventListener('resize', measure)
    return () => {
      document.removeEventListener('click', press, true)
      window.removeEventListener('resize', measure)
      document.documentElement.style.removeProperty('--over-pressed')
    }
  }, [])

  useEffect(() => {
    const isNew = toasts.some(({ id }) => !seen.current.has(id))
    seen.current = new Set(toasts.map(({ id }) => id))
    if (!isNew) return
    // Once the message is in the page, before it has faded in.
    requestAnimationFrame(() => makeRoom(pressed.current))
  }, [toasts])
}

function makeRoom(pressed: Element[]) {
  const root = document.documentElement
  root.style.removeProperty('--over-pressed')
  const button = pressed.find((b) => b.isConnected && !b.closest(LEAVING))
  const list = document.querySelector<HTMLElement>('[data-sonner-toaster]')
  const toast = list?.querySelector<HTMLElement>('[data-sonner-toast][data-front="true"]')
  if (!button || !list || !toast) return
  const at = button.getBoundingClientRect()
  const { left, right } = list.getBoundingClientRect()
  const bottom = window.innerHeight - (parseFloat(getComputedStyle(list).bottom) || 0)
  const covered =
    at.width > 0 &&
    at.left < right &&
    at.right > left &&
    at.top < bottom &&
    at.bottom > bottom - toast.offsetHeight
  // Without room above the button it stays where it is.
  if (covered && at.top - GAP - toast.offsetHeight >= GAP) {
    root.style.setProperty('--over-pressed', `${window.innerHeight - at.top + GAP}px`)
  }
}

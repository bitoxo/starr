import { useSyncExternalStore } from 'react'

/*
 * What the screen keeps for itself at its edges (`--safe-*` in `index.css`), in px, for what is
 * placed by script. Everything else uses the tokens.
 */

interface Insets {
  top: number
  right: number
  bottom: number
  left: number
}

function read(): Insets {
  const style = getComputedStyle(document.documentElement)
  const px = (side: keyof Insets) => parseFloat(style.getPropertyValue(`--safe-${side}`)) || 0
  return { top: px('top'), right: px('right'), bottom: px('bottom'), left: px('left') }
}

// Kept between renders: a table has a tooltip in every row.
let insets: Insets | null = null
const listeners = new Set<() => void>()

function refresh() {
  const next = read()
  // The same object while nothing changed, so nothing renders for it.
  if (insets && JSON.stringify(next) === JSON.stringify(insets)) return
  insets = next
  for (const changed of listeners) changed()
}

// Also a frame later, should the browser announce the turn before it has the new insets. Turned
// by half a circle the size stays, and only the orientation tells.
function onTurn() {
  refresh()
  requestAnimationFrame(refresh)
}
window.addEventListener('resize', onTurn)
window.screen?.orientation?.addEventListener?.('change', onTurn)

function subscribe(changed: () => void) {
  listeners.add(changed)
  return () => void listeners.delete(changed)
}

const current = () => (insets ??= read())

/** The insets now, for something placed once. */
export const safeInsets = read

/** Radix's `collisionPadding`: `padding` px between a layer and the screen's free area. */
export function useEdgePadding(padding: number): Insets {
  const { top, right, bottom, left } = useSyncExternalStore(subscribe, current)
  return {
    top: top + padding,
    right: right + padding,
    bottom: bottom + padding,
    left: left + padding,
  }
}

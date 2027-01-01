/** Between a selection bar and the toasts. */
const GAP = 12

/** The bars there are, and how much room each needs; the toasts stand above all of them. */
const bars = new Map<HTMLElement, number>()

function stand() {
  const { style } = document.documentElement
  if (bars.size === 0) style.removeProperty('--over-selection')
  else style.setProperty('--over-selection', `${Math.max(...bars.values())}px`)
}

/**
 * The `ref` of a selection bar that sticks to the lower edge: toasts stand above it while it is
 * there (`--toast-bottom` in `index.css`).
 */
export function toastsAbove(bar: HTMLElement | null) {
  if (!bar) return
  const measure = () => {
    const bottom = parseFloat(getComputedStyle(bar).bottom) || 0
    bars.set(bar, bottom + bar.offsetHeight + GAP)
    stand()
  }
  const observer = new ResizeObserver(measure)
  observer.observe(bar)
  measure()
  return () => {
    observer.disconnect()
    bars.delete(bar)
    stand()
  }
}

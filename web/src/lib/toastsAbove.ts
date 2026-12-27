/** Between a selection bar and the toasts. */
const GAP = 12

/**
 * The `ref` of a selection bar that sticks to the lower edge: toasts stand above it while it is
 * there (`--toast-bottom` in `index.css`).
 */
export function toastsAbove(bar: HTMLElement | null) {
  if (!bar) return
  const root = document.documentElement
  const measure = () => {
    const bottom = parseFloat(getComputedStyle(bar).bottom) || 0
    root.style.setProperty('--over-selection', `${bottom + bar.offsetHeight + GAP}px`)
  }
  const observer = new ResizeObserver(measure)
  observer.observe(bar)
  measure()
  return () => {
    observer.disconnect()
    root.style.removeProperty('--over-selection')
  }
}

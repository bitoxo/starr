/** The header's line below 1024 px (`--header-room` in `index.css`). */
const LINE = 56

/**
 * The `ref` of the phone's header: what it takes beyond its one line, for the pills below it, is
 * `--pill-room`. Everything that keeps clear of the header has that in it.
 */
export function pillRoom(header: HTMLElement | null) {
  if (!header) return
  const root = document.documentElement
  const measure = () => {
    const more = Math.max(0, header.offsetHeight - LINE)
    if (more > 0) root.style.setProperty('--pill-room', `${more}px`)
    else root.style.removeProperty('--pill-room')
  }
  const observer = new ResizeObserver(measure)
  observer.observe(header)
  measure()
  return () => {
    observer.disconnect()
    root.style.removeProperty('--pill-room')
  }
}

import { duration, easeOut, prefersReducedMotion } from '@/lib/motion'

/**
 * What takes a pressed button's place fades in, and its icon settles. For something that came
 * while it was looked at, never on opening a page (`index.css`).
 */
export const RESULT_IN = 'result-in'

/**
 * Where the children of `row` are now. The function it returns lets those that are still there
 * glide from here to their new places, once the button between them has become its result.
 */
export function placesIn(row: HTMLElement | null): () => void {
  if (!row) return () => {}
  const width = row.offsetWidth
  const places = Array.from(row.children, (el) => {
    const { offsetLeft: x, offsetTop: y } = el as HTMLElement
    return { el: el as HTMLElement, x, y }
  })
  return () => {
    // Another layout since (a turned phone): nothing to glide from.
    if (prefersReducedMotion() || row.offsetWidth !== width) return
    for (const { el, x, y } of places) {
      if (!el.isConnected || typeof el.animate !== 'function') continue
      const from = `${x - el.offsetLeft}px ${y - el.offsetTop}px`
      if (from === '0px 0px') continue
      el.animate([{ translate: from }, { translate: '0px 0px' }], {
        duration: duration('--dur-3'),
        easing: easeOut(),
      })
    }
  }
}

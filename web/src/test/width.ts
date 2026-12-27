import { onTestFinished } from 'vitest'

/**
 * Pretend the window is `width` px wide for media queries (jsdom has no `matchMedia`), for this
 * test.
 */
export function setWidth(width: number) {
  const before = window.matchMedia
  onTestFinished(() => {
    window.matchMedia = before
  })
  window.matchMedia = ((query: string) => {
    const [, size = 0, unit] = /min-width:\s*(\d+)(px|rem)/.exec(query) ?? []
    const min = Number(size) * (unit === 'rem' ? 16 : 1)
    return {
      matches: query.includes('min-width') && width >= min,
      media: query,
      addEventListener: () => {},
      removeEventListener: () => {},
    }
  }) as unknown as typeof window.matchMedia
}

import { act } from '@testing-library/react'
import { vi } from 'vitest'

/**
 * Lets layers have a closing animation (jsdom has no CSS animations, so Radix unmounts at once).
 * Returns `finish`, which ends the animation of a closing layer. Undo with `vi.restoreAllMocks()`.
 */
export function mockExitAnimations() {
  const real = window.getComputedStyle.bind(window)
  vi.stubGlobal('CSS', { escape: (value: string) => value })
  vi.spyOn(window, 'getComputedStyle').mockImplementation((el, pseudo) => {
    const style = real(el, pseudo)
    const state = el.getAttribute('data-state')
    return new Proxy(style, {
      get(target, key) {
        // Live like the real one: read again on every access.
        if (key === 'animationName') {
          const now = el.getAttribute('data-state') ?? state
          return now === 'closed' ? 'exit' : now === 'open' ? 'enter' : 'none'
        }
        const value: unknown = Reflect.get(target, key, target)
        return typeof value === 'function' ? value.bind(target) : value
      },
    })
  })
  return {
    finish(layer: Element) {
      const end = new Event('animationend', { bubbles: true })
      Object.assign(end, { animationName: 'exit' })
      act(() => {
        layer.dispatchEvent(end)
      })
    },
  }
}

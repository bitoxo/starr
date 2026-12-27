import { render } from '@testing-library/react'
import { describe, expect, it } from 'vitest'

import { ProgressFill } from './ProgressFill'

const show = (value: number, key = 'a') => <ProgressFill key={key} value={value} />

describe('ProgressFill', () => {
  const fill = (container: HTMLElement) => {
    const el = container.firstElementChild as HTMLElement
    return { at: el.style.transform, glides: el.className.includes('transition-transform') }
  }

  it('stands at its value and glides to a higher one', () => {
    const { container, rerender } = render(show(0.25))
    // Nothing runs on first paint: a CSS transition needs a value before.
    expect(fill(container).at).toBe('translateX(-75%)')
    rerender(show(0.6))
    expect(fill(container)).toEqual({ at: 'translateX(-40%)', glides: true })
  })

  it('never runs backwards: a lower value is there at once, the next higher one glides', () => {
    const { container, rerender } = render(show(0.8))
    rerender(show(0.1))
    expect(fill(container)).toEqual({ at: 'translateX(-90%)', glides: false })
    rerender(show(0.1))
    expect(fill(container).glides).toBe(false)
    rerender(show(0.3))
    expect(fill(container)).toEqual({ at: 'translateX(-70%)', glides: true })
  })

  it('stays between empty and full', () => {
    const { container, rerender } = render(show(-1))
    expect(fill(container).at).toBe('translateX(-100%)')
    rerender(show(3))
    expect(fill(container).at).toBe('translateX(0%)')
  })

  it('only moves where motion is allowed', () => {
    const { container } = render(show(0.5))
    const moving = (container.firstElementChild as HTMLElement).className.split(' ')
    for (const name of moving.filter((c) => /transition|duration|ease/.test(c))) {
      expect(name).toMatch(/^motion-safe:/)
    }
  })
})

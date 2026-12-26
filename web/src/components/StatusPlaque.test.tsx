import { render } from '@testing-library/react'
import { describe, expect, it } from 'vitest'

import { StatusPlaque } from './StatusPlaque'

const at = (percent: number) => <StatusPlaque state={{ key: 'downloading', percent }} />

describe('StatusPlaque ring', () => {
  const arc = (container: HTMLElement) => {
    const el = container.querySelectorAll('circle')[1] as SVGCircleElement
    const whole = Number(el.getAttribute('stroke-dasharray'))
    return {
      filled: Math.round((1 - Number(el.getAttribute('stroke-dashoffset')) / whole) * 100),
      glides: el.classList.contains('motion-safe:transition-[stroke-dashoffset]'),
      hidden: el.classList.contains('opacity-0'),
    }
  }

  it('glides up to its value, is there at once at a lower one, and shows nothing at zero', () => {
    const { container, rerender } = render(at(0.2))
    rerender(at(0.6))
    expect(arc(container)).toEqual({ filled: 60, glides: true, hidden: false })
    rerender(at(0))
    expect(arc(container)).toEqual({ filled: 0, glides: false, hidden: true })
  })
})

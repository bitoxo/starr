import { render, screen } from '@testing-library/react'
import { StrictMode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { mockReducedMotion } from '@/test/motion'

import { Marker } from './Marker'

type Box = { left: number; top: number; width: number; height: number }

/** Where each item stands (jsdom has no layout); the row starts at 100/50. */
let boxes: Record<string, Box>
let scrolled: number

function Pills({ items, chosen, line }: { items: string[]; chosen: string; line?: boolean }) {
  return (
    <div data-marker-row>
      <style>{'[data-marker] { border-top-left-radius: 9999px }'}</style>
      {items.map((item) => (
        <button key={item} type="button" aria-pressed={item === chosen}>
          {item === chosen && <Marker line={line} />}
          {item}
        </button>
      ))}
    </div>
  )
}

const ALL = ['All', 'Movies', 'Series']
const marker = () => document.querySelector('[data-marker]')

describe('Marker', () => {
  const animate = vi.fn<(frames: Keyframe[], timing: KeyframeAnimationOptions) => object>(
    () => ({}),
  )
  const frames = () => animate.mock.calls[0]?.[0] ?? []

  beforeEach(() => {
    boxes = {
      All: { left: 100, top: 50, width: 50, height: 32 },
      Movies: { left: 154, top: 50, width: 100, height: 32 },
      Series: { left: 100, top: 86, width: 80, height: 32 },
    }
    scrolled = 0
    animate.mockClear()
    Object.assign(HTMLElement.prototype, { animate })
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (
      this: HTMLElement,
    ) {
      if (this.matches('[data-marker-row]')) {
        return { left: 100, top: 50, width: 400, height: 32 } as DOMRect
      }
      const box = boxes[this.closest('button')?.textContent ?? '']
      return (
        box ? { ...box, left: box.left - scrolled } : { left: 0, top: 0, width: 0 }
      ) as DOMRect
    })
  })
  afterEach(() => {
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
    Reflect.deleteProperty(HTMLElement.prototype, 'animate')
  })

  it('sits in the chosen item at once on first paint', () => {
    render(<Pills items={ALL} chosen="Movies" />, { wrapper: StrictMode })
    expect(screen.getByRole('button', { name: 'Movies' }).contains(marker())).toBe(true)
    expect(marker()?.getAttribute('aria-hidden')).toBe('true')
    expect(animate).not.toHaveBeenCalled()
  })

  it('glides from the item before to the chosen one, with round ends all the way', () => {
    const { rerender } = render(<Pills items={ALL} chosen="All" />)
    rerender(<Pills items={ALL} chosen="Movies" />)
    expect(screen.getByRole('button', { name: 'Movies' }).contains(marker())).toBe(true)
    expect(animate).toHaveBeenCalledTimes(1)
    const [first, last] = [frames()[0], frames().at(-1)]
    expect(first?.transform).toBe('translate(-54px, 0px) scale(0.5, 1)')
    // From its top left corner; around its centre it would start beside the item before.
    expect(marker()?.classList.contains('origin-top-left')).toBe(true)
    // Half as wide: the corners are twice as wide, so they look round.
    expect(first?.borderRadius).toBe('32px / 16px')
    expect(last?.transform).toBe('translate(0px, 0px) scale(1, 1)')
    expect(last?.borderRadius).toBe('16px / 16px')
    expect(animate.mock.calls[0]?.[1]).toMatchObject({ duration: 320 })
  })

  it('finds its way to a second row', () => {
    const { rerender } = render(<Pills items={ALL} chosen="Movies" />)
    rerender(<Pills items={ALL} chosen="Series" />)
    expect(frames()[0]?.transform).toBe('translate(54px, -36px) scale(1.25, 1)')
  })

  it('stays put when anything else changes: size, language, count, scrolling', () => {
    const { rerender } = render(<Pills items={ALL} chosen="Movies" />)
    boxes.Movies = { left: 100, top: 86, width: 120, height: 32 }
    scrolled = 40
    rerender(<Pills items={['All', 'Movies']} chosen="Movies" />)
    expect(animate).not.toHaveBeenCalled()
  })

  it('takes a row that was scrolled along with it', () => {
    const { rerender } = render(<Pills items={ALL} chosen="All" />)
    scrolled = 40
    rerender(<Pills items={ALL} chosen="Movies" />)
    expect(frames()[0]?.transform).toBe('translate(-54px, 0px) scale(0.5, 1)')
  })

  it('goes on from where the vanished chosen item was', () => {
    const { rerender } = render(<Pills items={ALL} chosen="Movies" />)
    rerender(<Pills items={['All', 'Series']} chosen="All" />)
    expect(marker()).not.toBeNull()
    expect(frames()[0]?.transform).toBe('translate(54px, 0px) scale(2, 1)')
  })

  it('starts anew after nothing was chosen, or in another row', async () => {
    const { rerender } = render(<Pills items={ALL} chosen="All" />)
    rerender(<Pills items={ALL} chosen="" />)
    await Promise.resolve()
    rerender(<Pills items={ALL} chosen="Movies" />)
    rerender(<Pills key="other" items={ALL} chosen="Series" />)
    expect(animate).not.toHaveBeenCalled()
  })

  it('is there at once with reduced motion', () => {
    mockReducedMotion(true)
    const { rerender } = render(<Pills items={ALL} chosen="All" />)
    rerender(<Pills items={ALL} chosen="Movies" />)
    expect(screen.getByRole('button', { name: 'Movies' }).contains(marker())).toBe(true)
    expect(animate).not.toHaveBeenCalled()
  })

  it('does not glide while its row is not displayed', () => {
    const { rerender } = render(<Pills items={ALL} chosen="All" />)
    boxes.Movies = { left: 0, top: 0, width: 0, height: 0 }
    rerender(<Pills items={ALL} chosen="Movies" />)
    expect(animate).not.toHaveBeenCalled()
  })
})

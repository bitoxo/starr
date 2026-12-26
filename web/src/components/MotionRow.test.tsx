import { act, render, screen } from '@testing-library/react'
import { StrictMode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { useFocusNextOnRemoval } from '@/lib/returnFocus'
import { type RowMotion, useRows } from '@/lib/rows'
import { mockReducedMotion } from '@/test/motion'

import { MotionRow } from './MotionRow'

function Row({ name, motion }: { name: string; motion: RowMotion }) {
  const { ref, arm } = useFocusNextOnRemoval<HTMLElement>(undefined, motion === 'leaving')
  return (
    <MotionRow ref={ref} motion={motion} data-testid={name}>
      <button type="button" onClick={arm}>
        {name}
      </button>
    </MotionRow>
  )
}

function List({ names }: { names: string[] }) {
  const rows = useRows(names, (name) => name)
  return (
    <main>
      <h1>Requests</h1>
      <ul>
        {rows.map(({ key, item, motion }) => (
          <Row key={key} name={item} motion={motion} />
        ))}
      </ul>
    </main>
  )
}

describe('MotionRow', () => {
  const played: { reverse: ReturnType<typeof vi.fn>; cancel: ReturnType<typeof vi.fn> }[] = []
  const animate = vi.fn(() => {
    const animation = { reverse: vi.fn(), cancel: vi.fn() }
    played.push(animation)
    return animation
  })
  beforeEach(() => {
    vi.useFakeTimers()
    animate.mockClear()
    played.length = 0
    Object.assign(HTMLElement.prototype, { animate })
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue({
      top: 10,
      bottom: 90,
      height: 80,
    } as DOMRect)
  })
  afterEach(() => {
    vi.useRealTimers()
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
    Reflect.deleteProperty(HTMLElement.prototype, 'animate')
  })

  it('is inert and not read out while it leaves, then gone; focus moves on at once', () => {
    const { rerender } = render(<List names={['a', 'b', 'c']} />)
    const a = screen.getByRole('button', { name: 'a' })
    a.focus()
    act(() => a.click())
    // Two at once: the one that is leaving as well is passed over.
    rerender(<List names={['c']} />)
    const row = screen.getByTestId('a')
    expect(row.hasAttribute('inert')).toBe(true)
    expect(row.getAttribute('aria-hidden')).toBe('true')
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'c' }))
    expect(animate).toHaveBeenCalledTimes(4)
    act(() => vi.advanceTimersByTime(320))
    expect(screen.queryByTestId('a')).toBeNull()
    expect(document.activeElement?.textContent).toBe('c')
  })

  it('turns back when the row returns on the way', () => {
    const { rerender } = render(<List names={['a', 'b']} />)
    const row = screen.getByTestId('a')
    rerender(<List names={['b']} />)
    rerender(<List names={['a', 'b']} />)
    expect(screen.getByTestId('a')).toBe(row)
    expect(row.hasAttribute('inert')).toBe(false)
    expect(animate).toHaveBeenCalledTimes(2)
    for (const { reverse } of played) expect(reverse).toHaveBeenCalledTimes(1)
    act(() => vi.advanceTimersByTime(320))
    for (const { cancel } of played) expect(cancel).toHaveBeenCalled()
  })

  it('opens the place of one that comes back later, once', () => {
    const { rerender } = render(<List names={['a', 'b']} />, { wrapper: StrictMode })
    rerender(<List names={['b']} />)
    act(() => vi.advanceTimersByTime(320))
    animate.mockClear()
    played.length = 0
    rerender(<List names={['a', 'b']} />)
    expect(animate).toHaveBeenCalledTimes(2)
    for (const { reverse } of played) expect(reverse).not.toHaveBeenCalled()
  })

  it('goes at once with reduced motion', () => {
    mockReducedMotion(true)
    const { rerender } = render(<List names={['a', 'b']} />)
    rerender(<List names={['b']} />)
    expect(screen.queryByTestId('a')).toBeNull()
    expect(animate).not.toHaveBeenCalled()
  })
})

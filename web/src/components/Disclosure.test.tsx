import { act, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { mockReducedMotion } from '@/test/motion'

import { Details, Disclosure } from './Disclosure'

const show = (open: boolean, instant = false) => (
  <Disclosure open={open} instant={instant}>
    <button type="button">Inside</button>
  </Disclosure>
)
const inside = () => screen.queryByText('Inside')
const box = () => inside()?.closest('.disclosure') as HTMLElement

describe('Disclosure', () => {
  beforeEach(() => vi.useFakeTimers())
  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
  })

  it('has nothing in the page while closed', () => {
    render(show(false))
    expect(inside()).toBeNull()
  })

  it('opens with motion, but is just there when open from the start', () => {
    const { unmount } = render(show(true))
    expect(box().hasAttribute('data-moving')).toBe(false)
    unmount()
    const { rerender } = render(show(false))
    rerender(show(true))
    expect(box().hasAttribute('data-moving')).toBe(true)
    expect(screen.getByRole('button', { name: 'Inside' })).toBeTruthy()
    act(() => vi.advanceTimersByTime(320))
    expect(box().hasAttribute('data-moving')).toBe(false)
  })

  it('cannot be reached or heard while it closes, then is gone', () => {
    const { rerender } = render(show(true))
    rerender(show(false))
    expect(box().hasAttribute('inert')).toBe(true)
    expect(screen.queryByRole('button', { name: 'Inside' })).toBeNull()
    act(() => vi.advanceTimersByTime(320))
    expect(inside()).toBeNull()
  })

  it('can be opened again on the way', () => {
    const { rerender } = render(show(true))
    rerender(show(false))
    act(() => vi.advanceTimersByTime(200))
    rerender(show(true))
    act(() => vi.advanceTimersByTime(320))
    expect(box().hasAttribute('inert')).toBe(false)
    expect(inside()).not.toBeNull()
  })

  it('switches at once when asked to and with reduced motion', () => {
    const { rerender, unmount } = render(show(false, true))
    rerender(show(true, true))
    expect(box().hasAttribute('data-moving')).toBe(false)
    unmount()
    mockReducedMotion(true)
    const reduced = render(show(true))
    reduced.rerender(show(false))
    expect(inside()).toBeNull()
  })
})

it('Details stays the native element', () => {
  const { container } = render(<Details summary="More">Inside</Details>)
  const details = container.querySelector('details') as HTMLDetailsElement
  expect(details.open).toBe(false)
  act(() => (screen.getByText('More') as HTMLElement).click())
  expect(details.open).toBe(true)
})

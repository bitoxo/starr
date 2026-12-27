import { act } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { flownCover, forgetFlownCover, landCover, lendCoverMorph } from './coverMorph'

const name = (el: Element | null) =>
  (el as HTMLElement).style.getPropertyValue('view-transition-name')

/** A focused poster, opening `title`. */
function lend(title: string) {
  document.body.innerHTML = '<button><img src="/poster.jpg" /></button><i></i><b></b>'
  document.querySelector('button')?.focus()
  expect(lendCoverMorph(title)).toBe(true)
}
const target = (tag: 'i' | 'b') => document.querySelector<HTMLElement>(tag) as HTMLElement

beforeEach(() => {
  vi.useFakeTimers()
  document.startViewTransition = vi.fn() as unknown as typeof document.startViewTransition
})
afterEach(() => {
  vi.useRealTimers()
  document.body.innerHTML = ''
  // @ts-expect-error: jsdom has no view transitions.
  delete document.startViewTransition
})

describe('the flight into the detail cover', () => {
  it('takes the name from the poster and goes once it is over, so the cover shows', () => {
    lend('movie-1')
    landCover(target('i'), 'movie-1')
    expect(name(document.querySelector('img'))).toBe('')
    expect(name(target('i').firstElementChild)).toBe('detail-cover')
    // The effect runs twice in strict mode: still one.
    landCover(target('i'), 'movie-1')
    expect(document.querySelectorAll('.cover-flyer')).toHaveLength(1)
    act(() => vi.advanceTimersByTime(400))
    expect(document.querySelector('.cover-flyer')).toBeNull()
  })

  it('does not land on another title', () => {
    lend('movie-1')
    landCover(target('i'), 'movie-1')
    landCover(target('b'), 'movie-2')
    expect(target('b').childElementCount).toBe(0)
    expect(flownCover('movie-2')).toBeNull()
  })

  it('gives way to the next one at once: two elements never share the name', () => {
    lend('movie-1')
    landCover(target('i'), 'movie-1')
    const first = document.querySelector('.cover-flyer')
    const tile = document.createElement('button')
    tile.innerHTML = '<img src="/next.jpg" />'
    document.body.append(tile)
    tile.focus()
    lendCoverMorph('movie-2')
    expect(first?.isConnected).toBe(false)
    expect(flownCover('movie-1')).toBeNull()
  })

  it('is forgotten when the view closes', () => {
    lend('movie-1')
    forgetFlownCover()
    expect(flownCover('movie-1')).toBeNull()
  })
})

import { createEvent, fireEvent } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { swipeDown } from './swipeDown'

const close = vi.fn()
let sheet: HTMLElement
let list: HTMLElement
let stop: () => void

beforeEach(() => {
  close.mockReset()
  sheet = document.createElement('div')
  list = document.createElement('div')
  sheet.append(list)
  document.body.append(sheet)
  stop = swipeDown(sheet, close)
})
afterEach(() => {
  stop()
  sheet.remove()
})

/** A finger on the list that passes `points`, `pace` ms apart. */
function finger(points: [x: number, y: number][], pace = 400, pause = pace) {
  let time = 1000
  const send = (type: 'touchStart' | 'touchMove' | 'touchEnd', touches: object[], after = pace) => {
    const event = createEvent[type](list, { touches, cancelable: true })
    Object.defineProperty(event, 'timeStamp', { value: (time += after) })
    fireEvent(list, event)
    return event
  }
  const [first, ...rest] = points.map(([clientX, clientY]) => ({ clientX, clientY }))
  send('touchStart', [first!])
  const moves = rest.map((point) => send('touchMove', [point]))
  const pulled = sheet.style.translate
  send('touchEnd', [], pause)
  return { moves, pulled }
}

describe('swipeDown', () => {
  it('follows the finger and closes when pulled far enough', () => {
    const { pulled, moves } = finger([
      [100, 100],
      [100, 130],
      [100, 200],
    ])
    expect(pulled).toMatch(/100px/)
    // The page behind must not scroll or refresh.
    expect(moves.every((event) => event.defaultPrevented)).toBe(true)
    expect(close).toHaveBeenCalledOnce()
  })

  it('closes on a short, fast pull and comes back from a short, slow one', () => {
    const short: [number, number][] = [
      [100, 100],
      [100, 120],
      [100, 150],
    ]
    finger(short, 400)
    expect(close).not.toHaveBeenCalled()
    expect(sheet.style.translate).toBe('')
    expect(sheet.hasAttribute('data-dragging')).toBe(false)
    // Fast, but at rest before it lets go.
    finger(short, 20, 500)
    expect(close).not.toHaveBeenCalled()
    finger(short, 20)
    expect(close).toHaveBeenCalledOnce()
  })

  it('leaves taps, sideways moves and scrolling alone', () => {
    finger([
      [100, 100],
      [101, 104],
    ])
    finger([
      [100, 100],
      [160, 110],
      [260, 260],
    ])
    finger([
      [100, 300],
      [100, 200],
      [100, 400],
    ])
    list.scrollTop = 20
    const { moves } = finger([
      [100, 100],
      [100, 300],
    ])
    expect(moves[0]!.defaultPrevented).toBe(false)
    expect(close).not.toHaveBeenCalled()
    expect(sheet.style.translate).toBe('')
  })
})

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { mockReducedMotion } from '@/test/motion'

import { placesIn } from './result'

/** A row of two buttons; jsdom has no layout, so their places are set by hand. */
function row() {
  const parent = document.createElement('div')
  const [button, details] = [document.createElement('button'), document.createElement('button')]
  parent.append(button, details)
  document.body.append(parent)
  const place = (el: HTMLElement, x: number, y: number) => {
    Object.defineProperty(el, 'offsetLeft', { value: x, configurable: true })
    Object.defineProperty(el, 'offsetTop', { value: y, configurable: true })
  }
  const resize = (width: number) =>
    Object.defineProperty(parent, 'offsetWidth', { value: width, configurable: true })
  resize(400)
  place(details, 120, 0)
  const animate = vi.fn()
  details.animate = animate
  return { parent, button, details, place, resize, animate }
}

beforeEach(() => void mockReducedMotion(false))
afterEach(() => {
  vi.unstubAllGlobals()
  document.body.replaceChildren()
})

describe('placesIn', () => {
  it('lets a neighbour glide from where it was', () => {
    const { parent, button, details, place, animate } = row()
    const glide = placesIn(parent)
    button.remove()
    place(details, 200, 10)
    glide()
    expect(animate).toHaveBeenCalledTimes(1)
    expect(animate.mock.calls[0]?.[0]).toEqual([
      { translate: '-80px -10px' },
      { translate: '0px 0px' },
    ])
  })

  it('leaves alone what did not move', () => {
    const { parent, animate } = row()
    placesIn(parent)()
    expect(animate).not.toHaveBeenCalled()
  })

  it('does not glide under reduced motion or after the row changed its width', () => {
    const { parent, details, place, resize, animate } = row()
    const glide = placesIn(parent)
    place(details, 200, 0)
    mockReducedMotion(true)
    glide()
    mockReducedMotion(false)
    resize(300)
    glide()
    expect(animate).not.toHaveBeenCalled()
  })
})

import { act, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import {
  coverLift,
  cssTime,
  glideHeight,
  prefersReducedMotion,
  scrollBehavior,
  useReducedMotion,
} from '@/lib/motion'
import { mockReducedMotion } from '@/test/motion'

function Probe() {
  return <p>{useReducedMotion() ? 'reduced' : 'full'}</p>
}

afterEach(() => vi.unstubAllGlobals())

describe('useReducedMotion', () => {
  it('is off without matchMedia (old engines, jsdom)', () => {
    vi.stubGlobal('matchMedia', undefined)
    expect(prefersReducedMotion()).toBe(false)
    render(<Probe />)
    expect(screen.getByText('full')).toBeTruthy()
  })

  it('follows the system setting, also when it changes', () => {
    const setting = mockReducedMotion(true)
    render(<Probe />)
    expect(screen.getByText('reduced')).toBeTruthy()
    expect(scrollBehavior()).toBe('auto')
    act(() => setting.set(false))
    expect(screen.getByText('full')).toBeTruthy()
    expect(scrollBehavior()).toBe('smooth')
  })
})

describe('cover lift', () => {
  it.each(['group', 'peer'] as const)(
    'moves and scales only with motion allowed (%s)',
    (trigger) => {
      const classes = coverLift(trigger).split(' ')
      const moving = classes.filter((c) => /translate|scale|transition|duration/.test(c))
      expect(moving.length).toBeGreaterThan(4)
      for (const c of moving) expect(c.startsWith('motion-safe:'), c).toBe(true)
    },
  )
})

describe('cssTime', () => {
  it('reads a CSS time in milliseconds, in either unit', () => {
    expect(cssTime('320ms', 0)).toBe(320)
    // The production build's CSS minifier writes `--dur-3: 320ms` as `.32s`.
    expect(cssTime('.32s', 0)).toBe(320)
    expect(cssTime(' 1.2s ', 0)).toBe(1200)
    expect(cssTime('7s', 0)).toBe(7000)
    // CSS units are case-insensitive.
    expect(cssTime('320MS', 0)).toBe(320)
  })

  it('falls back for anything that is no time', () => {
    expect(cssTime('', 200)).toBe(200)
    expect(cssTime('fast', 200)).toBe(200)
    expect(cssTime('320', 200)).toBe(200)
    // A negative duration would make `animate()` throw.
    expect(cssTime('-1s', 200)).toBe(200)
  })
})

describe('glideHeight', () => {
  /** A list whose height is `now.height`, unless an animation holds it. */
  function list() {
    const el = document.createElement('ul')
    const now = { height: 100, held: null as number | null }
    Object.defineProperty(el, 'offsetHeight', { get: () => now.held ?? now.height })
    const cancel = vi.fn(() => void (now.held = null))
    const animate = vi.fn((_frames: Keyframe[]) => ({ cancel }))
    Object.assign(el, { animate })
    const heights = () => animate.mock.calls.map(([frames]) => frames.map(({ height }) => height))
    return { el, now, cancel, animate, heights }
  }

  it('glides from the old height to the new, and turns back from where it is', () => {
    const { el, now, cancel, heights } = list()
    glideHeight(el, () => void (now.height = 300))
    now.held = 180
    glideHeight(el, () => void (now.height = 100))
    expect(cancel).toHaveBeenCalledTimes(1)
    expect(heights()).toEqual([
      ['100px', '300px'],
      ['180px', '100px'],
    ])
  })

  it('only changes with reduced motion', () => {
    mockReducedMotion(true)
    const { el, now, animate } = list()
    glideHeight(el, () => void (now.height = 300))
    expect(now.height).toBe(300)
    expect(animate).not.toHaveBeenCalled()
  })
})

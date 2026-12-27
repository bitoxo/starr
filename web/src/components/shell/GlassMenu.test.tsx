import { act, fireEvent, render, screen } from '@testing-library/react'
import { HouseIcon } from 'lucide-react'
import { type ReactNode, useState } from 'react'
import { createMemoryRouter, RouterProvider, useBlocker, useLocation } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { mockReducedMotion } from '@/test/motion'

import { GlassMenu } from './GlassMenu'
import { follow, nearest, placeAt } from './lens'

const NAMES = ['Discover', 'For you', 'Requests', 'Profile', 'Private']
const pathOf = (name: string) => `/${name.toLowerCase().replace(' ', '-')}`

describe('the place of the lens', () => {
  const row = { left: 20, width: 400 }

  it('is counted in items, whatever their number', () => {
    expect(placeAt(70, row, 4)).toBe(0)
    expect(placeAt(370, row, 4)).toBe(3)
    expect(placeAt(60, row, 5)).toBe(0)
    expect(placeAt(220, row, 5)).toBe(2)
  })

  it('stays in the row and says how far the finger is beyond it', () => {
    expect(follow(1.4, 4)).toEqual({ at: 1.4, over: 0 })
    expect(follow(-0.5, 4)).toEqual({ at: 0, over: -0.5 })
    expect(follow(9, 4)).toEqual({ at: 3, over: 1 })
  })

  it('opens the nearest item', () => {
    expect(nearest(1.4, 4)).toBe(1)
    expect(nearest(1.6, 4)).toBe(2)
    expect(nearest(-3, 4)).toBe(0)
    expect(nearest(8, 3)).toBe(2)
  })
})

/** The menu with items 100 px wide, on a router like the app's. */
function show(
  path: string,
  { count = 4, onOpen, extra }: { count?: number; onOpen?: () => void; extra?: ReactNode } = {},
) {
  let setCount: (count: number) => void = () => {}
  function Page() {
    const [shown, setShown] = useState(count)
    setCount = setShown
    const { pathname } = useLocation()
    return (
      <>
        <GlassMenu
          label="Main"
          items={NAMES.slice(0, shown).map((label) => ({
            to: pathOf(label),
            icon: HouseIcon,
            label,
            active: pathname === pathOf(label),
          }))}
          search={{ to: '/search', active: pathname === '/search', onOpen }}
        />
        {extra}
      </>
    )
  }
  const router = createMemoryRouter([{ path: '*', element: <Page /> }], { initialEntries: [path] })
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue({
    left: 0,
    width: count * 100,
  } as DOMRect)
  render(<RouterProvider router={router} />)
  const nav = screen.getByRole('navigation', { name: 'Main' })
  const capsule = nav.firstElementChild as HTMLElement
  return {
    router,
    setCount: (count: number) => act(() => setCount(count)),
    nav,
    capsule,
    link: (name: string) => screen.getByRole('link', { name }),
    at: () => Number(capsule.style.getPropertyValue('--at')),
    path: () => router.state.location.pathname,
  }
}

const finger = { pointerId: 7, isPrimary: true, button: 0, buttons: 1, clientY: 20 }
/** Puts the finger down on `name` and moves it to each `x`. */
function drag(on: HTMLElement, from: number, ...xs: number[]) {
  fireEvent.pointerDown(on, { ...finger, clientX: from })
  for (const clientX of xs) fireEvent.pointerMove(on, { ...finger, clientX })
}
const release = (on: HTMLElement, x: number) =>
  act(async () => {
    fireEvent.pointerUp(on, { ...finger, buttons: 0, clientX: x })
    await Promise.resolve()
  })

beforeEach(() => {
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {})
})
afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe('dragging the lens', () => {
  it('follows the finger and opens the item it is let go on', async () => {
    const menu = show('/discover')
    drag(menu.link('Discover'), 50, 100, 230)
    expect(menu.capsule.hasAttribute('data-lifted')).toBe(true)
    expect(menu.at()).toBeCloseTo(1.8)
    expect(menu.path()).toBe('/discover')
    await release(menu.capsule, 230)
    expect(menu.path()).toBe('/requests')
    expect(menu.at()).toBe(2)
    expect(menu.link('Requests').getAttribute('aria-current')).toBe('page')
  })

  it.each([3, 5])('finds the last of %i items, also beyond the end', async (count) => {
    const menu = show('/discover', { count })
    drag(menu.link('Discover'), 50, 100, 900)
    expect(menu.at()).toBe(count - 1)
    expect(menu.capsule.style.getPropertyValue('--pull')).toBe('1.000')
    await release(menu.capsule, 900)
    expect(menu.path()).toBe(pathOf(NAMES[count - 1] as string))
    expect(menu.capsule.style.getPropertyValue('--pull')).toBe('')
  })

  it('goes back when the browser takes the gesture away', async () => {
    const menu = show('/discover')
    drag(menu.link('Discover'), 50, 100, 230)
    fireEvent.pointerCancel(menu.capsule, { ...finger, clientX: 230 })
    expect(menu.at()).toBe(0)
    await release(menu.capsule, 230)
    expect(menu.path()).toBe('/discover')
  })

  it('opens nothing when an item came or went under the finger', async () => {
    const menu = show('/discover')
    drag(menu.link('Discover'), 50, 100, 230)
    menu.setCount(5)
    await release(menu.capsule, 230)
    expect(menu.path()).toBe('/discover')
    expect(menu.at()).toBe(0)
  })

  it('goes back without a word when it ends on the page that is open', async () => {
    const menu = show('/discover')
    drag(menu.link('Discover'), 50, 230, 60)
    await release(menu.capsule, 60)
    expect(menu.at()).toBe(0)
    expect(menu.path()).toBe('/discover')
    expect(window.scrollTo).not.toHaveBeenCalledWith(expect.objectContaining({ top: 0 }))
  })

  it('takes neither a trembling tap nor a finger that scrolls for a drag', () => {
    const menu = show('/discover')
    drag(menu.link('Requests'), 250, 257)
    expect(menu.capsule.hasAttribute('data-lifted')).toBe(false)
    fireEvent.pointerUp(menu.capsule, { ...finger, buttons: 0, clientX: 257 })
    fireEvent.pointerDown(menu.link('Requests'), { ...finger, clientX: 250 })
    fireEvent.pointerMove(menu.capsule, { ...finger, clientX: 262, clientY: 60 })
    expect(menu.capsule.hasAttribute('data-lifted')).toBe(false)
  })

  it('swallows the click some browsers send after a drag, and only that one', async () => {
    const menu = show('/discover')
    drag(menu.link('Discover'), 50, 100, 230)
    await release(menu.capsule, 230)
    await act(async () => void fireEvent.click(menu.link('Discover'), { detail: 1 }))
    expect(menu.path()).toBe('/requests')
    fireEvent.pointerDown(menu.link('Discover'), { ...finger, clientX: 50 })
    fireEvent.pointerUp(menu.link('Discover'), { ...finger, buttons: 0, clientX: 50 })
    await act(async () => void fireEvent.click(menu.link('Discover'), { detail: 1 }))
    expect(menu.path()).toBe('/discover')
  })
})

describe('tapping', () => {
  it('opens an item, also with the keyboard, and lifts the lens on the way', async () => {
    const menu = show('/discover')
    await act(async () => void fireEvent.click(menu.link('Profile'), { detail: 0 }))
    expect(menu.path()).toBe('/profile')
    expect(menu.at()).toBe(3)
    expect(menu.capsule.hasAttribute('data-lifted')).toBe(true)
  })

  it('goes to the top on the page that is open', () => {
    const menu = show('/requests')
    fireEvent.click(menu.link('Requests'), { detail: 1 })
    expect(window.scrollTo).toHaveBeenCalledWith(expect.objectContaining({ top: 0 }))
  })

  it('moves the lens before the page is there, and back if it does not come', async () => {
    vi.useFakeTimers()
    function Hold() {
      useBlocker(true)
      return null
    }
    const menu = show('/discover', { extra: <Hold /> })
    await act(async () => void fireEvent.click(menu.link('Requests'), { detail: 1 }))
    expect(menu.at()).toBe(2)
    // Who is asked says where they are, not where they may go.
    expect(menu.link('Discover').getAttribute('aria-current')).toBe('page')
    expect(menu.link('Requests').getAttribute('aria-current')).toBeNull()
    await act(async () => void vi.advanceTimersByTime(200))
    expect(menu.at()).toBe(0)
  })

  it('neither lifts nor waits with reduced motion', async () => {
    mockReducedMotion(true)
    const menu = show('/discover')
    await act(async () => void fireEvent.click(menu.link('Profile'), { detail: 1 }))
    expect(menu.at()).toBe(3)
    expect(menu.capsule.hasAttribute('data-lifted')).toBe(false)
  })
})

describe('the search beside it', () => {
  it('takes the lens away and tells its field within the tap', async () => {
    const onOpen = vi.fn()
    const menu = show('/discover', { onOpen })
    fireEvent.click(menu.link('Search'), { detail: 1 })
    expect(onOpen).toHaveBeenCalledOnce()
    await act(() => Promise.resolve())
    expect(menu.path()).toBe('/search')
    expect(menu.router.state.location.state).toMatchObject({ focusSearch: true })
    expect(menu.capsule.hasAttribute('data-off')).toBe(true)
    expect(menu.link('Search').getAttribute('aria-current')).toBe('page')
    // On its page already: to the top, like every active item.
    fireEvent.click(menu.link('Search'), { detail: 1 })
    expect(onOpen).toHaveBeenCalledOnce()
  })
})

describe('the copies in the lens', () => {
  it('are nothing to read, to find or to focus', () => {
    const menu = show('/discover')
    const lens = menu.nav.querySelector('[data-lens]') as HTMLElement
    expect(lens.getAttribute('aria-hidden')).toBe('true')
    expect(lens.textContent).toBe('')
    expect(lens.querySelector('a, button, [tabindex], [id]')).toBeNull()
    expect(screen.getAllByText('Requests')).toHaveLength(1)
    expect(screen.getAllByRole('link').map((l) => l.textContent)).toEqual([
      'Discover',
      'For you',
      'Requests',
      'Profile',
      '',
    ])
  })
})

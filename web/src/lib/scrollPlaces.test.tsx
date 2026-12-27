import { act, fireEvent, render, screen } from '@testing-library/react'
import { StrictMode } from 'react'
import { createMemoryRouter, Link, Navigate, Outlet, RouterProvider } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { mockReducedMotion } from '@/test/motion'

import { forgetPlaces, KEEP_PLACE, OWN_PLACE, useNavTap, useScrollPlaces } from './scrollPlaces'

/** A page with a height: the browser's scrolling as far as this needs it. */
const page = { height: 5000, y: 0 }
const VIEW = 800
let observers: (() => void)[] = []

const clamp = (y: number) => Math.max(0, Math.min(y, page.height - VIEW))
function moveTo(y: number) {
  const next = clamp(y)
  if (next === page.y) return
  page.y = next
  fireEvent.scroll(window)
}
/** Content came or went: the browser keeps the view inside the page, then observers run. */
function setHeight(height: number) {
  act(() => {
    page.height = height
    moveTo(page.y)
    observers.forEach((run) => run())
  })
}
/** Scrolling by script: at once, but its event comes later, as in a browser. */
const scrollTo = vi.fn((...args: unknown[]) => {
  const [first, second] = args
  const next = clamp(
    typeof first === 'object' ? (first as ScrollToOptions).top! : (second as number),
  )
  if (next === page.y) return
  page.y = next
  queueMicrotask(() => fireEvent.scroll(window))
})

function Root() {
  useScrollPlaces()
  return <Outlet />
}

function NavLink({ to, children }: { to: string; children: string }) {
  return (
    <Link to={to} {...useNavTap(to)}>
      {children}
    </Link>
  )
}

function Shell() {
  return (
    <>
      <NavLink to="/">Discover</NavLink>
      <NavLink to="/requests">Requests</NavLink>
      <NavLink to="/for-you">For you</NavLink>
      <main>
        <Link to="/discover/movies">Movies</Link>
        <Link to="/requests">All my requests</Link>
        <Link to="?title=movie-1">Open title</Link>
        <Link to="?category=music" replace>
          Filter
        </Link>
        <Link to="/requests/closed" state={KEEP_PLACE}>
          Closed tab
        </Link>
        <button type="button">Show more</button>
      </main>
    </>
  )
}

function start(entries: string[] = ['/'], strict = false) {
  const router = createMemoryRouter(
    [
      {
        element: <Root />,
        children: [
          { path: '/for-you', element: <Navigate to="/for-you/listening" replace /> },
          { path: '*', element: <Shell /> },
        ],
      },
    ],
    { initialEntries: entries },
  )
  render(<RouterProvider router={router} />, strict ? { wrapper: StrictMode } : undefined)
  return router
}

const tap = (name: string) => act(async () => void fireEvent.click(screen.getByText(name)))
const back = (router: ReturnType<typeof start>, by = -1) => act(() => router.navigate(by))

beforeEach(() => {
  forgetPlaces()
  sessionStorage.clear()
  Object.assign(page, { height: 5000, y: 0 })
  observers = []
  scrollTo.mockClear()
  mockReducedMotion(false)
  vi.stubGlobal('scrollTo', scrollTo)
  vi.stubGlobal('innerHeight', VIEW)
  vi.spyOn(window, 'scrollY', 'get').mockImplementation(() => page.y)
  vi.spyOn(document.documentElement, 'scrollHeight', 'get').mockImplementation(() => page.height)
  vi.stubGlobal(
    'ResizeObserver',
    class {
      run: () => void
      constructor(run: () => void) {
        this.run = run
      }
      observe() {
        observers.push(this.run)
      }
      unobserve() {}
      disconnect() {
        observers = observers.filter((run) => run !== this.run)
      }
    },
  )
})
afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe('places between pages', () => {
  it('opens a new page at its top', async () => {
    start()
    moveTo(1500)
    await tap('Movies')
    expect(page.y).toBe(0)
  })

  it('returns every tab to its own place', async () => {
    start()
    moveTo(1500)
    await tap('Requests')
    expect(page.y).toBe(0)
    moveTo(700)
    await tap('Discover')
    expect(page.y).toBe(1500)
    await tap('Requests')
    expect(page.y).toBe(700)
  })

  it('returns a tab to its place when its start page leads on to another', async () => {
    start()
    await tap('For you')
    moveTo(700)
    await tap('Discover')
    await tap('For you')
    expect(page.y).toBe(700)
  })

  it('returns to the place when an action replaces the page it was opened from', async () => {
    const router = start()
    moveTo(1500)
    await tap('Requests')
    await act(() => router.navigate('/', { replace: true, state: OWN_PLACE }))
    expect(page.y).toBe(1500)
  })

  it('stays at the top when a layer closes in which its active entry was tapped', async () => {
    const router = start()
    moveTo(1500)
    await act(() => router.navigate('/', { state: { layer: 'menu' } }))
    expect(page.y).toBe(1500)
    await tap('Discover')
    expect(page.y).toBe(0)
    await back(router)
    expect(page.y).toBe(0)
  })

  it('opens a page that comes with a message at its top', async () => {
    const router = start()
    moveTo(1500)
    await tap('Requests')
    moveTo(700)
    await act(() => router.navigate('/', { replace: true, state: { notice: 'closed' } }))
    expect(page.y).toBe(0)
  })

  it('opens a tab page at its top from a link in the content', async () => {
    start()
    await tap('Requests')
    moveTo(700)
    await tap('Discover')
    await tap('All my requests')
    expect(page.y).toBe(0)
  })

  it('does not take the place of a filtered list for the whole one', async () => {
    start()
    await tap('Requests')
    moveTo(300)
    await tap('Filter')
    moveTo(900)
    await tap('Discover')
    await tap('Requests')
    expect(page.y).toBe(300)
  })

  it('restores the place on Back and Forward', async () => {
    const router = start()
    moveTo(1500)
    await tap('Movies')
    moveTo(400)
    await back(router)
    expect(page.y).toBe(1500)
    await back(router, 1)
    expect(page.y).toBe(400)
  })

  it('forgets the places at the sign-in page', async () => {
    const router = start()
    moveTo(1500)
    await act(() => router.navigate('/login'))
    await tap('Discover')
    expect(page.y).toBe(0)
  })
})

describe('changes within a page', () => {
  it('stays put when a title opens and closes, and with a filter', async () => {
    const router = start()
    moveTo(1500)
    await tap('Open title')
    expect(page.y).toBe(1500)
    await back(router)
    expect(page.y).toBe(1500)
    await tap('Filter')
    expect(page.y).toBe(1500)
    expect(scrollTo).not.toHaveBeenCalled()
  })

  it('stays put when a tab within the page is a route of its own', async () => {
    start(['/requests'])
    moveTo(120)
    await tap('Closed tab')
    expect(page.y).toBe(120)
  })

  it('stays put between tabs that replace each other, there and back', async () => {
    const router = start()
    await tap('Requests')
    const tab = (path: string) =>
      act(() => router.navigate(path, { replace: true, state: KEEP_PLACE }))
    moveTo(120)
    await tab('/requests/closed')
    expect(page.y).toBe(120)
    moveTo(130)
    await tab('/requests')
    expect(page.y).toBe(130)
  })

  it('stops waiting for content of the search before', async () => {
    const router = start(['/requests?category=music'])
    moveTo(1500)
    await tap('Movies')
    page.height = 1000
    await back(router)
    expect(page.y).toBe(200)
    await act(() => router.navigate('?category=series', { replace: true }))
    setHeight(5000)
    expect(page.y).toBe(200)
  })

  it('goes to the section again when Back returns to an anchor', async () => {
    const router = start(['/#new'])
    const section = document.createElement('section')
    section.id = 'new'
    section.scrollIntoView = () => moveTo(2000)
    document.body.append(section)
    await act(() => router.navigate({ pathname: '/', hash: '' }))
    moveTo(0)
    await back(router)
    expect(page.y).toBe(2000)
    // And back to where the page was without one.
    await back(router, 1)
    expect(page.y).toBe(0)
    section.remove()
  })
})

describe('content that comes later', () => {
  async function returnToShortPage() {
    start()
    moveTo(1500)
    await tap('Requests')
    page.height = 1000
    await tap('Discover')
    expect(page.y).toBe(200)
  }

  it('gets there as soon as the page is long enough', async () => {
    await returnToShortPage()
    setHeight(1400)
    expect(page.y).toBe(600)
    setHeight(5000)
    expect(page.y).toBe(1500)
  })

  it('stays there when skeletons give way to content', async () => {
    start()
    moveTo(1500)
    await tap('Requests')
    await tap('Discover')
    setHeight(1200)
    expect(page.y).toBe(400)
    setHeight(5000)
    expect(page.y).toBe(1500)
  })

  it('is not misled when the page shrinks and grows again before the browser tells', async () => {
    start()
    moveTo(1500)
    await tap('Requests')
    await tap('Discover')
    // The browser moved the view to the end of the short page; its event comes with the long one.
    page.y = 88
    page.height = 4000
    act(() => void fireEvent.scroll(window))
    setHeight(5000)
    expect(page.y).toBe(1500)
  })

  it.each(['touchMove', 'wheel'] as const)('leaves the page to a %s in it', async (gesture) => {
    await returnToShortPage()
    fireEvent[gesture](screen.getByText('Show more'))
    setHeight(5000)
    expect(page.y).toBe(200)
  })

  it('leaves the page to whoever scrolls meanwhile', async () => {
    await returnToShortPage()
    act(() => moveTo(50))
    setHeight(5000)
    expect(page.y).toBe(50)
  })

  it('leaves the page to whoever uses its content meanwhile', async () => {
    await returnToShortPage()
    await tap('Show more')
    setHeight(5000)
    expect(page.y).toBe(200)
  })

  it('gives up after ten seconds', async () => {
    vi.useFakeTimers()
    await returnToShortPage()
    act(() => vi.advanceTimersByTime(10_000))
    setHeight(5000)
    expect(page.y).toBe(200)
  })

  it('keeps the place when the tab is left before the content came', async () => {
    await returnToShortPage()
    await tap('Requests')
    page.height = 5000
    await tap('Discover')
    expect(page.y).toBe(1500)
  })
})

describe('a tap on the active tab', () => {
  it('goes to the top, smoothly, and keeps the filter', async () => {
    const router = start(['/requests?category=music'])
    moveTo(900)
    await tap('Requests')
    expect(scrollTo).toHaveBeenLastCalledWith({ top: 0, behavior: 'smooth' })
    expect(page.y).toBe(0)
    expect(router.state.location.search).toBe('?category=music')
  })

  it('goes there at once with reduced motion', async () => {
    mockReducedMotion(true)
    start(['/requests'])
    moveTo(900)
    await tap('Requests')
    expect(scrollTo).toHaveBeenLastCalledWith({ top: 0, behavior: 'auto' })
  })

  it('takes the filter off once at the top', async () => {
    const router = start(['/requests?category=music'])
    await tap('Requests')
    expect(router.state.location.search).toBe('')
  })

  it('goes to the start page from a page below it', async () => {
    const router = start(['/discover/movies'])
    moveTo(900)
    await tap('Discover')
    expect(router.state.location.pathname).toBe('/')
    expect(page.y).toBe(0)
  })

  it('goes to the top when the start page leads back here', async () => {
    const router = start()
    await tap('For you')
    moveTo(700)
    await tap('For you')
    expect(router.state.location.pathname).toBe('/for-you/listening')
    expect(page.y).toBe(0)
  })

  it('does not follow content that comes later', async () => {
    start()
    moveTo(1500)
    await tap('Requests')
    page.height = 1000
    await tap('Discover')
    await tap('Discover')
    setHeight(5000)
    expect(page.y).toBe(0)
  })
})

describe('a reload', () => {
  const navigation = (type: string) =>
    vi
      .spyOn(performance, 'getEntriesByType')
      .mockReturnValue([{ type } as unknown as PerformanceEntry])

  it('keeps the place', () => {
    navigation('reload')
    sessionStorage.setItem('starr.scroll', JSON.stringify({ key: 'default', y: 640 }))
    start()
    expect(page.y).toBe(640)
  })

  it('waits for late content in strict mode too', () => {
    navigation('reload')
    sessionStorage.setItem('starr.scroll', JSON.stringify({ key: 'default', y: 1500 }))
    page.height = 1000
    start(['/'], true)
    setHeight(5000)
    expect(page.y).toBe(1500)
  })

  it('does not take the place of another address typed in the same tab', () => {
    navigation('back_forward')
    sessionStorage.setItem('starr.scroll', JSON.stringify({ key: 'default', y: 640 }))
    start()
    expect(page.y).toBe(0)
  })

  it('writes down only the place and the entry, no address', () => {
    start(['/private/search?q=term'])
    moveTo(640)
    fireEvent(window, new Event('pagehide'))
    expect(JSON.parse(sessionStorage.getItem('starr.scroll')!)).toEqual({ key: 'default', y: 640 })
  })

  it('does not take it for a page opened anew', () => {
    navigation('navigate')
    sessionStorage.setItem('starr.scroll', JSON.stringify({ key: 'default', y: 640 }))
    start()
    expect(page.y).toBe(0)
  })
})

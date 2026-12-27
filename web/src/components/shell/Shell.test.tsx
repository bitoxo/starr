import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { createMemoryRouter, RouterProvider } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { AppShell } from '@/components/AppShell'
import { ok, renderWithProviders, UNLOCKED_MEMBER, LOCKED_MEMBER } from '@/test/render'
import { setWidth } from '@/test/width'

import { LegacyRedirect } from './LegacyRedirect'
import { setShortcutsEnabled } from './prefs'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn(), PUT: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

function serve(me: unknown, extra: Record<string, unknown> = {}) {
  api.GET.mockImplementation((path: string) => {
    if (path === '/api/v1/auth/me') return Promise.resolve(ok(me))
    if (path in extra) return Promise.resolve(ok(extra[path]))
    if (path.includes('notifications'))
      return Promise.resolve(ok({ unread: 0, nextBefore: null, items: [] }))
    return Promise.resolve(ok([]))
  })
}

const MEMBER = { kind: 'member', username: 'mia', displayName: 'Mia' }
const ADMIN = { kind: 'admin', username: 'lena', displayName: 'Lena', totpEnabled: true }

beforeEach(() => {
  api.GET.mockReset()
  api.PUT.mockReset()
  serve(MEMBER)
})

afterEach(() => {
  vi.restoreAllMocks()
  localStorage.clear()
  setShortcutsEnabled(true)
  document.title = ''
})

const toggle = () => screen.getByRole('button', { name: /(Collapse|Expand) sidebar/ })

describe('sidebar', () => {
  it('is expanded at 1440 px, collapses to a rail and remembers it', async () => {
    setWidth(1440)
    const first = renderWithProviders(<AppShell variant="member" />)
    await screen.findAllByRole('button', { name: /Mia/ })
    expect(toggle().getAttribute('aria-expanded')).toBe('true')
    expect(toggle().getAttribute('aria-controls')).toBe('sidebar')
    expect(document.getElementById('sidebar')).not.toBeNull()
    fireEvent.click(toggle())
    expect(toggle().getAttribute('aria-expanded')).toBe('false')
    expect(toggle().getAttribute('aria-label')).toBe('Expand sidebar')
    expect(localStorage.getItem('starr.sidebar')).toBe('rail')
    first.unmount()

    renderWithProviders(<AppShell variant="member" />)
    await screen.findAllByRole('button', { name: /Mia/ })
    expect(toggle().getAttribute('aria-expanded')).toBe('false')
  })

  it('keeps every link named in the rail', async () => {
    setWidth(1440)
    localStorage.setItem('starr.sidebar', 'rail')
    renderWithProviders(<AppShell variant="member" />)
    const [nav] = await screen.findAllByRole('navigation', { name: 'Main' })
    expect(within(nav as HTMLElement).getByRole('link', { name: 'Discover' })).toBeTruthy()
    expect(within(nav as HTMLElement).getByRole('link', { name: 'My services' })).toBeTruthy()
  })

  it('starts as a rail at 1024 px and expands over the content for the moment', async () => {
    setWidth(1100)
    renderWithProviders(<AppShell variant="member" />)
    await screen.findAllByRole('button', { name: /Mia/ })
    expect(toggle().getAttribute('aria-expanded')).toBe('false')
    fireEvent.click(toggle())
    expect(toggle().getAttribute('aria-expanded')).toBe('true')
    expect(document.getElementById('sidebar')?.className).toMatch(/\bfixed\b/)
    // Not remembered: the overlay is for the moment only.
    expect(localStorage.getItem('starr.sidebar')).toBeNull()
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(toggle().getAttribute('aria-expanded')).toBe('false')
    expect(document.activeElement).toBe(toggle())
  })

  it('closes the 1024 px overlay on a click outside, not on a click in its menus', async () => {
    setWidth(1100)
    renderWithProviders(<AppShell variant="member" />)
    await screen.findAllByRole('button', { name: /Mia/ })
    fireEvent.click(toggle())
    const portal = document.createElement('div')
    portal.setAttribute('data-radix-popper-content-wrapper', '')
    document.body.append(portal)
    fireEvent.pointerDown(portal)
    expect(toggle().getAttribute('aria-expanded')).toBe('true')
    portal.remove()
    fireEvent.pointerDown(document.getElementById('main') as HTMLElement)
    expect(toggle().getAttribute('aria-expanded')).toBe('false')
  })

  it('names the private area in the sidebar only while unlocked (absent, not hidden)', async () => {
    for (const me of [LOCKED_MEMBER, UNLOCKED_MEMBER]) {
      serve(me)
      const { unmount } = renderWithProviders(<AppShell variant="member" />)
      await screen.findAllByRole('button', { name: /Cara/ })
      const [nav] = screen.getAllByRole('navigation', { name: 'Main' })
      const links = within(nav as HTMLElement)
        .getAllByRole('link')
        .map((l) => l.getAttribute('href'))
      if (me === UNLOCKED_MEMBER) {
        expect(links).toEqual(
          expect.arrayContaining(['/private', '/private/requests', '/private/following']),
        )
      } else {
        expect(links.some((h) => h?.startsWith('/private'))).toBe(false)
        expect(document.body.innerHTML).not.toMatch(/\/private|Private/)
      }
      unmount()
    }
  })

  it('toggles with [ unless typing or switched off (WCAG 2.1.4)', async () => {
    setWidth(1440)
    renderWithProviders(<AppShell variant="member" />)
    await screen.findAllByRole('button', { name: /Mia/ })
    fireEvent.keyDown(document.body, { key: '[' })
    expect(toggle().getAttribute('aria-expanded')).toBe('false')
    fireEvent.keyDown(document.body, { key: '[' })
    expect(toggle().getAttribute('aria-expanded')).toBe('true')

    const [search] = screen.getAllByRole('searchbox')
    fireEvent.keyDown(search as HTMLElement, { key: '[' })
    expect(toggle().getAttribute('aria-expanded')).toBe('true')

    act(() => setShortcutsEnabled(false))
    fireEvent.keyDown(document.body, { key: '[' })
    expect(toggle().getAttribute('aria-expanded')).toBe('true')
    expect(toggle().getAttribute('aria-keyshortcuts')).toBeNull()
  })

  it('/ jumps to the search field', async () => {
    setWidth(1440)
    renderWithProviders(<AppShell variant="member" />)
    await screen.findAllByRole('button', { name: /Mia/ })
    const field = screen.getByRole('searchbox')
    // jsdom has no layout: pretend the field is rendered.
    Object.defineProperty(field, 'offsetParent', { get: () => document.body })
    fireEvent.keyDown(document.body, { key: '/' })
    expect(document.activeElement).toBe(field)
  })

  it('lists the categories switched on for the member, with Discover first', async () => {
    serve(MEMBER, {
      '/api/v1/discover': [
        {
          category: 'movies',
          enabled: true,
          discoverReady: true,
          kind: 'movie',
          lists: [],
          requestable: true,
        },
        // Switched on but not ready: listed, its page says it isn't available right now.
        {
          category: 'music',
          enabled: true,
          discoverReady: false,
          kind: 'album',
          lists: [],
          requestable: false,
        },
        // Switched off by the admin: not listed.
        {
          category: 'podcasts',
          enabled: false,
          discoverReady: false,
          kind: 'podcast',
          lists: [],
          requestable: false,
        },
        {
          category: 'series',
          enabled: true,
          discoverReady: true,
          kind: 'series',
          lists: [],
          requestable: true,
        },
      ],
    })
    renderWithProviders(<AppShell variant="member" />)
    const [nav] = await screen.findAllByRole('navigation', { name: 'Main' })
    await within(nav as HTMLElement).findByRole('link', { name: 'Movies' })
    const names = within(nav as HTMLElement)
      .getAllByRole('link')
      .map((l) => l.textContent)
    expect(names).toEqual([
      'Discover',
      'Movies',
      'Music',
      'Series',
      'Search',
      // With music there is a listening page.
      'For you',
      'Requests',
      'My services',
    ])
    expect(
      within(nav as HTMLElement)
        .getByRole('link', { name: 'Series' })
        .getAttribute('href'),
    ).toBe('/discover/series')
  })

  it('gives the admin the grouped navigation with the Inbox count as description', async () => {
    const attention = {
      total: 2,
      sections: { decide: 1, fix: 1, paused: 0, setup: 0 },
      items: [
        { id: 'approval:1', kind: 'approval', section: 'decide', redacted: false },
        { id: 'failed:2', kind: 'failed', section: 'fix', redacted: false },
      ],
    }
    api.GET.mockImplementation((path: string) => {
      if (path === '/api/v1/auth/me') return Promise.resolve(ok(ADMIN))
      if (path === '/api/v1/admin/attention') return Promise.resolve(ok(attention))
      if (path.includes('notifications'))
        return Promise.resolve(ok({ unread: 0, nextBefore: null, items: [] }))
      return Promise.resolve(ok([]))
    })
    renderWithProviders(<AppShell variant="admin" />, { path: '/admin/inbox' })
    const [nav] = await screen.findAllByRole('navigation', { name: 'Administration' })
    const scope = within(nav as HTMLElement)
    for (const group of ['Requests', 'People', 'Media stack', 'System'])
      expect(scope.getByRole('group', { name: group })).toBeTruthy()
    const inbox = scope.getByRole('link', { name: 'Inbox' })
    expect(inbox.getAttribute('aria-current')).toBe('page')
    await waitFor(() => expect(inbox.getAttribute('aria-describedby')).toBeTruthy())
    const description = document.getElementById(inbox.getAttribute('aria-describedby') as string)
    expect(description?.textContent).toBe('2 items need you')
    // The same number leads the tab title.
    await waitFor(() => expect(document.title).toBe('(2) Inbox · Starr'))
    expect(scope.getByRole('link', { name: 'Downloads' }).getAttribute('href')).toBe(
      '/admin/downloads',
    )
  })
})

describe('the wishlist in the admin navigation', () => {
  const attention = (wishlist: boolean, albumNotes = false) => ({
    total: 0,
    wishlist,
    albumNotes,
    sections: { decide: 0, fix: 0, paused: 0, setup: 0 },
    items: [],
  })
  const requests = async () => {
    const [nav] = await screen.findAllByRole('navigation', { name: 'Administration' })
    return within(within(nav as HTMLElement).getByRole('group', { name: 'Requests' }))
  }

  it('stands beside Downloads while music uses it', async () => {
    serve(ADMIN, { '/api/v1/admin/attention': attention(true) })
    renderWithProviders(<AppShell variant="admin" />, { path: '/admin/inbox' })
    const group = await requests()
    const link = await group.findByRole('link', { name: 'Wishlist' })
    expect(link.getAttribute('href')).toBe('/admin/wishlist')
    expect(group.getAllByRole('link').map((a) => a.getAttribute('href'))).toEqual([
      '/admin/requests',
      '/admin/downloads',
      '/admin/wishlist',
    ])
  })

  it('is followed by the albums members miss, once somebody noted one', async () => {
    serve(ADMIN, { '/api/v1/admin/attention': attention(false, true) })
    renderWithProviders(<AppShell variant="admin" />, { path: '/admin/inbox' })
    const link = await (await requests()).findByRole('link', { name: 'Missing albums' })
    expect(link.getAttribute('href')).toBe('/admin/album-notes')
    expect(screen.queryByRole('link', { name: 'Wishlist' })).toBeNull()
  })

  it('is nowhere without it', async () => {
    serve(ADMIN, { '/api/v1/admin/attention': attention(false) })
    renderWithProviders(<AppShell variant="admin" />, { path: '/admin/inbox' })
    await requests()
    expect(screen.queryByRole('link', { name: 'Wishlist' })).toBeNull()
  })
})

describe('the marker of the current page', () => {
  const animate = vi.fn()
  beforeEach(() => {
    animate.mockClear()
    Object.assign(HTMLElement.prototype, { animate })
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue({
      left: 10,
      top: 10,
      width: 80,
      height: 40,
    } as DOMRect)
  })
  afterEach(() => {
    vi.restoreAllMocks()
    Reflect.deleteProperty(HTMLElement.prototype, 'animate')
  })
  const marked = (nav: HTMLElement) => nav.querySelector('[data-marker]')?.closest('a, button')

  it('glides to another page, but stays put when the sidebar collapses', async () => {
    setWidth(1440)
    renderWithProviders(<AppShell variant="member" />)
    await screen.findAllByRole('button', { name: /Mia/ })
    const sidebar = () => screen.getAllByRole('navigation', { name: 'Main' })[0] as HTMLElement
    fireEvent.click(toggle())
    fireEvent.click(toggle())
    expect(animate).not.toHaveBeenCalled()
    fireEvent.click(within(sidebar()).getByRole('link', { name: 'Requests' }))
    await waitFor(() => expect(marked(sidebar())?.textContent).toContain('Requests'))
    expect(animate).toHaveBeenCalled()
  })
})

describe('the menu on phones', () => {
  const chosen = (nav: HTMLElement) =>
    nav.querySelector('[data-item] [data-chosen]')?.closest('a, button')

  it('has the lens on "More" for the pages in it, and while it is open', async () => {
    serve(ADMIN)
    renderWithProviders(<AppShell variant="admin" />, { path: '/admin/media/services' })
    const more = await screen.findByRole('button', { name: 'More admin pages' })
    const nav = more.closest('nav') as HTMLElement
    expect(chosen(nav)).toBe(more)
    fireEvent.click(within(nav).getByRole('link', { name: 'People' }))
    await waitFor(() => expect(chosen(nav)?.textContent).toBe('People'))
    // The touch alone may become a drag.
    fireEvent.pointerDown(more, { button: 0 })
    expect(screen.queryByRole('dialog')).toBeNull()
    fireEvent.click(more)
    expect(await screen.findByRole('dialog')).toBeTruthy()
    expect(chosen(nav)).toBe(more)
  })

  it('makes room while a text field has the focus', async () => {
    renderWithProviders(<AppShell variant="member" />, { path: '/search' })
    await screen.findAllByRole('button', { name: /Mia/ })
    const nav = screen.getAllByRole('navigation', { name: 'Main' }).at(-1) as HTMLElement
    const field = screen.getByRole('searchbox')
    act(() => field.focus())
    await waitFor(() => expect(nav.hasAttribute('data-away')).toBe(true))
    act(() => field.blur())
    await waitFor(() => expect(nav.hasAttribute('data-away')).toBe(false))
  })

  it('puts the focus into the search field within the tap on the search', async () => {
    renderWithProviders(<AppShell variant="member" />)
    await screen.findAllByRole('button', { name: /Mia/ })
    const nav = screen.getAllByRole('navigation', { name: 'Main' }).at(-1) as HTMLElement
    fireEvent.click(within(nav).getByRole('link', { name: 'Search' }))
    const field = screen.getByRole('searchbox')
    expect(document.activeElement).toBe(field)
    // Its page is there: the field stands in it again.
    await waitFor(() => expect(field.closest('[data-opening]')).toBeNull())
    expect(document.activeElement).toBe(field)
  })

  it('leaves the field in sight when the tap only takes the words off', async () => {
    renderWithProviders(<AppShell variant="member" />, { path: '/search?q=foo' })
    await screen.findAllByRole('button', { name: /Mia/ })
    const nav = screen.getAllByRole('navigation', { name: 'Main' }).at(-1) as HTMLElement
    fireEvent.click(within(nav).getByRole('link', { name: 'Search' }))
    const field = screen.getByRole('searchbox')
    expect(document.activeElement).toBe(field)
    expect(field.closest('[data-opening]')).toBeNull()
  })

  it('leads to the search of the private area inside it', async () => {
    serve(UNLOCKED_MEMBER)
    renderWithProviders(<AppShell variant="member" />, { path: '/private' })
    await screen.findAllByRole('button', { name: /Cara/ })
    const nav = screen.getAllByRole('navigation', { name: 'Main' }).at(-1) as HTMLElement
    const search = within(nav).getByRole('link', { name: 'Search' })
    expect(search.getAttribute('href')).toBe('/private/search')
  })

  it('is solid with less transparency, which admins switch in the account menu', async () => {
    serve(ADMIN)
    renderWithProviders(<AppShell variant="admin" />, { path: '/admin/inbox' })
    const accounts = await screen.findAllByRole('button', { name: /Lena/ })
    const phone = accounts.find((button) => button.closest('header')) as HTMLElement
    fireEvent.keyDown(phone, { key: 'Enter' })
    const less = await screen.findByRole('menuitemcheckbox', { name: /Less transparency/ })
    expect(less.getAttribute('aria-checked')).toBe('false')
    expect(document.querySelector('[data-solid]')).toBeNull()
    fireEvent.click(less)
    expect(less.getAttribute('aria-checked')).toBe('true')
    expect(document.querySelector('[data-solid] .glass-menu')).not.toBeNull()
    expect(localStorage.getItem('starr.transparency')).toBe('less')
    // The detail view is outside of the shell: it has to be on the root.
    expect(document.documentElement.hasAttribute('data-solid')).toBe(true)
  })

  it('goes to the top from the active page of "More": the sheet closes, focus stays quiet', async () => {
    const scrollTo = vi.spyOn(window, 'scrollTo').mockImplementation(() => {})
    serve(ADMIN)
    renderWithProviders(<AppShell variant="admin" />, { path: '/admin/media/services' })
    const more = await screen.findByRole('button', { name: 'More admin pages' })
    const focus = vi.spyOn(more, 'focus')
    fireEvent.click(more)
    const sheet = await screen.findByRole('dialog', { name: 'Administration' })
    fireEvent.click(within(sheet).getByRole('link', { name: 'Services' }))
    expect(scrollTo).toHaveBeenLastCalledWith(expect.objectContaining({ top: 0 }))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    // Focusing would scroll the page, even to what sticks to the screen.
    await waitFor(() => expect(focus).toHaveBeenLastCalledWith({ preventScroll: true }))
    expect(document.activeElement).toBe(more)
  })

  it('has Discover, Requests, Profile, Private only while unlocked, and the search', async () => {
    for (const me of [LOCKED_MEMBER, UNLOCKED_MEMBER]) {
      serve(me)
      const { unmount } = renderWithProviders(<AppShell variant="member" />, {
        path: '/discover/movies',
      })
      const navs = await screen.findAllByRole('navigation', { name: 'Main' })
      const bar = navs[navs.length - 1] as HTMLElement
      await screen.findAllByRole('button', { name: /Cara/ })
      const names = within(bar)
        .getAllByRole('link')
        .map((l) => l.getAttribute('aria-label') ?? l.textContent)
      const unlocked = me === UNLOCKED_MEMBER
      expect(names).toEqual(
        unlocked
          ? ['Discover', 'Requests', 'Profile', 'Private', 'Search']
          : ['Discover', 'Requests', 'Profile', 'Search'],
      )
      // Discover stays active on the category pages.
      expect(within(bar).getByRole('link', { name: 'Discover' }).getAttribute('aria-current')).toBe(
        'page',
      )
      unmount()
    }
  })
})

describe('"For you"', () => {
  it('is in the menu for members with music', async () => {
    api.GET.mockImplementation((path: string) => {
      if (path === '/api/v1/auth/me') return Promise.resolve(ok(MEMBER))
      if (path.includes('notifications'))
        return Promise.resolve(ok({ unread: 0, nextBefore: null, items: [] }))
      return Promise.resolve(ok([{ category: 'music', enabled: true, lists: [] }]))
    })
    renderWithProviders(<AppShell variant="member" />)
    const links = await screen.findAllByRole('link', { name: 'For you' })
    expect(links.map((l) => l.getAttribute('href'))).toEqual(['/for-you', '/for-you'])
  })

  it.each([
    ['available', true],
    ['noAccount', false],
  ])('without a history it is there for who can have mixes (%s)', async (availability, there) => {
    serve(MEMBER, {
      '/api/v1/discover': [{ category: 'music', enabled: false, lists: [] }],
      '/api/v1/me/plays': { plays: 0, receiving: false },
      '/api/v1/me/mixes': { availability, on: false, mixes: [] },
    })
    renderWithProviders(<AppShell variant="member" />)
    await waitFor(() => expect(api.GET).toHaveBeenCalledWith('/api/v1/me/mixes'))
    if (there) expect(await screen.findAllByRole('link', { name: 'For you' })).toHaveLength(2)
    // The answer has arrived and is drawn before looking for what must not be there.
    await act(() => new Promise((done) => setTimeout(done, 50)))
    if (!there) expect(screen.queryByRole('link', { name: 'For you' })).toBeNull()
  })
})

describe('member view', () => {
  it('shows a persistent strip, or a pill on phones, with the way back to admin', async () => {
    serve({ ...MEMBER, switchedFrom: { displayName: 'Lena', totpEnabled: true } })
    renderWithProviders(<AppShell variant="member" />)
    const both = await screen.findAllByRole('region', { name: 'Member view' })
    // Each says it at its widths only.
    expect(
      both.map((el) => [Boolean(el.closest('header')), /(^| )lg:hidden/.test(el.className)]),
    ).toEqual([
      [false, false],
      [true, true],
    ])
    expect(both[0]!.className).toContain('max-lg:hidden')
    for (const place of both) {
      fireEvent.click(within(place).getByRole('button', { name: 'Back to admin' }))
      const dialog = await screen.findByRole('dialog', { name: 'Back to admin' })
      fireEvent.keyDown(dialog, { key: 'Escape' })
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    }
  })

  it('is absent for ordinary members', async () => {
    renderWithProviders(<AppShell variant="member" />)
    await screen.findAllByRole('button', { name: /Mia/ })
    expect(screen.queryByRole('region', { name: 'Member view' })).toBeNull()
  })
})

describe('the pills on phones', () => {
  const pills = () =>
    Array.from(document.querySelectorAll('header section'), (el) => el.textContent ?? '')

  it('say every mode Starr is in, and nothing without one', async () => {
    const switchedFrom = { displayName: 'Lena', totpEnabled: true }
    for (const [me, expected] of [
      [LOCKED_MEMBER, []],
      [UNLOCKED_MEMBER, ['Private']],
      [{ ...LOCKED_MEMBER, switchedFrom }, ['Member view']],
      [{ ...UNLOCKED_MEMBER, switchedFrom }, ['Member view', 'Private']],
    ] as const) {
      serve(me)
      const { unmount } = renderWithProviders(<AppShell variant="member" />)
      await screen.findAllByRole('button', { name: /Cara/ })
      expect(pills()).toEqual(expected.map((name) => expect.stringContaining(name)))
      unmount()
    }
  })

  it('close the private area', async () => {
    serve(UNLOCKED_MEMBER)
    api.PUT.mockResolvedValue(ok({ ...LOCKED_MEMBER }))
    renderWithProviders(<AppShell variant="member" />)
    const pill = await waitFor(() => {
      const found = document.querySelectorAll<HTMLElement>('header section')
      expect(found).toHaveLength(1)
      return found[0]!
    })
    fireEvent.click(within(pill).getByRole('button', { name: /Close/ }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/auth/private', { body: { unlocked: false } }),
    )
  })
})

describe('the sheet behind "More"', () => {
  const attention = (wishlist: boolean, albumNotes: boolean) => ({
    total: 3,
    wishlist,
    albumNotes,
    sections: { decide: 3, fix: 0, paused: 0, setup: 0 },
    items: [],
  })
  const entries = (nav: HTMLElement) =>
    within(nav)
      .getAllByRole('group')
      .map((group) => [
        document.getElementById(group.getAttribute('aria-labelledby') ?? '')?.textContent ??
          group.getAttribute('aria-label'),
        ...within(group)
          .getAllByRole('link')
          .map((a) => [a.textContent, a.getAttribute('href')]),
      ])

  it('has what the sidebar has, for every setup', async () => {
    for (const [wishlist, albumNotes] of [
      [false, false],
      [true, false],
      [false, true],
      [true, true],
    ] as const) {
      serve(ADMIN, { '/api/v1/admin/attention': attention(wishlist, albumNotes) })
      const { unmount } = renderWithProviders(<AppShell variant="admin" />, {
        path: '/admin/inbox',
      })
      const [sidebar] = await screen.findAllByRole('navigation', { name: 'Administration' })
      await waitFor(() =>
        expect(
          within(sidebar!).getByRole('link', { name: 'Inbox' }).getAttribute('aria-describedby'),
        ).toBeTruthy(),
      )
      const wanted = entries(sidebar!)
      expect(JSON.stringify(wanted).includes('/admin/wishlist')).toBe(wishlist)
      expect(JSON.stringify(wanted).includes('/admin/album-notes')).toBe(albumNotes)
      fireEvent.click(screen.getByRole('button', { name: 'More admin pages' }))
      const sheet = await screen.findByRole('dialog', { name: 'Administration' })
      expect(entries(within(sheet).getByRole('navigation'))).toEqual(wanted)
      const inbox = within(sheet).getByRole('link', { name: 'Inbox' })
      const count = document.getElementById(inbox.getAttribute('aria-describedby') ?? '')
      expect(count?.textContent).toBe('3 items need you')
      unmount()
    }
  })

  function admin(path: string) {
    serve(ADMIN)
    const page = { element: <AppShell variant="admin" /> }
    const router = createMemoryRouter(
      [
        { path: '/before', element: null },
        { path: '*', ...page },
      ],
      { initialEntries: ['/before', path] },
    )
    render(
      <QueryClientProvider
        client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
      >
        <RouterProvider router={router} />
      </QueryClientProvider>,
    )
    return router
  }
  const open = async () => {
    const more = await screen.findByRole('button', { name: 'More admin pages' })
    // Tapped twice in a hurry it is one step.
    act(() => {
      more.click()
      more.click()
    })
    await screen.findByRole('dialog')
    expect(more.getAttribute('aria-expanded')).toBe('true')
    return more
  }
  const closed = async (more: HTMLElement) => {
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    await waitFor(() => expect(document.activeElement).toBe(more))
    expect(more.getAttribute('aria-expanded')).toBe('false')
  }

  it('closes with Back and with Escape, which both leave the page as it was', async () => {
    const router = admin('/admin/media/services?q=a')
    let more = await open()
    act(() => void router.navigate(-1))
    await closed(more)
    expect(router.state.location.pathname + router.state.location.search).toBe(
      '/admin/media/services?q=a',
    )
    more = await open()
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' })
    await closed(more)
    expect(router.state.location.search).toBe('?q=a')
    // Nothing of it is left behind: Back leaves the page.
    act(() => void router.navigate(-1))
    await waitFor(() => expect(router.state.location.pathname).toBe('/before'))
  })

  it('goes with the page chosen in it, and Back does not open it again', async () => {
    const router = admin('/admin/inbox')
    await open()
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('link', { name: 'Categories' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(router.state.location.pathname).toBe('/admin/media/categories')
    act(() => void router.navigate(-1))
    await waitFor(() => expect(router.state.location.pathname).toBe('/admin/inbox'))
    expect(screen.queryByRole('dialog')).toBeNull()
  })
})

describe('document.title', () => {
  it('names the page, and stays neutral in the private area', async () => {
    serve(UNLOCKED_MEMBER)
    renderWithProviders(<AppShell variant="member" />, { path: '/requests' })
    await waitFor(() => expect(document.title).toBe('Requests · Starr'))
  })

  it('says only "Starr" inside the private area', async () => {
    serve(UNLOCKED_MEMBER)
    renderWithProviders(<AppShell variant="member" />, { path: '/private/scenes/abc' })
    await screen.findAllByRole('button', { name: /Cara/ })
    await waitFor(() => expect(document.title).toBe('Starr'))
  })
})

describe('old admin routes', () => {
  it('replace the old entry on a first load too (bookmark, email link)', async () => {
    const router = createMemoryRouter(
      [
        { path: '/start', element: <p>start</p> },
        { path: '/admin/needs-you', element: <LegacyRedirect /> },
        { path: '/admin/inbox', element: <p>inbox</p> },
      ],
      { initialEntries: ['/start', '/admin/needs-you?open=3'], initialIndex: 1 },
    )
    render(
      <QueryClientProvider client={new QueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    )
    expect(await screen.findByText('inbox')).toBeTruthy()
    expect(router.state.location.search).toBe('?open=3')
    await act(() => router.navigate(-1))
    await waitFor(() => expect(router.state.location.pathname).toBe('/start'))
  })

  it('redirect with replace and keep the query', async () => {
    const router = createMemoryRouter(
      [
        { path: '/start', element: <p>start</p> },
        { path: '/admin/runs', element: <LegacyRedirect /> },
        { path: '/admin/system/runs', element: <p>runs</p> },
      ],
      { initialEntries: ['/start'] },
    )
    render(
      <QueryClientProvider client={new QueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    )
    expect(await screen.findByText('start')).toBeTruthy()
    await act(() => router.navigate('/admin/runs?run=4'))
    expect(await screen.findByText('runs')).toBeTruthy()
    expect(router.state.location.pathname).toBe('/admin/system/runs')
    expect(router.state.location.search).toBe('?run=4')
    // Replaced, not pushed: Back leaves the old URL behind.
    await act(() => router.navigate(-1))
    await waitFor(() => expect(router.state.location.pathname).toBe('/start'))
  })
})

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import i18n from 'i18next'
import { useLocation } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { MyRequest, TitleDetails } from '@/api/discover'
import type { Follow } from '@/api/follows'
import { DetailViewHost } from '@/components/DetailView'
import { loadLanguage } from '@/lib/language'
import { expectFocusNotOnBody } from '@/test/focus'
import { fail, ok, renderWithProviders } from '@/test/render'

import RequestsPage from './RequestsPage'

const api = vi.hoisted(() => ({ POST: vi.fn(), GET: vi.fn(), DELETE: vi.fn(), PUT: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

type Journey = MyRequest['items'][number]['journey']
type Step = Journey['steps'][number]

/** A journey that stands at `step`, as the server sends it to members. */
const at = (step: Step['step'], more: Partial<Step> = {}): Journey => ({
  steps: [
    { step: 'requested', status: 'done' },
    { step, status: 'current', ...more },
  ],
})

const JOURNEY: Record<MyRequest['state'], Journey> = {
  pending_approval: at('awaiting_approval'),
  approved: at('coming'),
  submitted: at('coming'),
  in_progress: at('coming'),
  partially_available: at('ready'),
  available: at('ready', { status: 'done' }),
  failed: at('coming', { status: 'failed', note: 'admin_told' }),
  rejected: at('declined', { status: 'failed' }),
  cancelled: at('withdrawn', { status: 'ended' }),
  revoked: at('revoked', { status: 'failed' }),
  removed: at('removed', { status: 'ended', note: 'request_again' }),
}

type ItemPatch = Omit<MyRequest['items'][number], 'journey'> &
  Partial<Pick<MyRequest['items'][number], 'journey'>>

function request(
  id: number,
  title: string,
  { items, ...patch }: Partial<Omit<MyRequest, 'items'>> & { items?: ItemPatch[] } = {},
): MyRequest {
  return {
    id,
    kind: 'movie',
    titleId: String(id),
    title,
    year: 2010,
    poster: null,
    category: 'movies',
    state: 'pending_approval',
    rejectReason: null,
    follow: false,
    canWithdraw: false,
    canCancel: false,
    canHide: false,
    hidden: false,
    createdAt: '2026-11-01T12:00:00Z',
    updatedAt: '2026-11-01T12:00:00Z',
    items: (items ?? [{ season: null, state: patch.state ?? 'pending_approval' }]).map((item) => ({
      journey: JOURNEY[item.state],
      ...item,
    })),
    openIn: [],
    ...patch,
  }
}

const MINE = [
  request(1, 'Inception', { canWithdraw: true }),
  request(2, 'Dune', { state: 'in_progress', items: [{ state: 'in_progress', progress: 0.42 }] }),
  request(3, 'Cats', { state: 'rejected', rejectReason: 'Not on our server, sorry' }),
  request(4, 'Game of Thrones', {
    kind: 'series',
    category: 'series',
    state: 'partially_available',
    follow: true,
    items: [
      { season: 1, state: 'available' },
      { season: 2, state: 'in_progress', progress: 0.5 },
    ],
  }),
  request(5, 'Tenet', { state: 'failed' }),
]

const OPEN_IN: MyRequest['openIn'] = [
  { service: 'jellyfin', name: 'Kino', url: 'https://watch.example.com/v' },
]

const FOLLOWS: Follow[] = [
  {
    id: 7,
    kind: 'series',
    titleId: '1396',
    title: 'Breaking Bad',
    year: 2008,
    poster: null,
    category: 'series',
    seasonsThrough: 5,
    createdAt: '2026-10-01T12:00:00Z',
    checkedAt: null,
  },
]

/** Answer each GET by path, as the API would. */
function serve(requests: MyRequest[], follows: Follow[] = FOLLOWS) {
  api.GET.mockImplementation((path: string) =>
    Promise.resolve(
      ok(path === '/api/v1/follows' ? follows : path === '/api/v1/album-notes' ? [] : requests),
    ),
  )
}

function Search() {
  return <output data-testid="search">{useLocation().search}</output>
}

function search() {
  return screen.getByTestId('search').textContent
}

function titles() {
  return screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent)
}

/** The page's section headings (without "Following"). */
function sections() {
  return screen
    .getAllByRole('heading', { level: 2 })
    .map((h) => h.textContent)
    .filter((t) => t !== 'Following')
}

/** Open the collapsed "Closed" section. */
function openClosed() {
  fireEvent.click(screen.getByRole('button', { name: /^Closed/ }))
}

function row(title: string) {
  return screen.getByRole('heading', { name: new RegExp(title) }).closest('li') as HTMLElement
}

/** The row's menu, opened by keyboard; its entries. */
async function openMenu(title: string) {
  fireEvent.keyDown(within(row(title)).getByRole('button', { name: `More for ${title}` }), {
    key: 'Enter',
  })
  return within(await screen.findByRole('menu')).getAllByRole('menuitem')
}

/** What the row's menu offers; closed again. */
async function offered(title: string) {
  const entries = (await openMenu(title)).map((entry) => entry.textContent)
  fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' })
  await waitFor(() => expect(screen.queryByRole('menu')).toBeNull())
  return entries
}

async function choose(title: string, entry: string) {
  fireEvent.click((await openMenu(title)).find((e) => e.textContent === entry) as HTMLElement)
}

describe('Requests page', () => {
  beforeEach(() => {
    api.GET.mockReset()
    api.POST.mockReset()
    api.DELETE.mockReset()
    serve(MINE)
  })

  it('says in one word where each request is, and more only where there is more', async () => {
    serve([
      ...MINE,
      request(6, 'Arrival', {
        state: 'submitted',
        items: [{ state: 'submitted', journey: at('coming', { note: 'takes_longer' }) }],
      }),
      request(7, 'Verity', { state: 'available' }),
    ])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Inception/ })
    const said = (title: string) => {
      const cell = row(title).querySelector('[data-state-cell]') as HTMLElement
      return Array.from(cell.children, (el) => el.textContent)
    }
    expect(said('Inception')).toEqual(['Requested', 'Waiting for approval'])
    expect(said('Dune')).toEqual(['Coming'])
    expect(said('Arrival')).toEqual([
      'Coming',
      "Takes a little longer. You don't have to do anything.",
    ])
    expect(said('Tenet')).toEqual(['Failed', "It didn't work out. Your admin has been told."])
    expect(said('Verity')).toEqual(['There'])
    expect(said('Game of Thrones')).toEqual(['There', 'Season 2: Coming'])
    expect(within(row('Game of Thrones')).getByText('Seasons 1, 2')).toBeTruthy()
    expect(within(row('Game of Thrones')).getByText('Following new seasons')).toBeTruthy()
    // No percentage, no step, no bar.
    expect(document.body.textContent).not.toMatch(/%|step \d/)
    expect(document.querySelector('.beads')).toBeNull()
    // Closed starts collapsed; opened it shows the reason.
    expect(screen.queryByRole('heading', { name: /Cats/ })).toBeNull()
    openClosed()
    expect(said('Cats')).toEqual(['Declined', 'Reason: Not on our server, sorry'])
  })

  it('has "Open" as the one button of a row and the rest in its menu', async () => {
    serve([
      request(1, 'Inception', { canWithdraw: true }),
      request(6, 'Arrival', { state: 'submitted', canCancel: true }),
      request(7, 'Verity', { state: 'available', canHide: true, openIn: OPEN_IN }),
      request(8, 'Dune', { state: 'submitted' }),
    ])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Inception/ })
    const following = await screen.findByRole('region', { name: 'Following' })
    await within(following).findByRole('heading', { name: /Breaking Bad/ })
    const actions = (title: string) => row(title).querySelector('[data-actions]') as HTMLElement
    for (const item of ['Inception', 'Arrival', 'Verity', 'Dune', 'Breaking Bad'].map(row)) {
      // The same 48 × 72 slot everywhere, whatever the section or the cover's shape.
      const slot = item.querySelector('[data-thumb]') as HTMLElement
      expect(slot.className).toContain('h-18')
      expect(slot.className).toContain('w-12')
      // The menu's place is kept in every row; rows are of equal rank, so never gold.
      expect(item.querySelector('[data-actions] [data-menu-slot]')).not.toBeNull()
      expect(item.querySelector('[data-actions] [class*="bg-polaris"]')).toBeNull()
    }
    const open = within(actions('Verity')).getByRole('link', { name: 'Open Verity in Kino' })
    expect(open.textContent).toBe('Open')
    expect(open.getAttribute('href')).toBe('https://watch.example.com/v')
    expect(within(actions('Inception')).queryByRole('link')).toBeNull()
    expect(await offered('Inception')).toEqual(['Withdraw'])
    expect(await offered('Arrival')).toEqual(['Cancel request'])
    expect(await offered('Verity')).toEqual(['Hide'])
    // Nothing to offer: no menu that opens empty.
    expect(within(actions('Dune')).queryByRole('button')).toBeNull()
  })

  it('opens the menu by touch too, and closes it with the focus back on its button', async () => {
    serve([request(1, 'Inception', { canWithdraw: true })])
    renderWithProviders(<RequestsPage />)
    const more = await screen.findByRole('button', { name: 'More for Inception' })
    fireEvent.pointerDown(more, { button: 0, ctrlKey: false, pointerType: 'touch' })
    const menu = await screen.findByRole('menu', { name: 'More for Inception' })
    fireEvent.keyDown(menu, { key: 'Escape' })
    await waitFor(() => expect(document.activeElement).toBe(more))
    expect(api.POST).not.toHaveBeenCalled()
  })

  it('keeps a request with a part that is there and one that failed with what is there', async () => {
    serve([
      request(5, 'Game of Thrones', {
        kind: 'series',
        category: 'series',
        state: 'failed',
        openIn: OPEN_IN,
        items: [
          { season: 1, state: 'available' },
          { season: 2, state: 'failed' },
        ],
      }),
    ])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Game of Thrones/ })
    expect(sections()).toEqual(['There, 1'])
    const item = within(row('Game of Thrones'))
    expect(
      item.getByText("Season 2: Failed · It didn't work out. Your admin has been told."),
    ).toBeTruthy()
    expect(item.getByRole('link', { name: 'Open Game of Thrones in Kino' })).toBeTruthy()
  })

  it('still says a part was declined when the member took back the rest', async () => {
    serve([
      request(5, 'Game of Thrones', {
        kind: 'series',
        category: 'series',
        state: 'cancelled',
        items: [
          { season: 1, state: 'rejected' },
          { season: 2, state: 'cancelled' },
        ],
      }),
    ])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('button', { name: /^Closed/ })
    openClosed()
    expect(within(row('Game of Thrones')).getByText('Season 1: Declined')).toBeTruthy()
  })

  it('says how many tracks of an album are missing', async () => {
    const partly = (id: number, title: string, tracks?: { have: number; total: number }) =>
      request(id, 'The Placeholders', {
        kind: 'artist',
        category: 'music',
        state: 'partially_available',
        items: [
          {
            album: { id: title, title },
            state: 'partially_available',
            journey: at('ready', { note: 'partly_ready', tracks }),
          },
        ],
      })
    serve([partly(9, 'First Light', { have: 11, total: 12 }), partly(10, 'Still Water')])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /First Light/ })
    expect(sections()).toEqual(['There, 2'])
    expect(within(row('First Light')).getByText('1 track still missing')).toBeTruthy()
    // Not known: without a number.
    expect(within(row('Still Water')).getByText('Part of it is still missing')).toBeTruthy()
  })

  it('names the albums of a music request that are not where the others are', async () => {
    serve([
      request(9, 'Radiohead', {
        kind: 'artist',
        category: 'music',
        poster: 'b1392450-e666-3926-a536-22c65f834433',
        state: 'partially_available',
        items: [
          { album: { id: 'ok', title: 'OK Computer', year: 1997 }, state: 'available' },
          {
            album: { id: 'pool', title: 'A Moon Shaped Pool' },
            state: 'submitted',
            journey: at('coming', { note: 'not_found_yet' }),
          },
        ],
      }),
    ])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Radiohead/ })
    expect(within(row('Radiohead')).getByText('There')).toBeTruthy()
    expect(
      within(row('Radiohead')).getByText(
        'A Moon Shaped Pool: Coming · Not found yet. Starr keeps looking.',
      ),
    ).toBeTruthy()
    const cover = row('Radiohead').querySelector('img')
    expect(cover?.getAttribute('src')).toBe(
      '/api/v1/images/caa/500/b1392450-e666-3926-a536-22c65f834433',
    )
    expect(cover?.parentElement?.className).toContain('aspect-square')
  })

  it('opens the album of a one-album request, named by the album', async () => {
    serve([
      request(9, 'Radiohead', {
        kind: 'artist',
        titleId: 'a74b1b7f-71a5-4011-9441-d0b5e4122711',
        category: 'music',
        poster: 'b1392450-e666-3926-a536-22c65f834433',
        items: [
          {
            album: { id: 'b1392450-e666-3926-a536-22c65f834433', title: 'OK Computer', year: 1997 },
            state: 'pending_approval',
          },
        ],
      }),
    ])
    renderWithProviders(<RequestsPage />)
    const link = await screen.findByRole('link', { name: 'OK Computer (1997)' })
    expect(link.getAttribute('href')).toBe('/?title=album-b1392450-e666-3926-a536-22c65f834433')
    // The artist is named beside it and opens the artist.
    const item = link.closest('li') as HTMLElement
    expect(within(item).getByRole('link', { name: 'Radiohead' }).getAttribute('href')).toBe(
      '/?title=artist-a74b1b7f-71a5-4011-9441-d0b5e4122711',
    )
  })

  it('heads the status card of a one-album request with the album, the artist after it', async () => {
    serve([
      request(9, 'Radiohead', {
        kind: 'artist',
        category: 'music',
        items: [{ album: { id: 'ok', title: 'OK Computer' }, state: 'pending_approval' }],
      }),
    ])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /OK Computer/ })
    fireEvent.click(within(row('OK Computer')).getByRole('button', { name: 'Requested' }))
    const card = screen.getByRole('dialog', { name: 'Status of OK Computer · Radiohead' })
    expect(within(card).getByText('OK Computer · Radiohead')).toBeTruthy()
  })

  it('heads the status card of a request of several albums with the artist', async () => {
    serve([
      request(9, 'Radiohead', {
        kind: 'artist',
        category: 'music',
        items: [
          { album: { id: 'ok', title: 'OK Computer' }, state: 'pending_approval' },
          { album: { id: 'pool', title: 'A Moon Shaped Pool' }, state: 'pending_approval' },
        ],
      }),
    ])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Radiohead/ })
    fireEvent.click(within(row('Radiohead')).getByRole('button', { name: 'Requested' }))
    const card = screen.getByRole('dialog', { name: 'Status of Radiohead · Artist' })
    expect(within(card).getByRole('heading', { name: 'OK Computer' })).toBeTruthy()
    expect(within(card).getByRole('heading', { name: 'A Moon Shaped Pool' })).toBeTruthy()
  })

  it('links every album of a request of several to its own page', async () => {
    const album = (id: string, title: string) => ({ album: { id, title } })
    serve([
      request(10, 'Björk', {
        kind: 'artist',
        titleId: 'bjork',
        category: 'music',
        state: 'pending_approval',
        items: [
          { ...album('h', 'Homogenic'), state: 'pending_approval' },
          { ...album('v', 'Vespertine'), state: 'pending_approval' },
        ],
      }),
      request(9, 'Radiohead', {
        kind: 'artist',
        titleId: 'radiohead',
        category: 'music',
        state: 'partially_available',
        items: [
          { ...album('ok', 'OK Computer'), state: 'available' },
          { ...album('pool', 'A Moon Shaped Pool'), state: 'submitted' },
        ],
      }),
      request(11, 'Portishead', {
        kind: 'artist',
        titleId: 'portishead',
        category: 'music',
        state: 'in_progress',
        items: [
          { ...album('dummy', 'Dummy'), state: 'in_progress', progress: 0.4 },
          { ...album('third', 'Third'), state: 'submitted' },
        ],
      }),
    ])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Björk/ })
    // Albums on their way in different states: each named (and linked) once, with its state.
    expect(within(row('Portishead')).getAllByRole('link', { name: 'Dummy' })).toHaveLength(1)
    expect(within(row('Portishead')).getAllByRole('link', { name: 'Third' })).toHaveLength(1)
    // The artist's name opens the artist; each album its album.
    expect(
      within(row('Björk')).getByRole('link', { name: 'Björk (2010)' }).getAttribute('href'),
    ).toBe('/?title=artist-bjork')
    for (const [title, id] of [
      ['Homogenic', 'h'],
      ['Vespertine', 'v'],
    ]) {
      expect(within(row('Björk')).getByRole('link', { name: title }).getAttribute('href')).toBe(
        `/?title=album-${id}`,
      )
    }
    expect(
      within(row('Radiohead')).getByRole('link', { name: 'OK Computer' }).getAttribute('href'),
    ).toBe('/?title=album-ok')
  })

  it('has one link per request with a readable name', async () => {
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Inception/ })
    const links = within(row('Inception')).getAllByRole('link')
    expect(links).toHaveLength(1)
    expect(links[0]?.getAttribute('href')).toBe('/?title=movie-1')
    expect(screen.getByRole('link', { name: 'Inception (2010)' })).toBe(links[0])
    expect(screen.queryByRole('button', { name: /Details for/ })).toBeNull()
  })

  it('groups by phase with jump links, and filters the type in the URL', async () => {
    renderWithProviders(
      <>
        <RequestsPage />
        <Search />
      </>,
      { path: '/requests' },
    )
    await screen.findByRole('heading', { name: /Inception/ })
    expect(sections()).toEqual(['On its way, 3', 'There, 1', 'Closed, 1'])
    // Failed counts as on its way (requestFilters.ts); closed rows wait behind their toggle.
    expect(titles()).toEqual([
      'Inception (2010)',
      'Tenet (2010)',
      'Dune (2010)',
      'Game of Thrones (2010)',
    ])
    const jump = screen.getByRole('navigation', { name: 'Jump to a group' })
    expect(
      within(jump)
        .getAllByRole('link')
        .map((l) => l.textContent),
    ).toEqual(['3 on its way', '1 there', '1 closed'])
    // Jumping to "Closed" opens it and moves focus to its toggle.
    fireEvent.click(within(jump).getByRole('link', { name: '1 closed' }))
    const toggle = screen.getByRole('button', { name: /^Closed/ })
    expect(toggle.getAttribute('aria-expanded')).toBe('true')
    expect(document.activeElement).toBe(toggle)
    expect(screen.getByRole('heading', { name: /Cats/ })).toBeTruthy()
    // Filters: only the type, in the URL.
    expect(screen.queryByRole('group', { name: 'Show requests' })).toBeNull()
    const categories = screen.getByRole('group', { name: 'Category' })
    fireEvent.click(within(categories).getByRole('button', { name: /^Series/ }))
    expect(search()).toBe('?category=series')
    expect(titles()).toEqual(['Game of Thrones (2010)'])
    fireEvent.click(within(categories).getByRole('button', { name: /^All/ }))
    expect(search()).toBe('')
  })

  it('keeps the type filter after a reload', async () => {
    renderWithProviders(<RequestsPage />, { path: '/requests?category=series' })
    await screen.findByRole('heading', { name: /Game of Thrones/ })
    expect(titles()).toEqual(['Game of Thrones (2010)'])
    const categories = screen.getByRole('group', { name: 'Category' })
    expect(
      within(categories)
        .getByRole('button', { name: /^Series/ })
        .getAttribute('aria-pressed'),
    ).toBe('true')
  })

  it('opens "Closed" for a closed request a notification points to; the toggle still works', async () => {
    renderWithProviders(<RequestsPage />, { path: '/requests?request=3' })
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole('link', { name: 'Cats (2010)' })),
    )
    const toggle = screen.getByRole('button', { name: /^Closed/ })
    fireEvent.click(toggle)
    expect(toggle.getAttribute('aria-expanded')).toBe('false')
    expect(screen.queryByRole('heading', { name: /Cats/ })).toBeNull()
  })

  it('ignores an old ?state= link and shows everything', async () => {
    renderWithProviders(<RequestsPage />, { path: '/requests?state=closed' })
    await screen.findByRole('heading', { name: /Inception/ })
    expect(titles()).toHaveLength(4)
  })

  it('says when a request was withdrawn', async () => {
    serve([
      request(4, 'Cats', {
        state: 'cancelled',
        items: [
          {
            state: 'cancelled',
            journey: at('withdrawn', { status: 'ended', at: '2026-10-16T10:00:00Z' }),
          },
        ],
      }),
    ])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('button', { name: /^Closed/ })
    openClosed()
    expect(within(row('Cats')).getByText(/^You withdrew it on Oct 16/)).toBeTruthy()
  })

  it('highlights and focuses the request a notification points to', async () => {
    renderWithProviders(<RequestsPage />, { path: '/requests?request=2' })
    await screen.findByRole('heading', { name: /Dune/ })
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole('link', { name: 'Dune (2010)' })),
    )
    expect(row('Dune').getAttribute('data-highlighted')).toBe('true')
    expect(row('Inception').hasAttribute('data-highlighted')).toBe(false)
  })

  it('focuses the highlighted row once, not again after a filter change', async () => {
    renderWithProviders(<RequestsPage />, { path: '/requests?request=2' })
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole('link', { name: 'Dune (2010)' })),
    )
    const categories = screen.getByRole('group', { name: 'Category' })
    const series = within(categories).getByRole('button', { name: /^Series/ })
    act(() => series.focus())
    fireEvent.click(series)
    const all = within(categories).getByRole('button', { name: /^All/ })
    act(() => all.focus())
    fireEvent.click(all)
    await screen.findByRole('link', { name: 'Dune (2010)' })
    expect(document.activeElement).toBe(all)
  })

  it('leaves focus to the detail overlay while it is open over the row', async () => {
    renderWithProviders(<RequestsPage />, { path: '/requests?request=2&title=movie-2' })
    await screen.findByRole('link', { name: 'Dune (2010)' })
    expect(row('Dune').getAttribute('data-highlighted')).toBe('true')
    expect(document.activeElement).not.toBe(screen.getByRole('link', { name: 'Dune (2010)' }))
  })

  it('opens the title’s details from the poster and the title', async () => {
    const details: TitleDetails = {
      kind: 'movie',
      id: '1',
      category: 'movies',
      title: 'Inception',
      originalTitle: 'Inception',
      year: 2010,
      overview: 'A thief who steals corporate secrets.',
      poster: null,
      backdrop: null,
      genres: [],
      rating: null,
      voteCount: 0,
      trailer: null,
      status: 'available',
      requestedByMe: true,
      journeys: [],
      seasons: [],
      openIn: [{ service: 'jellyfin', name: 'Kino', url: 'https://watch.example.com/x' }],
      requestable: true,
      networks: [],
      cast: [],
      crew: [],
      watchProviders: [],
      details: { originalLanguage: 'en', companies: [], externalIds: {} },
      attributions: [],
    }
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(
        ok(
          path === '/api/v1/follows' || path === '/api/v1/album-notes'
            ? []
            : path === '/api/v1/titles/{kind}/{id}'
              ? details
              : MINE,
        ),
      ),
    )
    renderWithProviders(
      <>
        <RequestsPage />
        <DetailViewHost />
      </>,
    )
    fireEvent.click(await screen.findByRole('link', { name: 'Inception (2010)' }))
    const dialog = await screen.findByRole('dialog', { name: 'Inception' })
    expect(within(dialog).getByRole('link', { name: 'Open in Jellyfin' })).toBeTruthy()
  })

  it('withdraws a pending request', async () => {
    api.POST.mockResolvedValueOnce(ok({ ...MINE[0], state: 'cancelled', canWithdraw: false }))
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Inception/ })
    await choose('Inception', 'Withdraw')
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/requests/{id}/withdraw', {
        params: { path: { id: 1 } },
      }),
    )
  })

  it('offers to withdraw a request whose other parts are already finished', async () => {
    serve([
      request(9, 'Severance', {
        kind: 'series',
        category: 'series',
        canWithdraw: true,
        canCancel: true,
        items: [
          { season: 1, state: 'rejected' },
          { season: 2, state: 'pending_approval' },
        ],
      }),
    ])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Severance/ })
    expect(await offered('Severance')).toEqual(['Withdraw'])
  })

  it('cancels an approved request only after confirming', async () => {
    serve([request(8, 'Verity', { state: 'submitted', canCancel: true })])
    api.POST.mockResolvedValueOnce(ok({ state: 'cancelled' }))
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Verity/ })
    await choose('Verity', 'Cancel request')
    const dialog = await screen.findByRole('dialog', { name: 'Cancel Verity?' })
    expect(within(dialog).getByText(/Nothing is deleted/)).toBeTruthy()
    expect(api.POST).not.toHaveBeenCalled()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Keep it' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(api.POST).not.toHaveBeenCalled()

    // The focus is back where the dialog was opened from.
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole('button', { name: 'More for Verity' })),
    )
    await choose('Verity', 'Cancel request')
    const again = await screen.findByRole('dialog', { name: 'Cancel Verity?' })
    fireEvent.click(within(again).getByRole('button', { name: 'Cancel request' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/requests/{id}/cancel', {
        params: { path: { id: 8 } },
      }),
    )
  })

  it('hides finished requests and shows them again with "Show hidden"', async () => {
    serve([
      request(9, 'Cats', { state: 'revoked', canHide: true, revokeReason: 'Not on this server' }),
    ])
    api.PUT.mockResolvedValueOnce(ok({ hidden: true }))
    renderWithProviders(<RequestsPage />)
    fireEvent.click(await screen.findByRole('button', { name: /^Closed/ }))
    expect(await screen.findByText('Revoked by an admin. Reason: Not on this server')).toBeTruthy()
    expect(within(row('Cats')).getByText('Revoked')).toBeTruthy()
    await choose('Cats', 'Hide')
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/requests/{id}/hidden', {
        params: { path: { id: 9 } },
        body: { hidden: true },
      }),
    )
    expect(api.GET).toHaveBeenCalledWith('/api/v1/requests', {
      params: { query: { hidden: false } },
    })
    serve([request(9, 'Cats', { state: 'revoked', canHide: true, hidden: true })])
    const toggle = screen.getByRole('switch', { name: 'Show hidden' })
    fireEvent.click(toggle)
    // The list stays until the new one is there, and with it the switch and its focus.
    await waitFor(() => expect(toggle.getAttribute('aria-checked')).toBe('true'))
    expect(toggle.isConnected).toBe(true)
    await waitFor(() =>
      expect(api.GET).toHaveBeenCalledWith('/api/v1/requests', {
        params: { query: { hidden: true } },
      }),
    )
    expect(await screen.findByText('Hidden')).toBeTruthy()
    // The row's own "Show again" (the section stays open while the list reloads).
    expect(await offered('Cats')).toEqual(['Show again'])
  })

  it('moves focus on to the next section after hiding its last row', async () => {
    const tenet = request(3, 'Tenet', { state: 'available', canHide: true })
    const cats = request(9, 'Cats', { state: 'revoked', canHide: true })
    serve([tenet, cats])
    api.PUT.mockResolvedValueOnce(ok({ hidden: true }))
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('button', { name: /^Closed/ })
    openClosed()
    serve([cats])
    await choose('Tenet', 'Hide')
    await waitFor(() => expect(screen.queryByRole('heading', { name: /Tenet/ })).toBeNull())
    expect(document.activeElement).toBe(screen.getByRole('button', { name: /^Closed/ }))
    expectFocusNotOnBody()
  })

  it('moves focus to the next request after hiding one', async () => {
    const cats = request(9, 'Cats', { state: 'revoked', canHide: true })
    const dune = request(2, 'Dune', { state: 'cancelled', canHide: true })
    serve([cats, dune])
    api.PUT.mockResolvedValueOnce(ok({ hidden: true }))
    renderWithProviders(<RequestsPage />)
    fireEvent.click(await screen.findByRole('button', { name: /^Closed/ }))
    await screen.findByRole('heading', { name: /Cats/ })
    serve([dune])
    await choose('Cats', 'Hide')
    await waitFor(() => expect(screen.queryByRole('heading', { name: /Cats/ })).toBeNull())
    expect(row('Dune').contains(document.activeElement)).toBe(true)
    expectFocusNotOnBody()
  })

  it('sends a withdrawal at once; the row then goes, and opens its place under "Closed"', async () => {
    const cats = MINE[2] as MyRequest
    serve([request(1, 'Inception', { canWithdraw: true }), cats])
    api.POST.mockResolvedValueOnce(ok({ state: 'cancelled' }))
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('button', { name: /^Closed/ })
    openClosed()
    serve([request(1, 'Inception', { state: 'cancelled' }), cats])
    await choose('Inception', 'Withdraw')
    await waitFor(() => expect(api.POST).toHaveBeenCalledTimes(1))
    // It was the only one on its way: the section goes with it, and nobody hears of either.
    await waitFor(() =>
      expect(document.getElementById('requests-active')?.hasAttribute('inert')).toBe(true),
    )
    expect(screen.getAllByRole('heading', { name: /Inception/ })).toHaveLength(1)
    expect(row('Inception').closest('section')?.id).toBe('requests-closed')
    await waitFor(() => expect(document.getElementById('requests-active')).toBeNull())
    expectFocusNotOnBody()
  })

  it('closes "Closed" with its rows out of reach, then gone, and opens it at once by a jump', async () => {
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('button', { name: /^Closed/ })
    openClosed()
    const cats = row('Cats')
    openClosed()
    expect(screen.queryByRole('heading', { name: /Cats/ })).toBeNull()
    expect(cats.closest('[inert]')).not.toBeNull()
    await waitFor(() => expect(cats.isConnected).toBe(false))
    fireEvent.click(screen.getByRole('link', { name: /\d+ closed$/i }))
    expect(row('Cats').closest('[data-moving]')).toBeNull()
  })

  it('brings a follow back when ending it did not work', async () => {
    api.DELETE.mockResolvedValueOnce(fail('internal', 500))
    renderWithProviders(<RequestsPage />)
    const stop = await screen.findByRole('button', { name: 'Stop following Breaking Bad' })
    fireEvent.click(stop)
    await waitFor(() => expect(api.DELETE).toHaveBeenCalled())
    await waitFor(() => expect(row('Breaking Bad').hasAttribute('inert')).toBe(false))
    expect(screen.getByRole('button', { name: 'Stop following Breaking Bad' })).toBeTruthy()
  })

  it('moves focus on when a follow is ended', async () => {
    api.DELETE.mockResolvedValueOnce(ok(undefined, 204))
    renderWithProviders(<RequestsPage />)
    const stop = await screen.findByRole('button', { name: 'Stop following Breaking Bad' })
    stop.focus()
    serve(MINE, [])
    fireEvent.click(stop)
    expect(await screen.findByText(/don’t follow anything yet/)).toBeTruthy()
    expectFocusNotOnBody()
  })

  it('points to Discover while there are none', async () => {
    serve([], [])
    renderWithProviders(<RequestsPage />)
    expect(await screen.findByText('No requests yet')).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Go to Discover' }).getAttribute('href')).toBe('/')
  })

  it('adds "Following" only once the requests are there, so nothing below jumps', async () => {
    let release: (value: unknown) => void = () => undefined
    api.GET.mockImplementation((path: string) =>
      path === '/api/v1/requests'
        ? new Promise((resolve) => {
            release = resolve
          })
        : Promise.resolve(ok(path === '/api/v1/album-notes' ? [] : FOLLOWS)),
    )
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('list', { name: /Loading/ })
    expect(screen.queryByRole('region', { name: 'Following' })).toBeNull()
    act(() => release(ok([])))
    expect(await screen.findByRole('region', { name: 'Following' })).toBeTruthy()
  })

  it('lists follows with unfollow', async () => {
    api.DELETE.mockResolvedValueOnce(ok(undefined, 204))
    renderWithProviders(<RequestsPage />)
    const following = await screen.findByRole('region', { name: 'Following' })
    expect(await within(following).findByRole('heading', { name: /Breaking Bad/ })).toBeTruthy()
    expect(within(following).getByText('New seasons after season 5')).toBeTruthy()
    fireEvent.click(within(following).getByRole('button', { name: 'Stop following Breaking Bad' }))
    await waitFor(() =>
      expect(api.DELETE).toHaveBeenCalledWith('/api/v1/follows/{id}', {
        params: { path: { id: 7 } },
      }),
    )
  })

  it('says when nothing is followed', async () => {
    serve(MINE, [])
    renderWithProviders(<RequestsPage />)
    expect(await screen.findByText(/don’t follow anything yet/)).toBeTruthy()
  })

  it('lists a followed artist with the day from which releases count', async () => {
    serve(MINE, [
      {
        id: 8,
        kind: 'artist',
        titleId: 'a74b1b7f-71a5-4011-9441-d0b5e4122711',
        title: 'Radiohead',
        poster: 'b1392450-e666-3926-a536-22c65f834433',
        category: 'music',
        knownThrough: '2026-11-03',
        createdAt: '2026-11-03T12:00:00Z',
      },
    ])
    renderWithProviders(<RequestsPage />)
    const following = await screen.findByRole('region', { name: 'Following' })
    expect(await within(following).findByRole('heading', { name: /Radiohead/ })).toBeTruthy()
    expect(within(following).getByText(/^New releases after .*2026$/)).toBeTruthy()
    // An artist's cover is square and round, through Starr's proxy.
    const cover = following.querySelector('img')
    expect(cover?.getAttribute('src')).toContain('/api/v1/images/caa/')
  })

  it('lists a followed label with its weekly limit and what it left over', async () => {
    serve(
      [
        request(11, 'Radiohead', {
          kind: 'artist',
          category: 'music',
          follow: true,
          followLabel: 'Nordlicht Records',
          followLabelId: '4e0b1ab3-5c1d-4f2e-9a3b-6c7d8e9f0a1b',
          items: [{ album: { id: 'pool', title: 'Next Album' }, state: 'pending_approval' }],
        }),
      ],
      [
        {
          id: 9,
          kind: 'label',
          titleId: '4e0b1ab3-5c1d-4f2e-9a3b-6c7d8e9f0a1b',
          title: 'Nordlicht Records',
          category: 'music',
          knownThrough: '2026-12-12',
          weeklyCap: 10,
          cappedAlbums: 2,
          createdAt: '2026-12-12T12:00:00Z',
        },
      ],
    )
    renderWithProviders(<RequestsPage />)
    // The request (of one album: named by it) says why it came.
    await screen.findByRole('heading', { name: /Next Album/ })
    const why = within(row('Next Album')).getByRole('link', {
      name: 'New on label Nordlicht Records',
    })
    expect(why.getAttribute('href')).toContain('title=label-4e0b1ab3-5c1d-4f2e-9a3b-6c7d8e9f0a1b')
    const following = await screen.findByRole('region', { name: 'Following' })
    expect(await within(following).findByRole('heading', { name: /Nordlicht/ })).toBeTruthy()
    expect(within(following).getByText('Up to 10 new releases a week')).toBeTruthy()
    expect(within(following).getByText(/^2 more new releases this week/)).toBeTruthy()
  })

  it('never shows or asks for private requests or follows, even unlocked', async () => {
    for (const unlocked of [false, true]) {
      api.GET.mockImplementation((path: string) =>
        Promise.resolve(
          ok(
            path === '/api/v1/auth/me'
              ? { kind: 'member', displayName: 'Ada', privateCategory: { unlocked } }
              : path === '/api/v1/follows'
                ? FOLLOWS
                : path === '/api/v1/album-notes'
                  ? []
                  : MINE,
          ),
        ),
      )
      const view = renderWithProviders(<RequestsPage />)
      await screen.findByRole('heading', { name: /Inception/ })
      expect(screen.queryByRole('button', { name: 'Private' })).toBeNull()
      expect(screen.queryByText(/Private/)).toBeNull()
      view.unmount()
    }
    const paths = api.GET.mock.calls.map((call) => String(call[0]))
    expect(paths.filter((p) => p.startsWith('/api/v1/private'))).toEqual([])
  })
})

describe('Request card texts', () => {
  beforeEach(() => {
    api.GET.mockReset()
  })

  afterEach(async () => {
    await i18n.changeLanguage('en')
  })

  // One album waits for approval, one is already searched for: only "cancel" ends both.
  const mixed = request(12, 'Björk', {
    kind: 'artist',
    category: 'music',
    state: 'pending_approval',
    canWithdraw: true,
    canCancel: true,
    items: [
      { album: { id: 'h', title: 'Homogenic' }, state: 'pending_approval' },
      { album: { id: 'v', title: 'Vespertine' }, state: 'submitted' },
    ],
  })

  // Asked for by the follow of the artist: a single, not an album.
  const followedSingle = request(13, 'Portishead', {
    kind: 'artist',
    category: 'music',
    follow: true,
    canWithdraw: true,
    items: [{ album: { id: 's', title: 'Chase the Tear' }, state: 'pending_approval' }],
  })

  it('offers a request with albums in mixed states to be cancelled, and says where each is', async () => {
    serve([mixed])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Björk/ })
    const card = row('Björk')
    expect(within(card).getByText('Requested')).toBeTruthy()
    expect(within(card).getByText('Homogenic: Waiting for approval')).toBeTruthy()
    expect(within(card).getByText('Vespertine: Coming')).toBeTruthy()
    expect(await offered('Björk')).toEqual(['Cancel request'])
  })

  it('says it in German, too', async () => {
    await loadLanguage('de')
    await i18n.changeLanguage('de')
    serve([mixed])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Björk/ })
    const card = row('Björk')
    expect(within(card).getByText('Angefragt')).toBeTruthy()
    expect(within(card).getByText('Homogenic: Wartet auf Freigabe')).toBeTruthy()
    expect(within(card).getByText('Vespertine: Kommt')).toBeTruthy()
    expect(within(card).getByRole('button', { name: 'Mehr zu Björk' })).toBeTruthy()
  })

  it('does not call a single from a follow an album', async () => {
    serve([followedSingle])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Chase the Tear/ })
    const card = row('Chase the Tear')
    expect(within(card).queryByText(/album/i)).toBeNull()
    expect(within(card).getByText('Following this artist')).toBeTruthy()
  })

  it('does not call a single from a follow an album, in German', async () => {
    await loadLanguage('de')
    await i18n.changeLanguage('de')
    serve([followedSingle])
    renderWithProviders(<RequestsPage />)
    await screen.findByRole('heading', { name: /Chase the Tear/ })
    const card = row('Chase the Tear')
    expect(within(card).queryByText(/Alben|Album/)).toBeNull()
    expect(within(card).getByText('Du folgst diesem Künstler')).toBeTruthy()
  })
})

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, renderHook, screen, waitFor, within } from '@testing-library/react'
import type { ReactNode } from 'react'
import { useLocation } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { type DiscoverCategory, type TitleCard, useSearch } from '@/api/discover'
import { ok, renderWithProviders } from '@/test/render'

import SearchPage from './SearchPage'

const api = vi.hoisted(() => ({ GET: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const category = (name: 'movies' | 'series' | 'music'): DiscoverCategory => ({
  category: name,
  kind: name === 'movies' ? 'movie' : name === 'series' ? 'series' : 'album',
  enabled: true,
  discoverReady: true,
  requestable: true,
  lists: ['trending'],
  providers: [],
  genres: [],
  attributions: [],
  releaseTypes: [],
})

const card = (kind: TitleCard['kind'], id: string, title: string, year: number): TitleCard => ({
  kind,
  id,
  title,
  year,
  poster: null,
  status: 'new',
  requestedByMe: false,
  journeys: [],
  genres: [],
})

const RESULTS = [
  card('movie', '1', 'Harbor Lights', 2001),
  card('series', '2', 'Harbor Watch', 2019),
  card('album', 'a', 'Harbor Songs', 2022),
]

function serve(
  items: TitleCard[] = RESULTS,
  unavailable: string[] = [],
  categories: DiscoverCategory[] = [category('movies'), category('series'), category('music')],
) {
  api.GET.mockImplementation((path: string) =>
    Promise.resolve(
      path === '/api/v1/discover' ? ok(categories) : ok({ items, next: null, unavailable }),
    ),
  )
}

function Search() {
  return <output data-testid="search">{useLocation().search}</output>
}

function renderAt(path: string) {
  return renderWithProviders(
    <>
      <SearchPage />
      <Search />
    </>,
    { path },
  )
}

describe('Search', () => {
  // A block body: a function returned from beforeEach runs as cleanup, which would call the mock.
  beforeEach(() => {
    api.GET.mockReset()
  })

  it("doesn't name Deezer beside its results", async () => {
    serve([...RESULTS, card('album', 'deezer:9000', 'Harbor Songs (Deezer)', 1997)])
    renderAt('/search?q=harbor')
    await screen.findByRole('button', { name: /Harbor Songs \(Deezer\)/ })
    expect(screen.queryByText(/Results from/)).toBeNull()
    expect(screen.queryByRole('link', { name: 'Terms' })).toBeNull()
  })

  it('marks every result with its category, keeping the caption in the grid', async () => {
    serve()
    renderAt('/search?q=harbor')
    const movie = await screen.findByRole('button', { name: /Harbor Lights/ })
    expect(within(movie).getByText('Movie')).toBeTruthy()
    expect(within(movie).getByText('2001')).toBeTruthy()
    expect(
      within(screen.getByRole('button', { name: /Harbor Watch/ })).getByText('Series'),
    ).toBeTruthy()
    expect(
      within(screen.getByRole('button', { name: /Harbor Songs/ })).getByText('Album'),
    ).toBeTruthy()
  })

  it('filters by category through the URL', async () => {
    serve()
    renderAt('/search?q=harbor&category=series')
    const filters = await screen.findByRole('group', { name: 'Show results from' })
    expect(
      within(filters).getByRole('button', { name: 'Series' }).getAttribute('aria-pressed'),
    ).toBe('true')
    expect(await screen.findByRole('button', { name: /Harbor Watch/ })).toBeTruthy()
    expect(screen.queryByRole('button', { name: /Harbor Lights/ })).toBeNull()
    fireEvent.click(within(filters).getByRole('button', { name: 'Music' }))
    expect(screen.getByTestId('search').textContent).toBe('?q=harbor&category=music')
    expect(screen.getByRole('button', { name: /Harbor Songs/ })).toBeTruthy()
    fireEvent.click(within(filters).getByRole('button', { name: 'All' }))
    expect(screen.getByTestId('search').textContent).toBe('?q=harbor')
  })

  it('says when only the chosen category is empty, with a way to all results', async () => {
    serve([card('movie', '1', 'Harbor Lights', 2001)])
    renderAt('/search?q=harbor&category=music')
    expect(await screen.findByText('No music for “harbor”')).toBeTruthy()
    const showAll = screen.getByRole('button', { name: 'Show all results' })
    showAll.focus()
    fireEvent.click(showAll)
    expect(screen.getByTestId('search').textContent).toBe('?q=harbor')
    expect(await screen.findByRole('button', { name: /Harbor Lights/ })).toBeTruthy()
    // The button went away with the empty state: focus is on the "All" filter, not <body>.
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole('button', { name: 'All' })),
    )
  })

  it('does not page through the whole search for an empty filter by itself', async () => {
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(
        path === '/api/v1/discover'
          ? ok([category('movies'), category('music')])
          : ok({ items: [card('movie', '1', 'Harbor Lights', 2001)], next: 2 }),
      ),
    )
    renderAt('/search?q=harbor&category=music')
    expect(
      await screen.findByText('Nothing in this category among the results loaded so far.'),
    ).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Load more results' }))
    await waitFor(() =>
      expect(api.GET).toHaveBeenCalledWith('/api/v1/search', {
        params: { query: { query: 'harbor', page: 2 } },
        signal: expect.any(AbortSignal),
      }),
    )
  })

  it('does not end in a dead end without matches', async () => {
    serve([])
    renderAt('/search?q=zzz')
    expect(await screen.findByText('No matches')).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Back to Discover' }).getAttribute('href')).toBe('/')
  })

  it('says music could not be searched instead of finding no music', async () => {
    serve([card('movie', '1', 'Harbor Lights', 2001)], ['music'])
    renderAt('/search?q=harbor&category=music')
    const error = await screen.findByRole('alert')
    expect(error.textContent).toContain(
      'Music search is unavailable right now. Try again in a moment.',
    )
    expect(screen.queryByText('No music for “harbor”')).toBeNull()
    const searches = () => api.GET.mock.calls.filter(([path]) => path === '/api/v1/search').length
    const before = searches()
    fireEvent.click(within(error).getByRole('button', { name: 'Try again' }))
    await waitFor(() => expect(searches()).toBe(before + 1))
  })

  it('notes in "All" which category could not be searched, beside the results', async () => {
    serve([card('movie', '1', 'Harbor Lights', 2001)], ['music'])
    renderAt('/search?q=harbor')
    expect(await screen.findByRole('button', { name: /Harbor Lights/ })).toBeTruthy()
    expect(
      screen.getByText('Music search is unavailable right now. Try again in a moment.'),
    ).toBeTruthy()
  })

  it("keeps a failed category out of another category's view", async () => {
    serve([card('movie', '1', 'Harbor Lights', 2001)], ['music'])
    renderAt('/search?q=harbor&category=movies')
    expect(await screen.findByRole('button', { name: /Harbor Lights/ })).toBeTruthy()
    expect(screen.queryByText(/Music search is unavailable/)).toBeNull()
  })

  it('does not claim "No matches" while a category could not be searched', async () => {
    serve([], ['music'])
    renderAt('/search?q=harbor')
    expect((await screen.findByRole('alert')).textContent).toContain(
      'Music search is unavailable right now.',
    )
    expect(screen.queryByText('No matches')).toBeNull()
  })

  it("says music isn't available right now where its results would be", async () => {
    const notReady = { ...category('music'), discoverReady: false, lists: [] }
    serve(RESULTS.slice(0, 2), [], [category('movies'), category('series'), notReady])
    renderAt('/search?q=harbor')
    await screen.findByRole('button', { name: /Harbor Lights/ })
    expect(
      screen.getByText("Music isn't available right now").closest('[role="status"]'),
    ).toBeTruthy()
    // Not a filter to choose.
    const filters = screen.getByRole('group', { name: 'Show results from' })
    expect(within(filters).queryByRole('button', { name: 'Music' })).toBeNull()
  })

  it('says nothing about a category the admin switched off', async () => {
    const off = { ...category('music'), enabled: false, discoverReady: false, lists: [] }
    serve(RESULTS.slice(0, 2), [], [category('movies'), category('series'), off])
    renderAt('/search?q=harbor')
    await screen.findByRole('button', { name: /Harbor Lights/ })
    expect(screen.queryByText(/isn't available right now/)).toBeNull()
  })

  it('offers the categories to browse before anything is typed', async () => {
    serve()
    renderAt('/search')
    expect(await screen.findByText('Find something to watch or listen to')).toBeTruthy()
    expect((await screen.findByRole('link', { name: 'Movies' })).getAttribute('href')).toBe(
      '/discover/movies',
    )
    expect(screen.getByRole('link', { name: 'Music' }).getAttribute('href')).toBe('/discover/music')
  })

  it('cancels a search the text has moved past, so it does not queue on the server', async () => {
    const signals: AbortSignal[] = []
    api.GET.mockImplementation((_path: string, init: { signal: AbortSignal }) => {
      signals.push(init.signal)
      return new Promise(() => {})
    })
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    )
    const { rerender } = renderHook(({ text }) => useSearch(text), {
      initialProps: { text: 'harb' },
      wrapper,
    })
    await waitFor(() => expect(signals).toHaveLength(1))
    rerender({ text: 'harbor' })
    await waitFor(() => expect(signals).toHaveLength(2))
    expect(signals[0]?.aborted).toBe(true)
    expect(signals[1]?.aborted).toBe(false)
    // Cancelled, not failed: the old search shows no error.
    expect(client.getQueryState(['discover', 'search', 'harb'])?.status).toBe('pending')
  })
})

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, renderHook, screen, waitFor, within } from '@testing-library/react'
import type { ReactNode } from 'react'
import { useLocation } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { type DiscoverCategory, type SongCard, type TitleCard, useSearch } from '@/api/discover'
import { fail, ok, renderWithProviders } from '@/test/render'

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
  songs: () => Promise<unknown> = () => Promise.resolve(ok({ items: [] })),
) {
  api.GET.mockImplementation((path: string) =>
    path === '/api/v1/search/songs'
      ? songs()
      : Promise.resolve(
          path === '/api/v1/discover' ? ok(categories) : ok({ items, next: null, unavailable }),
        ),
  )
}

const song = (title: string, album: TitleCard, availableOn: string | null = null): SongCard => ({
  title,
  artist: 'Placeholder Band',
  album,
  availableOn,
})

const SONGS = Array.from({ length: 6 }, (_, i) =>
  song(`Lighthouse ${i + 1}`, card('album', `s${i}`, `Night Harbor ${i + 1}`, 2000)),
)
const found = (items: SongCard[]) => () => Promise.resolve(ok({ items }))
const ALL = [category('movies'), category('series'), category('music')]
const songCalls = () => api.GET.mock.calls.filter(([path]) => path === '/api/v1/search/songs')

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
          : path === '/api/v1/search/songs'
            ? ok({ items: [] })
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

  describe('Songs', () => {
    it('opens the album a song is on', async () => {
      serve(RESULTS, [], ALL, found(SONGS.slice(0, 1)))
      renderAt('/search?q=harbor')
      const section = await screen.findByRole('region', { name: 'Songs' })
      const row = await within(section).findByRole('button', { name: /Lighthouse 1/ })
      expect(row.textContent).toContain('Placeholder Band')
      expect(row.textContent).toContain('On “Night Harbor 1”')
      fireEvent.click(row)
      expect(screen.getByTestId('search').textContent).toBe('?q=harbor&title=album-s0')
    })

    it('come after movies and series and before the other music', async () => {
      serve(RESULTS, [], ALL, found(SONGS.slice(0, 1)))
      renderAt('/search?q=harbor')
      await screen.findByRole('button', { name: /Lighthouse 1/ })
      expect(screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent)).toEqual([
        'Movies and series',
        'Songs',
        'Albums',
      ])
    })

    it('shows four first and all on demand', async () => {
      serve(RESULTS, [], ALL, found(SONGS))
      renderAt('/search?q=harbor')
      await screen.findByRole('button', { name: /Lighthouse 4/ })
      expect(screen.queryByRole('button', { name: /Lighthouse 5/ })).toBeNull()
      fireEvent.click(screen.getByRole('button', { name: 'Show all 6 songs' }))
      expect(screen.getByRole('button', { name: /Lighthouse 6/ })).toBeTruthy()
      fireEvent.click(screen.getByRole('button', { name: 'Show fewer songs' }))
      expect(screen.queryByRole('button', { name: /Lighthouse 5/ })).toBeNull()
    })

    it('says what is in the library, on this release or another', async () => {
      const here = { ...card('album', 'x', 'Night Harbor', 2000), status: 'available' as const }
      const there = song('Pier', card('album', 'y', 'Day Harbor', 2001), 'Live at the Pier')
      serve(RESULTS, [], ALL, found([song('Lighthouse', here), there]))
      renderAt('/search?q=harbor')
      const row = await screen.findByRole('button', { name: /Lighthouse/ })
      expect(within(row).getByText('Available')).toBeTruthy()
      expect(
        within(screen.getByRole('button', { name: /^Pier/ })).getByText(
          'In your library on “Live at the Pier”',
        ),
      ).toBeTruthy()
    })

    it('are asked for only after the titles, which never wait for them', async () => {
      let answer: (value: unknown) => void = () => {}
      api.GET.mockImplementation((path: string) =>
        path === '/api/v1/search'
          ? new Promise((resolve) => (answer = resolve))
          : path === '/api/v1/discover'
            ? Promise.resolve(ok(ALL))
            : new Promise(() => {}),
      )
      renderAt('/search?q=harbor')
      await waitFor(() =>
        expect(api.GET.mock.calls.some(([p]) => p === '/api/v1/search')).toBe(true),
      )
      expect(songCalls()).toHaveLength(0)
      answer(ok({ items: RESULTS, next: null, unavailable: [] }))
      expect(await screen.findByRole('button', { name: /Harbor Lights/ })).toBeTruthy()
      await waitFor(() => expect(songCalls()).toHaveLength(1))
      expect(screen.getByRole('region', { name: 'Songs' }).getAttribute('aria-busy')).toBe('true')
    })

    it('fail alone, with their own "Try again"', async () => {
      const answers = [
        () => Promise.resolve(fail('catalog.unavailable', 503)),
        found(SONGS.slice(0, 1)),
      ]
      serve(RESULTS, [], ALL, () => (answers.shift() ?? found([]))())
      renderAt('/search?q=harbor')
      const section = await screen.findByRole('region', { name: 'Songs' })
      expect(
        await within(section).findByText(
          "Songs can't be searched right now. Try again in a moment.",
        ),
      ).toBeTruthy()
      expect(screen.getByRole('button', { name: /Harbor Lights/ })).toBeTruthy()
      expect(screen.queryByRole('alert')).toBeNull()
      const retry = within(section).getByRole('button', { name: 'Try again' })
      retry.focus()
      fireEvent.click(retry)
      expect(await screen.findByRole('button', { name: /Lighthouse 1/ })).toBeTruthy()
      expect(document.activeElement).toBe(screen.getByRole('heading', { name: 'Songs' }))
    })

    it('stand alone when nothing else matches', async () => {
      serve([], [], ALL, found(SONGS.slice(0, 1)))
      renderAt('/search?q=lighthouse')
      expect(await screen.findByRole('button', { name: /Lighthouse 1/ })).toBeTruthy()
      expect(screen.queryByText('No matches')).toBeNull()
    })

    it('say how to find one when there are no matches at all', async () => {
      serve([])
      renderAt('/search?q=zzz')
      expect(
        await screen.findByText(/To find a song, type its title together with the artist\./),
      ).toBeTruthy()
      expect(screen.queryByRole('region', { name: 'Songs' })).toBeNull()
    })

    it('stay away from other categories, and say so in "Music" when there are none', async () => {
      serve()
      renderAt('/search?q=harbor&category=movies')
      await screen.findByRole('button', { name: /Harbor Lights/ })
      expect(songCalls()).toHaveLength(0)
      fireEvent.click(screen.getByRole('button', { name: 'Music' }))
      expect(
        await screen.findByText('No songs found. Type the title together with the artist.'),
      ).toBeTruthy()
    })

    it('leave no heading over movies while they load or when there are none', async () => {
      let answer: (value: unknown) => void = () => {}
      serve(RESULTS.slice(0, 2), [], ALL, () => new Promise((resolve) => (answer = resolve)))
      renderAt('/search?q=harbor')
      await screen.findByRole('button', { name: /Harbor Lights/ })
      await screen.findByRole('region', { name: 'Songs' })
      expect(screen.queryByRole('heading', { name: 'Movies and series' })).toBeNull()
      answer(ok({ items: [] }))
      await waitFor(() => expect(screen.queryByRole('region', { name: 'Songs' })).toBeNull())
      expect(screen.queryByRole('heading', { name: 'Movies and series' })).toBeNull()
    })

    it('say how to find one in "Music" when only other categories match', async () => {
      serve(RESULTS.slice(0, 2))
      renderAt('/search?q=harbor&category=music')
      expect(
        await screen.findByText(/To find a song, type its title together with the artist\./),
      ).toBeTruthy()
    })

    it('are not looked for without music', async () => {
      serve(RESULTS.slice(0, 2), [], [category('movies'), category('series')], found(SONGS))
      renderAt('/search?q=harbor')
      await screen.findByRole('button', { name: /Harbor Lights/ })
      expect(songCalls()).toHaveLength(0)
    })
  })
})

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { useLocation, useSearchParams } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { fail, ok, renderWithProviders } from '@/test/render'

import ListeningPage from '../ListeningPage'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn(), PUT: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const HOUR = 3_600_000
const TRIO = '00000000-0000-4000-8000-000000000001'
const PLAYS = {
  receiving: false,
  plays: 900,
  firstPlayedAt: '2019-04-11T08:00:00Z',
  lastPlayedAt: '2022-12-01T08:00:00Z',
  spotifyUntil: null,
  spotifyRequestedAt: null,
  sources: [],
}
const day = (year: number, plays: number, often: number) => ({
  year,
  plays,
  msHeard: plays * 180_000,
  firstPlayedAt: `${year}-06-15T11:00:00Z`,
  lastPlayedAt: `${year}-06-15T13:00:00Z`,
  top: { title: `Song of the day ${year}`, artist: 'Sample Trio', plays: often },
})
const missing = (title: string, plays: number) => ({
  title,
  artist: 'Sample Trio',
  song: `Song of ${title}`,
  songs: 3,
  plays,
  days: 31,
  lastPlayedAt: '2022-03-15T12:00:00Z',
})
const SUMMARY = {
  plays: 880,
  msHeard: 100 * HOUR,
  songs: 310,
  artists: 1,
  firstPlay: { playedAt: '2019-04-11T12:00:00Z', title: 'Blank Page', artist: 'Sample Trio' },
  years: [
    { year: 2019, plays: 300, msHeard: 30 * HOUR },
    { year: 2020, plays: 0, msHeard: 0 },
    { year: 2021, plays: 500, msHeard: 62 * HOUR },
    { year: 2022, plays: 80, msHeard: 8 * HOUR },
  ],
  artistYears: [
    { name: 'Sample Trio', mbid: TRIO, msHeard: [12 * HOUR, 0, 20 * HOUR, 2 * HOUR] },
    { name: 'The Placeholders', msHeard: [15 * HOUR, 0, 9 * HOUR, 0] },
    { name: 'Guest', msHeard: [0, 0, HOUR, 4 * HOUR] },
  ],
  forgotten: [
    {
      title: 'Old One',
      artist: 'Sample Trio',
      artistMbid: TRIO,
      plays: 41,
      lastPlayedAt: '2020-03-15T12:00:00Z',
    },
    { title: 'Old Two', artist: 'Guest', plays: 30, lastPlayedAt: '2019-12-15T12:00:00Z' },
    { title: 'Old Three', artist: 'Guest', plays: 20, lastPlayedAt: '2019-12-15T12:00:00Z' },
  ],
  onThisDay: [day(2021, 1, 1), day(2020, 12, 9), day(2019, 3, 1)],
  missingAlbums: [missing('Lorem Ipsum', 1204), missing('Dolor', 40)],
}
const titles = (prefix: string, ...plays: number[]) =>
  plays.map((n, i) => ({
    title: `${prefix} ${i + 1}`,
    artist: 'Sample Trio',
    artistMbid: i === 0 ? TRIO : null,
    plays: n,
  }))

function top(prefix = 'Song') {
  const week = Array.from({ length: 7 }, () => Array<number>(24).fill(0))
  week[3]![21] = 2 * HOUR
  week[0]![7] = HOUR
  return {
    plays: 880,
    msHeard: 100 * HOUR,
    songs: titles(prefix, 96, 40, 12),
    albums: titles('Album', 120, 30, 10),
    artists: [
      { name: 'Sample Trio', mbid: TRIO, plays: 500 },
      { name: 'The Placeholders', plays: 300 },
      { name: 'Guest', plays: 80 },
    ],
    week,
  }
}
const NOTHING = { ...top(), plays: 2, songs: [], albums: [], artists: [] }

const album = (id: string, title = 'Lorem Ipsum') => ({
  kind: 'album',
  id,
  title,
  artist: 'Sample Trio',
  genres: [],
  journeys: [],
  status: 'new',
  requestedByMe: false,
})

let state: {
  plays: object
  summary: object
  servers: object[]
  top: (year?: number) => unknown
  discover: object[]
  found: () => unknown
  songs: object[]
}

beforeEach(() => {
  vi.restoreAllMocks()
  state = {
    plays: PLAYS,
    summary: SUMMARY,
    servers: [],
    top: (year) => ok(top(year ? `Song of ${year}` : 'Song')),
    discover: [{ category: 'music', enabled: true, discoverReady: true }],
    found: () => ok({ items: [album('a1')], next: null, unavailable: [] }),
    songs: [],
  }
  type Options = { params?: { query?: { year?: number } } }
  api.GET.mockReset().mockImplementation((path: string, options?: Options) => {
    if (path === '/api/v1/me/plays') return Promise.resolve(ok(state.plays))
    if (path === '/api/v1/me/plays/summary') return Promise.resolve(state.summary).then(ok)
    if (path === '/api/v1/me/plays/top') {
      return Promise.resolve(state.top(options?.params?.query?.year))
    }
    if (path === '/api/v1/me/mixes') {
      return Promise.resolve(ok({ availability: 'noAccount', on: false, mixes: [] }))
    }
    if (path === '/api/v1/me/plays/import') return Promise.resolve(ok({ import: null }))
    if (path === '/api/v1/me/plays/import/servers')
      return Promise.resolve(ok({ servers: state.servers }))
    if (path === '/api/v1/search') return Promise.resolve(state.found())
    if (path === '/api/v1/search/songs') return Promise.resolve(ok({ items: state.songs }))
    if (path === '/api/v1/albums/{id}') {
      return Promise.resolve(ok({ ...album('a1'), status: 'requested', requestedByMe: true }))
    }
    return Promise.resolve(ok(state.discover))
  })
  api.DELETE.mockReset().mockResolvedValue(ok(null))
})

function Where() {
  const { pathname, search } = useLocation()
  const [, setParams] = useSearchParams()
  return (
    <>
      <output data-testid="where">{pathname + search}</output>
      <button onClick={() => setParams({ year: '2021' })}>elsewhere</button>
    </>
  )
}
const where = () => screen.getByTestId('where').textContent

const show = async (path = '/') => {
  const view = renderWithProviders(
    <>
      <ListeningPage />
      <Where />
    </>,
    { path },
  )
  await screen.findByRole('heading', { name: 'Your data' })
  return view
}
const region = (name: string | RegExp) => screen.findByRole('region', { name })
const asked = (path: string) => api.GET.mock.calls.filter(([called]) => called === path)

describe('the figures of Your listening', () => {
  it('open with how much, of what and since when, and name the rule', async () => {
    await show()
    const heading = await screen.findByRole('heading', { level: 2, name: '100 hours of music' })
    const opening = heading.closest('header') as HTMLElement
    expect(opening.textContent).toContain('310 songs by 1 artist, since April 11, 2019.')
    expect(opening.textContent).toContain("That's 4 days without a break.")
    expect(opening.textContent).toContain('It began with “Blank Page” by Sample Trio.')
    expect(opening.textContent).toContain('A play from Spotify counts from 30 seconds on')
    const [, options] = asked('/api/v1/me/plays/summary')[0] as [string, object]
    expect(options).toEqual({
      params: { query: { timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone } },
    })
  })

  it('show hours per year, and the values as a table', async () => {
    await show()
    const years = await region('2021 was your loudest year')
    expect(years.textContent).toContain('You listened for 62 hours in 2021.')
    expect(within(years).getByRole('button', { name: '2022: 8 h' })).toBeTruthy()
    const rows = within(within(years).getByRole('table')).getAllByRole('row')
    expect(rows.map((row) => row.textContent)).toEqual([
      'YearTimePlays',
      '201930 hours300',
      '2020nothing heard0',
      '202162 hours500',
      '20228 h80',
    ])
  })

  it('show only the year that is picked, and all again', async () => {
    await show()
    const years = await region(/loudest year/)
    const all = within(years).getByRole('button', { name: 'All years' })
    expect(all.getAttribute('aria-pressed')).toBe('true')
    const year = within(years).getByRole('button', { name: '2019: 30 hours' })
    fireEvent.click(year)
    expect(await screen.findByText('Song of 2019 1')).toBeTruthy()
    expect(year.getAttribute('aria-pressed')).toBe('true')
    expect(years.textContent).toContain('You listened for 30 hours in 2019.')
    expect((await region('Most played')).textContent).toContain(
      'Only 2019: “Song of 2019 1” by Sample Trio leads with 96 plays.',
    )
    fireEvent.click(all)
    expect(await screen.findByText('Song 1')).toBeTruthy()
    expect(year.getAttribute('aria-pressed')).toBe('false')
    // A year without a play is no choice.
    fireEvent.click(within(years).getByRole('button', { name: '2020: nothing heard' }))
    expect(all.getAttribute('aria-pressed')).toBe('true')
  })

  it('take the year from the address, if there are plays in it', async () => {
    await show('/?year=2022')
    expect(await screen.findByText('Song of 2022 1')).toBeTruthy()
  })

  it('ignore a year in the address without plays', async () => {
    await show('/?year=1999')
    expect(await screen.findByText('Song 1')).toBeTruthy()
  })

  it('walk the years with the arrow keys', async () => {
    await show()
    const years = await region(/loudest year/)
    const first = within(years).getByRole('button', { name: '2019: 30 hours' })
    act(() => first.focus())
    fireEvent.keyDown(first, { key: 'End' })
    expect(document.activeElement?.getAttribute('aria-label')).toBe('2022: 8 h')
  })

  it('rank songs, albums and artists', async () => {
    await show()
    const ranking = await region('Most played')
    expect(within(ranking).getAllByRole('listitem')).toHaveLength(3)
    expect(ranking.textContent).toContain('All years: “Song 1” by Sample Trio leads with 96 plays.')
    fireEvent.click(within(ranking).getByRole('button', { name: 'Artists' }))
    expect(ranking.textContent).toContain('All years: Sample Trio leads with 500 plays.')
    fireEvent.click(within(ranking).getByRole('button', { name: 'Albums' }))
    expect(within(ranking).getByText('Album 1')).toBeTruthy()
  })

  it('link an artist to their page where the ID is known, and only open it on a click', async () => {
    await show()
    const ranking = await region('Most played')
    const links = () => within(ranking).queryAllByRole('link', { name: 'Sample Trio' })
    // Only the first song's artist is known by ID.
    expect(links()).toHaveLength(1)
    fireEvent.click(within(ranking).getByRole('button', { name: 'Artists' }))
    expect(links()).toHaveLength(1)
    expect(within(ranking).queryByRole('link', { name: 'Guest' })).toBeNull()
    expect(within(ranking).getByText('Guest')).toBeTruthy()

    const forgotten = await region('Forgotten favourites')
    const link = within(forgotten).getByRole('link', { name: 'Sample Trio' })
    expect(within(forgotten).getAllByRole('link')).toHaveLength(1)
    expect(link.getAttribute('href')).toBe(`/?title=artist-${TRIO}`)
    expect(asked('/api/v1/artists/{id}')).toEqual([])

    fireEvent.click(link)
    expect(where()).toBe(`/?title=artist-${TRIO}`)
  })

  it('keep the chart of artists one tab stop, without links in it', async () => {
    await show()
    const artists = await region('From The Placeholders to Guest')
    const grid = within(artists).getByRole('grid', { name: 'Time by artist and year' })
    expect(within(grid).queryAllByRole('link')).toEqual([])
    const stops = grid.querySelectorAll('a[href], button, [tabindex="0"]')
    expect(stops).toHaveLength(1)
  })

  it('name artists without links while music cannot be browsed', async () => {
    state.discover = [{ category: 'music', enabled: true, discoverReady: false }]
    await show()
    const ranking = await region('Most played')
    expect(within(ranking).queryAllByRole('link')).toEqual([])
    const forgotten = await region('Forgotten favourites')
    expect(within(forgotten).queryAllByRole('link')).toEqual([])
  })

  it('show when, with the value of an hour on focus, hover and tap', async () => {
    vi.spyOn(navigator, 'language', 'get').mockReturnValue('en-US')
    await show()
    const when = await region('You listen most on Thursdays at 9 PM')
    expect(when.textContent).toContain('All years: 2% of your time fell in that one hour')
    const grid = within(when).getByRole('grid', { name: 'Time by weekday and hour of the day' })
    const cells = within(grid)
      .getAllByRole('gridcell')
      .filter((c) => c.dataset.cell)
    expect(cells).toHaveLength(168)
    expect(cells.filter((cell) => cell.tabIndex === 0)).toHaveLength(1)
    expect(cells[93]?.textContent).toBe('2 h')
    act(() => cells[92]?.focus())
    expect(cells[92]?.textContent).toContain('Thursday, 8 PM')
    fireEvent.keyDown(cells[92] as HTMLElement, { key: 'ArrowRight' })
    expect(cells[93]?.textContent).toContain('2 h, 2% of your time')
    expect(cells[92]?.textContent).toBe('Nothing heard')
    fireEvent.keyDown(cells[93] as HTMLElement, { key: 'Escape' })
    expect(cells[93]?.textContent).toBe('2 h')
    fireEvent.pointerMove(cells[7] as HTMLElement)
    expect(cells[7]?.textContent).toContain('Monday, 7 AM')
    fireEvent.pointerLeave(grid, { pointerType: 'mouse' })
    expect(cells[7]?.textContent).toBe('1 h')
  })

  it('leave out every section there is too little for', async () => {
    const [only] = SUMMARY.years
    state.summary = {
      ...SUMMARY,
      plays: 2,
      msHeard: 400_000,
      years: [only],
      artistYears: [{ name: 'Sample Trio', msHeard: [400_000] }],
      forgotten: SUMMARY.forgotten.slice(0, 2),
      missingAlbums: [],
      onThisDay: [],
    }
    state.top = () => ok(NOTHING)
    await show()
    expect(await screen.findByRole('heading', { level: 2, name: '7 min of music' })).toBeTruthy()
    await waitFor(() => expect(screen.queryByText('Adding up your listening…')).toBeNull())
    expect(screen.getAllByRole('region').map((r) => r.getAttribute('aria-labelledby'))).toEqual([
      'your-data',
      'export-plays',
    ])
  })

  it('follow the artists through all years, whichever one is picked', async () => {
    await show('/?year=2022')
    const artists = await region('From The Placeholders to Guest')
    expect(artists.textContent).toContain(
      'For The Placeholders that was 2019 (15 hours), for Guest 2022 (4 h).',
    )
    const grid = within(artists).getByRole('grid', { name: 'Time by artist and year' })
    const rows = within(grid).getAllByRole('row').slice(1, 4)
    expect(rows.map((row) => row.textContent)).toEqual([
      'The Placeholders15 hoursNothing heard9 hNothing heard',
      'Sample Trio12 hoursNothing heard20 hours2 h',
      'GuestNothing heardNothing heard1 h4 h',
    ])
    const cells = within(grid)
      .getAllByRole('gridcell')
      .filter((cell) => cell.dataset.cell)
    act(() => cells[5]?.focus())
    fireEvent.keyDown(cells[5] as HTMLElement, { key: 'ArrowRight' })
    expect(cells[6]?.textContent).toContain('Sample Trio, 2021')
    fireEvent.pointerMove(cells[11] as HTMLElement)
    expect(cells[11]?.textContent).toContain('Guest, 2022')
  })

  it('name what was played often but not lately, and the rule', async () => {
    await show()
    const songs = await region('Forgotten favourites')
    expect(songs.textContent).toContain(
      'Songs you played at least 20 times, but not once in the last two years. “Old One” by Sample Trio leads with 41 plays.',
    )
    const entries = within(songs).getAllByRole('listitem')
    expect(entries.map((entry) => entry.textContent)).toEqual([
      'Old OneSample Trio41 plays, last in March 2020',
      'Old TwoGuest30 plays, last in December 2019',
      'Old ThreeGuest20 plays, last in December 2019',
    ])
  })

  it('name albums that are missing here, without asking anybody about them', async () => {
    await show()
    const section = await region('Missing here')
    expect(section.textContent).toContain(
      '“Lorem Ipsum” by Sample Trio leads with 1,204 plays on 31 different days.',
    )
    const items = within(section).getAllByRole('listitem')
    expect(items.map((item) => item.textContent)).toEqual([
      'Lorem IpsumSample Trio1,204 plays, last in March 2022Open album',
      'DolorSample Trio40 plays, last in March 2022Open album',
    ])
    expect(asked('/api/v1/search')).toEqual([])
    expect(asked('/api/v1/search/songs')).toEqual([])
    expect(section.querySelector('img')).toBeNull()
  })

  it('open the page of a missing album on a click, and then say what became of it', async () => {
    await show()
    const open = await screen.findByRole('button', {
      name: 'Open album: “Lorem Ipsum” by Sample Trio',
    })
    fireEvent.click(open)
    expect(open.getAttribute('aria-busy')).toBe('true')
    await waitFor(() => expect(where()).toBe('/?title=album-a1'))
    expect(asked('/api/v1/search').map(([, options]) => options)).toEqual([
      expect.objectContaining({
        params: { query: { query: 'Sample Trio Lorem Ipsum', page: 1 } },
      }),
    ])
    expect(asked('/api/v1/search/songs')).toEqual([])
    const section = await region('Missing here')
    expect(await within(section).findByText('Requested')).toBeTruthy()
    expect(api.POST).not.toHaveBeenCalled()
    // Its page is known now.
    fireEvent.click(open)
    expect(asked('/api/v1/search')).toHaveLength(1)
  })

  it('find a missing album by its song, else leave the choice to the search page', async () => {
    state.found = () => ok({ items: [], next: null, unavailable: [] })
    state.songs = [{ title: 'Song of Lorem Ipsum', artist: 'Sample Trio', album: album('a2') }]
    const view = await show()
    const button = (name: string) => screen.findByRole('button', { name: new RegExp(name) })
    fireEvent.click(await button('“Lorem Ipsum”'))
    await waitFor(() => expect(where()).toBe('/?title=album-a2'))
    fireEvent.click(await button('“Dolor”'))
    await waitFor(() => expect(where()).toBe('/search?q=Sample+Trio+Dolor&category=music'))
    view.unmount()

    // A failed search is told, and tried again, on its page.
    state.found = () => fail('catalog.unavailable', 503)
    await show()
    fireEvent.click(await button('“Lorem Ipsum”'))
    await waitFor(() => expect(where()).toBe('/search?q=Sample+Trio+Lorem+Ipsum&category=music'))
  })

  it('open only the missing album clicked last', async () => {
    const answers: ((value: unknown) => void)[] = []
    state.found = () => new Promise((resolve) => answers.push(resolve))
    await show()
    const button = (name: string) => screen.findByRole('button', { name: new RegExp(name) })
    fireEvent.click(await button('“Lorem Ipsum”'))
    fireEvent.click(await button('“Dolor”'))
    await waitFor(() => expect(answers).toHaveLength(2))
    const page = (id: string, title: string) =>
      ok({ items: [album(id, title)], next: null, unavailable: [] })
    await act(async () => answers[0]?.(page('a1', 'Lorem Ipsum')))
    expect(where()).toBe('/')
    await act(async () => answers[1]?.(page('a3', 'Dolor')))
    await waitFor(() => expect(where()).toBe('/?title=album-a3'))
  })

  it('open no album over the one opened since', async () => {
    let answer: (value: unknown) => void = () => undefined
    await show()
    const button = (name: string) => screen.findByRole('button', { name: new RegExp(name) })
    fireEvent.click(await button('“Lorem Ipsum”'))
    await waitFor(() => expect(where()).toBe('/?title=album-a1'))
    state.found = () => new Promise((resolve) => (answer = resolve))
    fireEvent.click(await button('“Dolor”'))
    fireEvent.click(await button('“Lorem Ipsum”'))
    expect((await button('“Dolor”')).getAttribute('aria-busy')).toBeNull()
    await act(async () =>
      answer(ok({ items: [album('a3', 'Dolor')], next: null, unavailable: [] })),
    )
    expect(where()).toBe('/?title=album-a1')
  })

  it('keep the year picked while a missing album is looked for', async () => {
    let answer: (value: unknown) => void = () => undefined
    state.found = () => new Promise((resolve) => (answer = resolve))
    await show()
    fireEvent.click(await screen.findByRole('button', { name: /“Lorem Ipsum”/ }))
    fireEvent.click(screen.getByRole('button', { name: 'elsewhere' }))
    expect(where()).toBe('/?year=2021')
    await act(async () => answer(ok({ items: [album('a1')], next: null, unavailable: [] })))
    await waitFor(() => expect(where()).toBe('/?year=2021&title=album-a1'))
  })

  it('leave the choice to the member when several albums fit', async () => {
    const two = [album('a1'), album('a2')]
    state.found = () => ok({ items: two, next: null, unavailable: [] })
    state.songs = [{ title: 'Song of Lorem Ipsum', artist: 'Sample Trio', album: album('a2') }]
    await show()
    fireEvent.click(await screen.findByRole('button', { name: /“Lorem Ipsum”/ }))
    await waitFor(() => expect(where()).toBe('/search?q=Sample+Trio+Lorem+Ipsum&category=music'))
    expect(asked('/api/v1/search/songs')).toEqual([])
  })

  it('offer no way to a missing album while music cannot be searched', async () => {
    state.discover = [{ category: 'music', enabled: true, discoverReady: false }]
    await show()
    const section = await region('Missing here')
    await act(async () => undefined)
    expect(asked('/api/v1/discover')).not.toEqual([])
    expect(within(section).queryByRole('button')).toBeNull()
  })

  it('tell of this day in earlier years, the fullest one first', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, now: new Date('2022-06-15T12:00:00Z') })
    try {
      await show()
      const today = await region('On this day 2 years ago')
      expect(today.textContent).toContain(
        'On June 15, 2020, you played “Song of the day 2020” by Sample Trio 9 times.',
      )
      expect(today.textContent).toContain('That day: 12 plays, 36 min. The first was at')
      const others = within(today).getByRole('list', { name: 'In other years' })
      expect(
        within(others)
          .getAllByRole('listitem')
          .map((day) => day.textContent),
      ).toEqual([
        '2021“Song of the day 2021” by Sample Trio1 play that day',
        '2019“Song of the day 2019” by Sample Trio3 plays that day',
      ])
    } finally {
      vi.useRealTimers()
    }
  })

  it('tell of the next day when the page stays open over midnight', async () => {
    const now = new Date(2022, 5, 15, 23, 59, 30)
    vi.useFakeTimers({ shouldAdvanceTime: true, now })
    try {
      await show()
      await region('On this day 2 years ago')
      state.summary = { ...SUMMARY, onThisDay: [day(2019, 1, 1)] }
      await act(() => vi.advanceTimersByTimeAsync(61_000))
      expect(await region('On this day 3 years ago')).toBeTruthy()
    } finally {
      vi.useRealTimers()
    }
  })

  it('keep the value of a cell inside the chart', async () => {
    await show()
    const artists = await region('From The Placeholders to Guest')
    const grid = within(artists).getByRole('grid')
    const box = (left: number, width: number) => ({ left, width, right: left + width }) as DOMRect
    let cell = box(0, 0)
    // The label is 200 px wide and ends with its cell.
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (
      this: HTMLElement,
    ) {
      if (this === grid) return box(16, 358)
      return this.dataset.cell ? cell : box(cell.right - 200, 200)
    })
    const start = (index: number, at: DOMRect) => {
      cell = at
      fireEvent.pointerMove(grid.querySelector(`[data-cell="${index}"]`) as HTMLElement)
      const label = grid.querySelector<HTMLElement>('td > [aria-hidden]')
      const shift = /translateX\((.*)px\)/.exec(label?.style.transform ?? '')?.[1]
      return at.right - 200 + Number(shift)
    }
    expect(start(0, box(112, 20))).toBe(22)
    expect(start(1, box(20, 20))).toBe(16)
    expect(start(2, box(354, 20))).toBe(174)
  })

  it('word a day without a favourite, and one with a single play', async () => {
    state.summary = { ...SUMMARY, onThisDay: [day(2021, 5, 1)] }
    const view = await show()
    const among = await region(/On this day/)
    expect(among.textContent).toContain('by Sample Trio, among others.')
    expect(within(among).queryByRole('list')).toBeNull()
    view.unmount()
    state.summary = { ...SUMMARY, onThisDay: [day(2021, 1, 1)] }
    await show()
    expect((await region(/On this day/)).textContent).toContain(
      'It was your only play that day, at',
    )
  })

  it('say so when a picked year has too little', async () => {
    state.top = (year) => ok(year ? NOTHING : top())
    await show('/?year=2022')
    expect(
      await screen.findByText('There are too few plays in 2022 to say more about that year.'),
    ).toBeTruthy()
  })

  it('ask for nothing without plays, or when none of them counts', async () => {
    state.plays = { ...PLAYS, plays: 0, firstPlayedAt: null, lastPlayedAt: null }
    const view = await show()
    expect(screen.getByRole('heading', { level: 2, name: 'Your listening' })).toBeTruthy()
    expect(asked('/api/v1/me/plays/summary')).toHaveLength(0)
    view.unmount()
    state.plays = PLAYS
    state.summary = { ...SUMMARY, plays: 0, msHeard: 0, firstPlay: null, years: [] }
    await show()
    await waitFor(() => expect(asked('/api/v1/me/plays/summary')).toHaveLength(1))
    expect(screen.getByRole('heading', { level: 2, name: 'Your listening' })).toBeTruthy()
  })

  it('are gone as soon as everything is deleted', async () => {
    await show()
    await region('Most played')
    fireEvent.click(screen.getByRole('button', { name: 'Delete everything' }))
    const ask = await screen.findByRole('alertdialog')
    state.plays = { ...PLAYS, plays: 0, firstPlayedAt: null, lastPlayedAt: null }
    fireEvent.click(within(ask).getByRole('button', { name: 'Delete everything' }))
    expect(await screen.findByRole('heading', { level: 2, name: 'Your listening' })).toBeTruthy()
    expect(screen.queryByText('Most played')).toBeNull()
  })

  it('do not come back from before a deletion when the next play arrives', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    try {
      await show()
      await region('Most played')
      fireEvent.click(screen.getByRole('button', { name: 'Delete everything' }))
      const ask = await screen.findByRole('alertdialog')
      state.plays = { ...PLAYS, plays: 0, firstPlayedAt: null, lastPlayedAt: null }
      fireEvent.click(within(ask).getByRole('button', { name: 'Delete everything' }))
      await screen.findByRole('heading', { level: 2, name: 'Your listening' })
      state.plays = { ...PLAYS, plays: 1 }
      state.summary = new Promise(() => {})
      await act(() => vi.advanceTimersByTimeAsync(61_000))
      expect(await screen.findByText('Adding up your listening…')).toBeTruthy()
      expect(screen.queryByText(/Blank Page/)).toBeNull()
      expect(screen.getByRole('heading', { level: 2, name: 'Your listening' })).toBeTruthy()
    } finally {
      vi.useRealTimers()
    }
  })

  it('leave an open wizard alone when they appear', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    try {
      state.plays = { ...PLAYS, plays: 0, firstPlayedAt: null, lastPlayedAt: null }
      state.servers = [{ id: 4, name: 'Keller', tooOld: false }]
      await show()
      fireEvent.click(screen.getByRole('button', { name: 'Get plays' }))
      const dialog = await screen.findByRole('dialog')
      state.plays = PLAYS
      await act(() => vi.advanceTimersByTimeAsync(61_000))
      expect(await screen.findByText('100 hours of music')).toBeTruthy()
      expect(dialog.isConnected).toBe(true)
    } finally {
      vi.useRealTimers()
    }
  })

  it('tell the plays of a year whose songs have no known length', async () => {
    const years = [{ year: 2018, plays: 5, msHeard: 0 }, ...SUMMARY.years]
    state.summary = { ...SUMMARY, years }
    await show()
    const section = await region(/loudest year/)
    fireEvent.click(within(section).getByRole('button', { name: '2018: 5 plays' }))
    expect(section.textContent).toContain('In 2018 there were 5 plays; how long they lasted')
  })

  it('move by a day with Up and Down, and put the value away on a tap elsewhere', async () => {
    // jsdom has no layout: 24 cells to a row.
    vi.spyOn(HTMLElement.prototype, 'offsetTop', 'get').mockImplementation(function (
      this: HTMLElement,
    ) {
      return Math.floor(Number(this.dataset.cell ?? 0) / 24)
    })
    await show()
    const grid = await screen.findByRole('grid', { name: 'Time by weekday and hour of the day' })
    const cell = (hour: number) => grid.querySelector<HTMLElement>(`[data-cell="${hour}"]`)
    act(() => cell(7)?.focus())
    fireEvent.keyDown(cell(7) as HTMLElement, { key: 'ArrowDown' })
    expect(document.activeElement).toBe(cell(31))
    fireEvent.keyDown(cell(31) as HTMLElement, { key: 'ArrowUp' })
    expect(document.activeElement).toBe(cell(7))
    expect(cell(7)?.textContent).toContain('Monday')
    fireEvent.pointerDown(document.body)
    expect(cell(7)?.textContent).toBe('1 h')
  })

  it('are added up again when plays have come in', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    try {
      await show()
      await region('Most played')
      state.plays = { ...PLAYS, plays: 901, lastPlayedAt: '2022-12-02T08:00:00Z' }
      state.summary = { ...SUMMARY, msHeard: 120 * HOUR }
      state.top = () => ok(top('New song'))
      await act(() => vi.advanceTimersByTimeAsync(61_000))
      expect(await screen.findByRole('heading', { name: '120 hours of music' })).toBeTruthy()
      expect(await screen.findByText('New song 1')).toBeTruthy()
    } finally {
      vi.useRealTimers()
    }
  })

  it('can fail without taking the rest of the page along', async () => {
    state.top = () => fail('internal', 500)
    await show()
    const retry = await screen.findByRole('button', { name: 'Try again' })
    expect(await region(/loudest year/)).toBeTruthy()
    state.top = () => ok(top())
    fireEvent.click(retry)
    expect(await region('Most played')).toBeTruthy()
  })
})

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { fail, ok, renderWithProviders } from '@/test/render'

import ListeningPage from '../ListeningPage'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn(), PUT: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const HOUR = 3_600_000
const PLAYS = {
  receiving: false,
  plays: 900,
  firstPlayedAt: '2019-04-11T08:00:00Z',
  lastPlayedAt: '2022-12-01T08:00:00Z',
  spotifyUntil: null,
  spotifyRequestedAt: null,
  sources: [],
}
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
}
const titles = (prefix: string, ...plays: number[]) =>
  plays.map((n, i) => ({ title: `${prefix} ${i + 1}`, artist: 'Sample Trio', plays: n }))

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
      { name: 'Sample Trio', plays: 500 },
      { name: 'The Placeholders', plays: 300 },
      { name: 'Guest', plays: 80 },
    ],
    week,
  }
}
const NOTHING = { ...top(), plays: 2, songs: [], albums: [], artists: [] }

let state: { plays: object; summary: object; servers: object[]; top: (year?: number) => unknown }

beforeEach(() => {
  vi.restoreAllMocks()
  state = {
    plays: PLAYS,
    summary: SUMMARY,
    servers: [],
    top: (year) => ok(top(year ? `Song of ${year}` : 'Song')),
  }
  type Options = { params?: { query?: { year?: number } } }
  api.GET.mockReset().mockImplementation((path: string, options?: Options) => {
    if (path === '/api/v1/me/plays') return Promise.resolve(ok(state.plays))
    if (path === '/api/v1/me/plays/summary') return Promise.resolve(state.summary).then(ok)
    if (path === '/api/v1/me/plays/top') {
      return Promise.resolve(state.top(options?.params?.query?.year))
    }
    if (path === '/api/v1/me/plays/import') return Promise.resolve(ok({ import: null }))
    if (path === '/api/v1/me/plays/import/servers')
      return Promise.resolve(ok({ servers: state.servers }))
    return Promise.resolve(ok([{ category: 'music', enabled: true }]))
  })
  api.DELETE.mockReset().mockResolvedValue(ok(null))
})

const show = async (path = '/') => {
  const view = renderWithProviders(<ListeningPage />, { path })
  await screen.findByRole('heading', { name: 'Your data' })
  return view
}
const region = (name: string | RegExp) => screen.findByRole('region', { name })
const asked = (path: string) => api.GET.mock.calls.filter(([called]) => called === path)

describe('the figures of Your listening', () => {
  it('open with how much, of what and since when, and name the rule', async () => {
    await show()
    const heading = await screen.findByRole('heading', { level: 1, name: '100 hours of music' })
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

  it('show when, with the value of an hour on focus, hover and tap', async () => {
    vi.spyOn(navigator, 'language', 'get').mockReturnValue('en-US')
    await show()
    const when = await region('You listen most on Thursdays at 9 PM')
    expect(when.textContent).toContain('All years: 2% of your time fell in that one hour')
    const grid = within(when).getByRole('grid', { name: 'Time by weekday and hour of the day' })
    const cells = within(grid)
      .getAllByRole('gridcell')
      .filter((c) => c.dataset.hour)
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
    state.summary = { ...SUMMARY, plays: 2, msHeard: 400_000, years: [only] }
    state.top = () => ok(NOTHING)
    await show()
    expect(await screen.findByRole('heading', { level: 1, name: '7 min of music' })).toBeTruthy()
    await waitFor(() => expect(screen.queryByText('Adding up your listening…')).toBeNull())
    expect(screen.getAllByRole('region').map((r) => r.getAttribute('aria-labelledby'))).toEqual([
      'your-data',
      'export-plays',
    ])
  })

  it('say so when a picked year has too little', async () => {
    state.top = (year) => ok(year ? NOTHING : top())
    await show('/?year=2022')
    expect(await screen.findByText('There are too few plays in 2022 to show more.')).toBeTruthy()
  })

  it('ask for nothing without plays, or when none of them counts', async () => {
    state.plays = { ...PLAYS, plays: 0, firstPlayedAt: null, lastPlayedAt: null }
    const view = await show()
    expect(screen.getByRole('heading', { level: 1, name: 'Your listening' })).toBeTruthy()
    expect(asked('/api/v1/me/plays/summary')).toHaveLength(0)
    view.unmount()
    state.plays = PLAYS
    state.summary = { ...SUMMARY, plays: 0, msHeard: 0, firstPlay: null, years: [] }
    await show()
    await waitFor(() => expect(asked('/api/v1/me/plays/summary')).toHaveLength(1))
    expect(screen.getByRole('heading', { level: 1, name: 'Your listening' })).toBeTruthy()
  })

  it('are gone as soon as everything is deleted', async () => {
    await show()
    await region('Most played')
    fireEvent.click(screen.getByRole('button', { name: 'Delete everything' }))
    const ask = await screen.findByRole('alertdialog')
    state.plays = { ...PLAYS, plays: 0, firstPlayedAt: null, lastPlayedAt: null }
    fireEvent.click(within(ask).getByRole('button', { name: 'Delete everything' }))
    expect(await screen.findByRole('heading', { level: 1, name: 'Your listening' })).toBeTruthy()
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
      await screen.findByRole('heading', { level: 1, name: 'Your listening' })
      state.plays = { ...PLAYS, plays: 1 }
      state.summary = new Promise(() => {})
      await act(() => vi.advanceTimersByTimeAsync(61_000))
      expect(await screen.findByText('Adding up your listening…')).toBeTruthy()
      expect(screen.queryByText(/Blank Page/)).toBeNull()
      expect(screen.getByRole('heading', { level: 1, name: 'Your listening' })).toBeTruthy()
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
      return Math.floor(Number(this.dataset.hour ?? 0) / 24)
    })
    await show()
    const grid = await screen.findByRole('grid')
    const cell = (hour: number) => grid.querySelector<HTMLElement>(`[data-hour="${hour}"]`)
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

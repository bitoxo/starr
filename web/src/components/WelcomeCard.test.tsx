import { useQueryClient } from '@tanstack/react-query'
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { toast } from 'sonner'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { DiscoverCategory } from '@/api/discover'
import type { Follow } from '@/api/follows'
import i18n from '@/i18n'
import { loadLanguage } from '@/lib/language'
import DiscoverPage from '@/pages/member/DiscoverPage'
import { fail, LOCKED_MEMBER, ok, renderWithProviders } from '@/test/render'

const api = vi.hoisted(() => ({ GET: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))
vi.mock('sonner', () => ({ toast: Object.assign(vi.fn(), { error: vi.fn() }) }))

const NEW_MEMBER = { ...LOCKED_MEMBER, welcome: true }

const category = (
  name: DiscoverCategory['category'],
  kind: DiscoverCategory['kind'],
  over: Partial<DiscoverCategory> = {},
): DiscoverCategory => ({
  category: name,
  kind,
  enabled: true,
  discoverReady: true,
  requestable: true,
  lists: ['popular'],
  providers: [],
  genres: [],
  attributions: [],
  releaseTypes: [],
  ...over,
})
const MOVIES = category('movies', 'movie')
const SERIES = category('series', 'series')
const MUSIC = category('music', 'album')
const PODCASTS = category('podcasts', 'podcast')

const follow = (id: number, kind: Follow['kind']): Follow => ({
  id,
  kind,
  titleId: `t${id}`,
  title: `Title ${id}`,
  category: kind === 'series' ? 'series' : 'music',
  createdAt: '2026-12-01T12:00:00Z',
})

function serve(categories: DiscoverCategory[], follows: Follow[] | 'fails' = []) {
  api.GET.mockImplementation((path: string) =>
    Promise.resolve(
      path === '/api/v1/discover'
        ? ok(categories)
        : path === '/api/v1/discover/highlights'
          ? ok([])
          : path === '/api/v1/follows'
            ? follows === 'fails'
              ? fail('internal', 500)
              : ok(follows)
            : ok({ items: [], next: null }),
    ),
  )
}

const discover = (me: unknown = NEW_MEMBER) =>
  renderWithProviders(
    <main>
      <DiscoverPage />
      <ReadAccount />
    </main>,
    { me },
  )

/** Reads the account again, as coming back to the window does. */
function ReadAccount() {
  const client = useQueryClient()
  return (
    <button onClick={() => void client.refetchQueries({ queryKey: ['auth', 'me'] })}>
      Read account
    </button>
  )
}

/** The card's lines once the follows are known. */
async function lines() {
  const card = await screen.findByRole('region', { name: 'Welcome to Starr' })
  await waitFor(() => expect(card.querySelector('[aria-busy]')).toBeNull())
  return within(card)
    .getAllByRole('listitem')
    .map((li) => li.querySelector('p')?.textContent)
}

describe('WelcomeCard', () => {
  beforeEach(() => {
    api.GET.mockReset()
    api.DELETE.mockReset()
    vi.mocked(toast.error).mockReset()
  })
  afterEach(async () => {
    await i18n.changeLanguage('en')
  })

  it('tells a music member their follows, requests and app, each with where to go', async () => {
    serve([MUSIC], [follow(1, 'artist'), follow(2, 'artist'), follow(3, 'label')])
    discover()
    expect(await lines()).toEqual([
      'You follow 2 artists: new releases arrive by themselves.',
      'Request any album.',
      'Listen in your music app.',
    ])
    const link = (name: string) => screen.getByRole('link', { name }).getAttribute('href')
    expect(link('Your artists')).toBe('/discover/music')
    expect(link('Search')).toBe('/search')
    expect(link('My services')).toBe('/services')
  })

  it('counts a single artist in the singular', async () => {
    serve([MUSIC], [follow(1, 'artist')])
    discover()
    expect((await lines())[0]).toBe('You follow 1 artist: new releases arrive by themselves.')
  })

  it('invites to follow artists while there are none', async () => {
    serve([MUSIC])
    discover()
    expect((await lines())[0]).toBe(
      'Follow your artists, and their new releases arrive by themselves.',
    )
    expect(screen.getByRole('link', { name: 'Find artists' }).getAttribute('href')).toBe(
      '/search?category=music',
    )
  })

  it('claims no number when the follows could not be read', async () => {
    serve([MUSIC], 'fails')
    discover()
    expect((await lines())[0]).toBe(
      'Follow your artists, and their new releases arrive by themselves.',
    )
  })

  it.each([
    [[MOVIES], ['Request any movie.', 'Watch in your own app.']],
    [
      [MOVIES, SERIES],
      [
        'Follow a series, and its new seasons arrive by themselves.',
        'Request any movie or series.',
        'Watch in your own app.',
      ],
    ],
    [[PODCASTS], ['Request any podcast.', 'Listen in your podcast app.']],
    [
      [MOVIES, SERIES, MUSIC],
      [
        'Follow your artists, and their new releases arrive by themselves.',
        'Follow a series, and its new seasons arrive by themselves.',
        'Request any movie, series, or album.',
        'Watch and listen in your own apps.',
      ],
    ],
  ])('has a line per action for the categories the member has (%#)', async (have, expected) => {
    serve(have)
    discover()
    expect(await lines()).toEqual(expected)
  })

  it('promises nothing where requests are not open', async () => {
    serve([MOVIES, category('music', 'album', { requestable: false })])
    discover()
    expect(await lines()).toEqual(['Request any movie.', 'Watch and listen in your own apps.'])
  })

  it('says nothing about the private category', async () => {
    serve([MOVIES, category('adult', 'scene')], [follow(1, 'scene')])
    discover()
    expect(await lines()).toEqual(['Request any movie.', 'Watch in your own app.'])
  })

  it('speaks German', async () => {
    await loadLanguage('de')
    await i18n.changeLanguage('de')
    serve([MOVIES, SERIES, MUSIC], [follow(1, 'artist'), follow(2, 'artist'), follow(3, 'series')])
    discover()
    const card = await screen.findByRole('region', { name: 'Willkommen bei Starr' })
    expect(await within(card).findByText(/^Du folgst 2 Künstlern:/)).toBeTruthy()
    expect(within(card).getByText(/^Du folgst 1 Serie:/)).toBeTruthy()
    expect(within(card).getByText('Frag jeden Film, jede Serie oder jedes Album an.')).toBeTruthy()
  })

  it.each([
    ['dismissed it or was there before', { ...LOCKED_MEMBER, welcome: false }],
    ['is not known yet', null],
  ])('stays away, and reads no follows, when the member %s', async (_, me) => {
    serve([MUSIC])
    discover(me)
    await screen.findByText('Nothing in this list right now.')
    expect(screen.queryByRole('region', { name: 'Welcome to Starr' })).toBeNull()
    expect(api.GET.mock.calls.some(([path]) => path === '/api/v1/follows')).toBe(false)
  })

  it('goes at once when dismissed, with focus on the page heading', async () => {
    serve([MUSIC])
    let answer: (value: unknown) => void = () => {}
    api.DELETE.mockReturnValue(new Promise((resolve) => (answer = resolve)))
    discover()
    const button = await screen.findByRole('button', { name: 'Got it' })
    act(() => button.focus())
    fireEvent.click(button)
    await waitFor(() =>
      expect(screen.queryByRole('region', { name: 'Welcome to Starr' })).toBeNull(),
    )
    expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }))
    expect(api.DELETE).toHaveBeenCalledWith('/api/v1/me/welcome')
    await act(async () => answer(ok(undefined, 204)))
    expect(screen.queryByRole('region', { name: 'Welcome to Starr' })).toBeNull()
    expect(toast.error).not.toHaveBeenCalled()
  })

  it('stays away when an older answer about the account arrives late', async () => {
    serve([MUSIC])
    let late: (value: unknown) => void = () => {}
    const others = api.GET.getMockImplementation()!
    api.GET.mockImplementation((path: string) =>
      path === '/api/v1/auth/me'
        ? new Promise((resolve) => (late = resolve))
        : (others(path) as unknown),
    )
    api.DELETE.mockResolvedValue(ok(undefined, 204))
    discover()
    const button = await screen.findByRole('button', { name: 'Got it' })
    fireEvent.click(screen.getByRole('button', { name: 'Read account' }))
    fireEvent.click(button)
    const gone = () => expect(screen.queryByRole('region', { name: 'Welcome to Starr' })).toBeNull()
    await waitFor(gone)
    await act(async () => {
      late(ok(NEW_MEMBER))
      // Query results reach the page in a later task.
      await new Promise((resolve) => setTimeout(resolve, 20))
    })
    gone()
  })

  it('comes back, and says why, when the server refuses', async () => {
    serve([MUSIC])
    api.DELETE.mockResolvedValue(fail('internal', 500))
    discover()
    fireEvent.click(await screen.findByRole('button', { name: 'Got it' }))
    await waitFor(() => expect(toast.error).toHaveBeenCalledOnce())
    expect(await screen.findByRole('region', { name: 'Welcome to Starr' })).toBeTruthy()
  })
})

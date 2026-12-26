import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { toast } from 'sonner'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { expectFocusNotOnBody } from '@/test/focus'
import { fail, ok, renderWithProviders } from '@/test/render'

import FollowArtistsPage from './FollowArtistsPage'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn(), PUT: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))
vi.mock('sonner', () => ({ toast: { error: vi.fn() } }))

const HOUR = 3_600_000
const artist = (name: string, over: object = {}) => ({
  name,
  msHeard: 12 * HOUR,
  plays: 200,
  lastPlayedAt: '2026-12-01T08:00:00Z',
  state: 'matched',
  mbid: `id-${name}`,
  following: false,
  candidates: [],
  ...over,
})
const open = (name: string) => artist(name, { state: 'open', mbid: null })
const RIVA = [
  { mbid: 'riva-1', name: 'Riva', disambiguation: 'singer', country: 'AT', type: 'Person' },
  { mbid: 'riva-2', name: 'Riva', disambiguation: null, country: null, type: null },
]
const unclear = () => artist('Riva', { state: 'choose', mbid: null, candidates: RIVA })

/** What the server says now; a test changes it as the server would. */
let state: {
  list: { matching: string; artists: object[] }
  plays: number
  requestable: boolean
  mode: 'auto' | 'approval'
  quotas: object[]
}
const started = () => api.POST.mock.calls.filter(([path]) => path.endsWith('/matching')).length
const followed = () =>
  api.POST.mock.calls.filter(([path]) => path.endsWith('/follows')).map(([, o]) => o.body.mbids)

beforeEach(() => {
  vi.mocked(toast.error).mockClear()
  state = {
    list: { matching: 'idle', artists: [] },
    plays: 5_000,
    requestable: true,
    mode: 'auto',
    quotas: [],
  }
  api.GET.mockReset().mockImplementation((path: string) => {
    if (path === '/api/v1/me/plays/artists') {
      // Like a network: never in the same breath as the call.
      const list = structuredClone(state.list)
      return new Promise((resolve) => setTimeout(() => resolve(ok(list)), 1))
    }
    if (path === '/api/v1/me/plays') return Promise.resolve(ok({ plays: state.plays }))
    if (path === '/api/v1/me/quotas') return Promise.resolve(ok({ quotas: state.quotas }))
    if (path === '/api/v1/me') {
      const music = { category: 'music', enabled: true, requestMode: state.mode }
      return Promise.resolve(ok({ entitlements: [music] }))
    }
    if (path === '/api/v1/follows') return Promise.resolve(ok([]))
    return Promise.resolve(
      ok([{ category: 'music', enabled: true, requestable: state.requestable }]),
    )
  })
  api.POST.mockReset().mockImplementation((path: string, options?: { body: { mbids: string[] } }) =>
    Promise.resolve(
      path.endsWith('/follows')
        ? ok({ created: options?.body.mbids.length, alreadyFollowing: 0 })
        : ok(undefined, 202),
    ),
  )
  api.PUT.mockReset().mockResolvedValue(ok(undefined, 204))
})

const show = async () => {
  const view = renderWithProviders(<FollowArtistsPage />)
  await screen.findByRole('list', { name: 'Your artists, most played first' })
  // The names are looked up from here on.
  await waitFor(() => expect(started()).toBe(1))
  return view
}
const readAgain = async (view: { client: { invalidateQueries: () => Promise<void> } }) =>
  act(() => view.client.invalidateQueries())
const tick = (name: string) => screen.getByRole('checkbox', { name })
const isTicked = (name: string) => tick(name).getAttribute('aria-checked') === 'true'
const press = (name: string | RegExp) => fireEvent.click(screen.getByRole('button', { name }))
const names = () => screen.getAllByRole('checkbox').map((box) => box.closest('li')?.textContent)

describe('Follow your artists', () => {
  it('says that names are looked up', async () => {
    state.list.artists = [artist('Ada')]
    await show()
    expect(screen.getByText(/looks up the artists’ names in a music database/)).toBeTruthy()
  })

  it('starts once the list is read, so the answer after that says it is under way', async () => {
    const usual = api.GET.getMockImplementation() as (path: string) => Promise<unknown>
    let answer = () => {}
    const slow = new Promise<void>((resolve) => (answer = resolve))
    api.GET.mockImplementation(async (path: string) => {
      const now = await usual(path)
      if (path === '/api/v1/me/plays/artists') await slow
      return now
    })
    state.list.artists = [open('Ada')]
    renderWithProviders(<FollowArtistsPage />)
    await waitFor(() =>
      expect(api.GET.mock.calls.map(([path]) => path)).toContain('/api/v1/me/plays'),
    )
    await act(() => Promise.resolve())
    expect(started()).toBe(0)
    state.list.matching = 'running'
    answer()
    expect(await screen.findByText('0 of 1 names looked up')).toBeTruthy()
    expect(started()).toBe(1)
  })

  it('follows what is ticked and says before what that does', async () => {
    state.list.artists = [artist('Ada'), artist('Bo'), artist('Cleo', { following: true })]
    await show()
    expect(screen.queryByRole('region', { name: 'What following does' })).toBeNull()
    fireEvent.click(tick('Ada'))
    fireEvent.click(tick('Bo'))
    const bar = screen.getByRole('region', { name: 'What following does' })
    expect(bar.textContent).toContain('requests what they released in the last 30 days')
    expect(bar.textContent).not.toMatch(/approval/)
    state.list.artists = state.list.artists.map((a) => ({ ...a, following: true }))
    press('Follow 2 artists')
    const done = await screen.findByRole('heading', { name: 'You now follow 2 artists' })
    expect(followed()).toEqual([['id-Ada', 'id-Bo']])
    expect(document.activeElement).toBe(done)
    expect(screen.getByRole('link', { name: 'Your artists' }).getAttribute('href')).toBe(
      '/discover/music',
    )
    expect(screen.queryByRole('region', { name: 'What following does' })).toBeNull()
  })

  it('marks who is followed already, and takes no tick there', async () => {
    state.list.artists = [artist('Ada'), artist('Cleo', { following: true })]
    await show()
    expect(tick('Cleo').hasAttribute('disabled')).toBe(true)
    expect(within(tick('Cleo').closest('li') as HTMLElement).getByText('Following')).toBeTruthy()
    press('Top 25')
    expect(screen.getByRole('button', { name: 'Follow 1 artist' })).toBeTruthy()
  })

  it('keeps ticks and order while names are found', async () => {
    state.list = { matching: 'running', artists: [open('Ada'), open('Bo'), artist('Cleo')] }
    const view = await show()
    press('Top 25')
    expect(screen.getByRole('button', { name: 'Follow 1 artist' })).toBeTruthy()
    expect(screen.getByText('2 not looked up yet')).toBeTruthy()
    // Bo was played meanwhile and is ahead now; somebody new is there, too.
    state.list.artists = [artist('Bo'), artist('Dan'), artist('Ada'), artist('Cleo')]
    await readAgain(view)
    await screen.findByRole('button', { name: 'Follow 3 artists' })
    expect(names().map((text) => text?.slice(0, 3))).toEqual(['Ada', 'Bo1', 'Cle', 'Dan'])
    expect(isTicked('Ada')).toBe(true)
    expect(isTicked('Dan')).toBe(false)
  })

  it('asks who is meant, with the words that tell them apart', async () => {
    state.list.artists = [unclear(), artist('Bo')]
    await show()
    press('Which one? Riva')
    const choice = screen.getByRole('group', { name: 'Which Riva?' })
    expect(within(choice).getByText('singer · Austria · Person')).toBeTruthy()
    expect(within(choice).getByText('No further details')).toBeTruthy()
    // The rest goes on meanwhile.
    fireEvent.click(tick('Bo'))
    const chosen = artist('Riva', { mbid: 'riva-1' })
    state.list.artists = [chosen, artist('Bo')]
    fireEvent.click(within(choice).getByText('singer · Austria · Person'))
    await screen.findByRole('button', { name: 'Follow 2 artists' })
    expect(api.PUT.mock.calls[0]?.[1].body).toEqual({ name: 'Riva', mbid: 'riva-1' })
    expect(screen.queryByRole('group', { name: 'Which Riva?' })).toBeNull()
    expectFocusNotOnBody()

    // A slip of the finger: the server wants the first answer taken back.
    press('Change Riva')
    fireEvent.click(screen.getByText('No further details'))
    await waitFor(() => expect(api.PUT).toHaveBeenCalledTimes(3))
    expect(api.PUT.mock.calls.slice(1).map(([, o]) => o.body.mbid)).toEqual([null, 'riva-2'])
  })

  it('sends "none of these", and unticks the name', async () => {
    state.list.artists = [unclear()]
    await show()
    fireEvent.click(tick('Riva'))
    press('Clear up 1 name')
    const none = await screen.findByRole('button', { name: 'None of these' })
    state.list.artists = [artist('Riva', { state: 'dismissed', mbid: null, candidates: RIVA })]
    fireEvent.click(none)
    await screen.findByText('None of them')
    expect(api.PUT.mock.calls[0]?.[1].body).toEqual({ name: 'Riva', mbid: null })
    expect(screen.queryByRole('region', { name: 'What following does' })).toBeNull()
  })

  it('shows a pick at once, and takes back each that fails, with its tick', async () => {
    const more = RIVA.map((c) => ({ ...c, mbid: `x-${c.mbid}`, name: 'Vell' }))
    const vell = artist('Vell', { state: 'choose', mbid: null, candidates: more })
    state.list.artists = [unclear(), vell]
    await show()
    const refuse: (() => void)[] = []
    api.PUT.mockImplementation(
      () => new Promise((resolve) => refuse.push(() => resolve(fail('internal', 500)))),
    )
    press('Which one? Riva')
    fireEvent.click(screen.getByText('singer · Austria · Person'))
    await screen.findByRole('button', { name: 'Follow 1 artist' })
    expect(isTicked('Riva')).toBe(true)
    press('Which one? Vell')
    const choice = screen.getByRole('group', { name: /Vell/ })
    fireEvent.click(within(choice).getByText('No further details'))
    await screen.findByRole('button', { name: 'Follow 2 artists' })
    // One after another, so two answers for a name cannot overtake each other.
    expect(api.PUT).toHaveBeenCalledTimes(1)
    await act(async () => refuse[0]?.())
    await screen.findByRole('button', { name: 'Which one? Riva' })
    expect(isTicked('Riva')).toBe(false)
    expect(toast.error).toHaveBeenCalledTimes(1)
    await waitFor(() => expect(api.PUT).toHaveBeenCalledTimes(2))
    await act(async () => refuse[1]?.())
    await screen.findByRole('button', { name: 'Which one? Vell' })
    expect(toast.error).toHaveBeenCalledTimes(2)
  })

  it('keeps showing a pick when an older list arrives, and follows only once it is stored', async () => {
    state.list.artists = [unclear(), artist('Ada')]
    const view = await show()
    let store = () => {}
    api.PUT.mockImplementation(() => new Promise((r) => (store = () => r(ok(undefined, 204)))))
    fireEvent.click(tick('Ada'))
    press('Which one? Riva')
    fireEvent.click(screen.getByText('singer · Austria · Person'))
    await screen.findByRole('button', { name: 'Follow 2 artists' })
    await readAgain(view)
    press('Follow 2 artists')
    await act(() => Promise.resolve())
    expect(followed()).toEqual([])
    state.list.artists = [artist('Riva', { mbid: 'riva-1' }), artist('Ada')]
    await act(async () => store())
    await waitFor(() => expect(followed()).toEqual([['riva-1', 'id-Ada']]))
  })

  it('follows the others when the pick before did not work', async () => {
    state.list.artists = [unclear(), artist('Ada')]
    await show()
    api.PUT.mockResolvedValue(fail('plays.artist_not_offered', 409))
    fireEvent.click(tick('Ada'))
    press('Which one? Riva')
    fireEvent.click(screen.getByText('singer · Austria · Person'))
    await screen.findByRole('button', { name: /Follow [12] artist/ })
    press(/Follow [12] artist/)
    await waitFor(() => expect(followed()).toEqual([['id-Ada']]))
  })

  it('claims nothing when the only pick did not work', async () => {
    state.list.artists = [unclear()]
    await show()
    let refuse = () => {}
    api.PUT.mockImplementation(
      () => new Promise((r) => (refuse = () => r(fail('plays.artist_not_offered', 409)))),
    )
    api.POST.mockResolvedValue(ok({ created: 0, alreadyFollowing: 0 }))
    press('Which one? Riva')
    fireEvent.click(screen.getByText('singer · Austria · Person'))
    fireEvent.click(await screen.findByRole('button', { name: 'Follow 1 artist' }))
    await act(async () => refuse())
    await waitFor(() => expect(followed()).toEqual([[]]))
    await act(() => new Promise((resolve) => setTimeout(resolve, 20)))
    expect(screen.queryByText('You follow them already')).toBeNull()
  })

  it('takes a preset from who is heard most now, not from what was shown first', async () => {
    const few = Array.from({ length: 30 }, (_, i) => artist(`Old ${i}`))
    state.list.artists = few
    const view = await show()
    state.list.artists = [artist('New'), ...few]
    await readAgain(view)
    await screen.findByRole('checkbox', { name: 'New' })
    press('Top 25')
    expect(isTicked('New')).toBe(true)
    expect(isTicked('Old 23')).toBe(true)
    expect(isTicked('Old 24')).toBe(false)
  })

  it('does not begin with a list from an earlier visit', async () => {
    state.list.artists = [artist('Small')]
    const client = new QueryClient()
    client.setQueryData(['me', 'plays', 'artists'], { matching: 'idle', artists: [artist('Old')] })
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter>
          <FollowArtistsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )
    await screen.findByRole('checkbox', { name: 'Small' })
    expect(screen.queryByRole('checkbox', { name: 'Old' })).toBeNull()
  })

  it('waits until it can say what becomes of the requests', async () => {
    const usual = api.GET.getMockImplementation() as (path: string) => Promise<unknown>
    let refuse = () => {}
    api.GET.mockImplementation((path: string) =>
      path === '/api/v1/me/quotas'
        ? new Promise((resolve) => (refuse = () => resolve(fail('internal', 500))))
        : usual(path),
    )
    state.list.artists = [artist('Ada')]
    await show()
    fireEvent.click(tick('Ada'))
    const button = screen.getByRole('button', { name: 'Follow 1 artist' })
    fireEvent.click(button)
    expect(button.getAttribute('aria-disabled')).toBe('true')
    expect(followed()).toEqual([])
    await act(async () => refuse())
    await screen.findByText(/They may have to wait for approval/)
    fireEvent.click(button)
    await waitFor(() => expect(followed()).toEqual([['id-Ada']]))
  })

  it('counts an artist with two names once', async () => {
    state.list.artists = [artist('Ada'), artist('Ada B', { mbid: 'id-Ada' })]
    await show()
    expect(screen.getByText(/same artist as Ada/)).toBeTruthy()
    fireEvent.click(tick('Ada B'))
    expect(isTicked('Ada')).toBe(true)
    press('Follow 1 artist')
    await waitFor(() => expect(followed()).toEqual([['id-Ada']]))
  })

  it('says when requests wait for approval', async () => {
    state.mode = 'approval'
    state.list.artists = [artist('Ada')]
    await show()
    fireEvent.click(tick('Ada'))
    expect(await screen.findByText(/These requests wait for approval/)).toBeTruthy()
  })

  it('says what is left of a quota', async () => {
    state.quotas = [{ category: 'music', limit: 5, days: 7, used: 3, requestMode: 'auto' }]
    state.list.artists = [artist('Ada')]
    await show()
    fireEvent.click(tick('Ada'))
    expect(
      await screen.findByText(/You have used 3 of 5 albums in the last 7 days\. What goes over/),
    ).toBeTruthy()
  })

  it('can be used while names cannot be looked up', async () => {
    state.list = { matching: 'paused', artists: [artist('Ada'), open('Bo')] }
    await show()
    expect(screen.getByRole('status').textContent).toMatch(/tries again by itself/)
    press('Top 25')
    expect(screen.getByRole('button', { name: 'Follow 1 artist' })).toBeTruthy()
  })

  it('offers to look up again what was left out', async () => {
    state.list.artists = [open('Ada')]
    await show()
    const again = await screen.findByRole('button', { name: 'Look them up' })
    again.focus()
    fireEvent.click(again)
    await waitFor(() => expect(started()).toBe(2))
    expectFocusNotOnBody()
  })

  it('says why nobody is there', async () => {
    state.plays = 0
    const view = renderWithProviders(<FollowArtistsPage />)
    await screen.findByRole('heading', { name: 'Nothing in your history yet' })
    view.unmount()
    state.plays = 12
    renderWithProviders(<FollowArtistsPage />)
    expect(await screen.findByText(/five hours in all, or one hour/)).toBeTruthy()
  })

  it('says when all are followed', async () => {
    state.list.artists = [artist('Ada', { following: true })]
    await show()
    expect(screen.getByText('You already follow all of them.')).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Top 25' })).toBeNull()
  })

  it('says when nobody is left, though not all are followed', async () => {
    state.list.artists = [
      artist('Ada', { following: true }),
      artist('Bo', { state: 'notFound', mbid: null }),
    ]
    await show()
    expect(screen.getByText('There is nobody left to follow here.')).toBeTruthy()
  })

  it('keeps the focus on "Select none"', async () => {
    state.list.artists = [artist('Ada')]
    await show()
    fireEvent.click(tick('Ada'))
    const none = screen.getByRole('button', { name: 'Select none' })
    none.focus()
    fireEvent.click(none)
    expect(isTicked('Ada')).toBe(false)
    expect(document.activeElement).toBe(none)
    expect(none.hasAttribute('disabled')).toBe(false)
  })

  it('looks nothing up for a member who cannot follow artists', async () => {
    state.requestable = false
    renderWithProviders(<FollowArtistsPage />)
    await screen.findByRole('heading', { name: 'You can’t follow artists right now' })
    expect(started()).toBe(0)
  })

  it('reads the list again when an artist is not settled any more', async () => {
    state.list.artists = [artist('Ada')]
    await show()
    fireEvent.click(tick('Ada'))
    api.POST.mockResolvedValue(fail('plays.artist_not_matched', 422))
    state.list.artists = [unclear()]
    press('Follow 1 artist')
    expect(await screen.findByRole('checkbox', { name: 'Riva' })).toBeTruthy()
  })
})

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import i18n from 'i18next'
import { Route, Routes } from 'react-router'
import { toast } from 'sonner'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { MixAbout, MixReason } from '@/api/mixes'
import { loadLanguage } from '@/lib/language'
import { expectFocusNotOnBody } from '@/test/focus'
import { aMix, aroundNova, MIXES_OFF, mixesOn } from '@/test/mixes'
import { fail, ok, renderWithProviders } from '@/test/render'
import { Toaster } from '@/components/ui/sonner'

import MixPage from './MixPage'
import { useMixWords } from './words'

const api = vi.hoisted(() => ({
  GET: vi.fn(),
  PUT: vi.fn(),
  PATCH: vi.fn(),
  POST: vi.fn(),
  DELETE: vi.fn(),
}))
vi.mock('@/api/client', () => ({ api }))

const artist = (name: string) => ({ id: `id-${name}`, name })
const track = (n: number, overrides: object = {}) => ({
  id: n,
  artists: [artist(`Artist ${n}`)],
  title: `Song ${n}`,
  artist: `Artist ${n}`,
  durationMs: 180_000,
  inLibrary: true,
  reason: { kind: 'beside', sessions: 31, plays: 9 },
  ...overrides,
})

const STATEMENTS = '/api/v1/me/mixes/statements'
const BUILT = new Date().toISOString()
const nova = (overrides: object = {}) => aroundNova({ builtAt: BUILT, ...overrides })

let state: ReturnType<typeof mixesOn>
let tracks: object
let said: object[]
/** The server's answers for everything but the tracks. */
const answer = (path: string) =>
  path === '/api/v1/me/mixes' ? ok(state) : path === STATEMENTS ? ok(said) : tracks
beforeEach(() => {
  said = []
  state = mixesOn([nova()])
  tracks = ok({ builtAt: BUILT, tracks: Array.from({ length: 20 }, (_, n) => track(n + 1)) })
  api.GET.mockReset().mockImplementation((path: string) => Promise.resolve(answer(path)))
  api.PUT.mockReset().mockImplementation(() => Promise.resolve(ok(state)))
})

const open = (path = 'aroundArtist') =>
  renderWithProviders(
    <>
      <Routes>
        <Route path="/for-you/mixes/:family/:slot?" element={<MixPage />} />
      </Routes>
      <Toaster />
    </>,
    { path: `/for-you/mixes/${path}` },
  )

describe('a mix', () => {
  it('says why it exists, how long it is and when it is renewed', async () => {
    open()
    expect(await screen.findByRole('heading', { level: 1, name: 'Around Nova' })).toBeTruthy()
    expect(screen.getByText(/You've played Nova 186 times/).textContent).toBe(
      "You've played Nova 186 times. Added to that are 12 artists you played in the same sessions. About every fifth track is by Nova.",
    )
    const facts = await screen.findByText(/20 tracks, 1 h/)
    expect(facts.textContent).toContain(
      "Put together today. You'll find it in your music app under Playlists.",
    )
    expect(facts.textContent).toContain('The next one comes next Monday.')
    expect(screen.getByRole('link', { name: 'All mixes' }).getAttribute('href')).toBe('/for-you')
  })

  it('shows the first tracks with their reasons, then all, and goes on from there', async () => {
    open()
    const button = await screen.findByRole('button', { name: 'Show all 20 tracks' })
    const list = within(screen.getByRole('region', { name: 'Why these tracks' }))
    const rows = list.getAllByRole('listitem')
    expect(rows).toHaveLength(8)
    expect(rows[0].textContent).toContain('Song 1')
    expect(rows[0].textContent).toContain('Played 9 times, 31 sessions with Nova')
    fireEvent.click(button)
    expect(list.getAllByRole('listitem')).toHaveLength(20)
    expect(screen.queryByRole('button', { name: /Show all/ })).toBeNull()
    expect(document.activeElement?.textContent).toContain('Song 9')
    expectFocusNotOnBody()
  })

  it('says of one for an occasion that it goes by the sound, and can be wrong', async () => {
    const about = { kind: 'occasion', songs: 1234 }
    state = mixesOn([nova({ family: 'party', title: 'Party', about })])
    const reason = { kind: 'artistPlayed', plays: 9 }
    tracks = ok({ builtAt: BUILT, tracks: [track(1, { reason })] })
    open('party')
    expect(
      await screen.findByText(/Picked from 1,234 songs here that sound like a party/),
    ).toHaveProperty('textContent', expect.stringContaining('can be wrong'))
    expect(
      await screen.findByText('Never played, the artist 9 times; fits by its sound'),
    ).toBeTruthy()
  })

  it('marks a track the library no longer has, and does not count it', async () => {
    tracks = ok({
      builtAt: BUILT,
      tracks: [
        track(1),
        track(2, { inLibrary: false }),
        track(3, { reason: null, durationMs: null }),
      ],
    })
    open()
    const gone = (await screen.findByText('Song 2')).closest('li') as HTMLElement
    expect(gone.textContent).toContain('No longer in the library')
    // Not the length either: it is not known of all.
    expect(screen.getByText(/^2 tracks\./)).toBeTruthy()
  })

  it('can be tried again when the tracks cannot be loaded', async () => {
    tracks = fail('unavailable', 503)
    open()
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeTruthy()
    expect(screen.getByRole('heading', { level: 1, name: 'Around Nova' })).toBeTruthy()
  })

  it('does not say it is in the app when it is not', async () => {
    state = mixesOn([nova({ state: 'waiting', delayed: true, tracks: null })])
    open()
    expect(await screen.findByText('Song 1')).toBeTruthy()
    expect(screen.getByText(/The new mix is ready/)).toBeTruthy()
    expect(screen.queryByText(/in your music app under Playlists/)).toBeNull()
  })

  it('turns its kind off, and then says so without any tracks', async () => {
    open()
    const toggle = await screen.findByRole('switch', { name: 'Around an artist' })
    state = mixesOn([aMix('aroundArtist', { state: 'off', enabled: false })])
    fireEvent.click(toggle)
    expect(await screen.findByText('This mix is turned off.')).toBeTruthy()
    expect(screen.queryByText('Song 1')).toBeNull()
    expect(api.PUT).toHaveBeenCalledWith('/api/v1/me/mixes/{family}', {
      params: { path: { family: 'aroundArtist' } },
      body: { enabled: false },
    })
  })

  it('asks for the slot of one of "Your mixes"', async () => {
    const corner = {
      slot: 2,
      state: 'inApp',
      title: 'Artist A and more',
      builtAt: '2026-12-22T04:00:00Z',
      about: { kind: 'yourMix', plays: 300 },
    }
    state = mixesOn([aMix('yourMixes', corner)])
    open('yourMixes/2')
    expect(await screen.findByRole('heading', { level: 1, name: 'Artist A and more' })).toBeTruthy()
    await waitFor(() =>
      expect(api.GET).toHaveBeenCalledWith('/api/v1/me/mixes/{family}/tracks', {
        params: { path: { family: 'yourMixes' }, query: { slot: 2 } },
      }),
    )
  })

  it.each(['somethingElse', 'yourMixes/9', 'yourMixes', 'aroundArtist/1'])(
    'is not found for %s',
    async (path) => {
      open(path)
      await waitFor(() => expect(screen.queryByText('Loading your mixes…')).toBeNull())
      expect(screen.queryByRole('heading', { level: 1 })).toBeNull()
    },
  )

  it('is not found while mixes are off', async () => {
    state = MIXES_OFF
    open()
    await waitFor(() => expect(screen.queryByText('Loading your mixes…')).toBeNull())
    expect(screen.queryByRole('switch')).toBeNull()
  })
})

describe('a mix that is not simply in the app', () => {
  it('says that mixes rest without an account, and announces no next one', async () => {
    state = mixesOn([nova()], { availability: 'noAccount' })
    open()
    expect(await screen.findByText(/so your mixes rest/)).toBeTruthy()
    expect(screen.queryByText(/next Monday/)).toBeNull()
  })

  it('has only its name when Starr no longer has what is in the playlist', async () => {
    state = mixesOn([nova({ builtAt: null, about: null, coverVersion: null })])
    open()
    expect(await screen.findByRole('heading', { level: 1, name: 'Around Nova' })).toBeTruthy()
    expect(screen.queryByRole('heading', { name: 'Why these tracks' })).toBeNull()
    expect(api.GET).not.toHaveBeenCalledWith('/api/v1/me/mixes/{family}/tracks', expect.anything())
  })

  it('shows no tracks of the next one under the title of this one', async () => {
    const next = new Date(Date.now() + 1000).toISOString()
    tracks = ok({ builtAt: next, tracks: [track(1)] })
    let asked = 0
    api.GET.mockImplementation((path: string) => {
      if (path !== '/api/v1/me/mixes') return Promise.resolve(answer(path))
      asked += 1
      const mix = asked === 1 ? nova() : nova({ builtAt: next, title: 'Around Kestrel' })
      return Promise.resolve(ok(mixesOn([mix])))
    })
    open()
    expect(await screen.findByText('Song 1')).toBeTruthy()
    expect(screen.getByRole('heading', { level: 1, name: 'Around Kestrel' })).toBeTruthy()
  })

  it('starts one afresh the member changed, and keeps the focus', async () => {
    state = mixesOn([nova({ state: 'letGo', enabled: false, builtAt: null, coverVersion: null })])
    open()
    const again = await screen.findByRole('button', { name: 'Around Nova: make a new one' })
    // It is off: nothing would disappear.
    expect(screen.queryByText(/disappears from your music app/)).toBeNull()
    state = mixesOn()
    again.focus()
    fireEvent.click(again)
    expect(await screen.findByText(/putting the first one together/)).toBeTruthy()
    await waitFor(() => expect(document.activeElement?.tagName).toBe('H1'))
  })

  it.each([
    [{ state: 'removing', enabled: false }, /will be gone from your music app soon/],
    [
      {
        state: 'tooLittle',
        shortage: { plays: null, artists: null, tracks: { found: 3, needed: 20 }, noLead: null },
      },
      /Only 3 tracks fit so far/,
    ],
  ])('says where it stands: %o', async (overrides, text) => {
    state = mixesOn([aMix('aroundArtist', overrides)])
    open()
    expect(await screen.findByText(text)).toBeTruthy()
  })

  it('has no switch while mixes as a whole are off and it is being removed', async () => {
    state = { ...MIXES_OFF, mixes: [aMix('aroundArtist', { state: 'removing' })] }
    open()
    expect(await screen.findByText(/will be gone/)).toBeTruthy()
    expect(screen.queryByRole('switch')).toBeNull()
  })
})

describe('telling the mixes about an artist', () => {
  const NOVA = artist('Nova')
  const KESTREL = artist('Kestrel')
  /** Two by Nova, one of them with Kestrel, then six by others. */
  const songs = () => [
    track(1, { artist: 'Nova', artists: [NOVA] }),
    track(2, { artist: 'Nova & Kestrel', artists: [NOVA, KESTREL] }),
    ...[3, 4, 5, 6, 7, 8].map((n) => track(n)),
  ]
  const statement = (kind: string, about = NOVA, id = 7) => ({
    id,
    kind,
    artist: about,
    statedAt: BUILT,
  })
  const row = (n: number) => screen.queryByText(`Song ${n}`)?.closest('li') ?? null
  const menuOf = (n: number) =>
    screen.findByRole('button', { name: `Tell your mixes about “Song ${n}”` })
  async function openMenu(n: number) {
    const button = await menuOf(n)
    button.focus()
    fireEvent.keyDown(button, { key: 'Enter' })
    return within(await screen.findByRole('menu'))
  }
  const item = (menu: ReturnType<typeof within>, name: RegExp) =>
    menu.getByRole('menuitem', { name })
  /** The server took it, and has changed nothing yet. */
  /** The statements can be read once, so that only the page itself can put them right again. */
  const readOnce = () => {
    let read = false
    api.GET.mockImplementation((path: string) => {
      if (path !== STATEMENTS) return Promise.resolve(answer(path))
      if (read) return new Promise(() => undefined)
      read = true
      return Promise.resolve(ok(said))
    })
  }
  const accept = (kind: string, status = 201) =>
    api.POST.mockReset().mockImplementation(() => {
      said = [statement(kind)]
      return Promise.resolve(ok(statement(kind), status))
    })

  beforeEach(() => {
    toast.dismiss()
    // Not around the artist it is about: that one is made anew.
    state = mixesOn([
      aMix('onRepeat', { ...nova(), family: 'onRepeat', title: 'On repeat', about: null }),
    ])
    tracks = ok({ builtAt: BUILT, tracks: songs() })
    api.POST.mockReset()
    api.DELETE.mockReset().mockImplementation(() => {
      said = []
      return Promise.resolve(ok(undefined, 204))
    })
  })
  afterEach(() => void vi.useRealTimers())

  it('offers both statements, what they do, and what stays as it is', async () => {
    open('onRepeat')
    const menu = await openMenu(1)
    expect(menu.getAllByRole('menuitem').map(({ textContent }) => textContent)).toEqual([
      'Not this artistNova stays out of all your mixes until you take it back.',
      "That was a phaseYour next mixes won't count what you've played of Nova so far.",
    ])
    expect(screen.getAllByText(/Your history, your insights/)).toHaveLength(1)
  })

  it('asks which of several artists is meant', async () => {
    accept('notThisArtist')
    open('onRepeat')
    const menu = await openMenu(2)
    const not = within(menu.getByRole('group', { name: /^Not this artist/ }))
    expect(not.getAllByRole('menuitem').map((one) => one.textContent)).toEqual(['Nova', 'Kestrel'])
    const phase = within(menu.getByRole('group', { name: /^That was a phase/ }))
    expect(phase.getAllByRole('menuitem')).toHaveLength(2)
    fireEvent.click(not.getByRole('menuitem', { name: 'Kestrel' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith(STATEMENTS, {
        body: { kind: 'notThisArtist', track: 2, artist: KESTREL.id },
      }),
    )
  })

  it('has no menu for a track that names nobody', async () => {
    tracks = ok({ builtAt: BUILT, tracks: [track(1, { artists: [] }), track(2)] })
    open('onRepeat')
    await menuOf(2)
    expect(within(row(1) as HTMLElement).queryByRole('button')).toBeNull()
  })

  it('takes the tracks away at once, also those with others, and keeps the focus', async () => {
    let done: (value: unknown) => void = () => undefined
    api.POST.mockImplementation(() => new Promise((resolve) => (done = resolve)))
    open('onRepeat')
    fireEvent.click(item(await openMenu(1), /Not this artist/))
    await waitFor(() => expect(row(1)).toBeNull())
    expect(row(2)).toBeNull()
    expect(screen.getByText(/^6 tracks/)).toBeTruthy()
    await waitFor(async () => expect(document.activeElement).toBe(await menuOf(3)))
    said = [statement('notThisArtist')]
    done(ok(statement('notThisArtist'), 201))
    expect(await screen.findByText('Nova is out of your mixes.')).toBeTruthy()
    expect(row(1)).toBeNull()
  })

  it('takes it back also while the tracks are still fading out', async () => {
    accept('notThisArtist')
    open('onRepeat')
    fireEvent.click(item(await openMenu(1), /Not this artist/))
    await waitFor(() => expect(row(1)?.hasAttribute('inert')).toBe(true))
    // Its menu went at once, and the focus on to the next track's.
    expect(within(row(1) as HTMLElement).queryByRole('button', { hidden: true })).toBeNull()
    await waitFor(async () => expect(document.activeElement).toBe(await menuOf(3)))
    fireEvent.click(await screen.findByRole('button', { name: 'Undo' }))
    await waitFor(() => expect(row(1)?.hasAttribute('inert')).toBe(false))
    expect(await menuOf(1)).toBeTruthy()
    expectFocusNotOnBody()
  })

  it('brings them back and says why when it did not work', async () => {
    readOnce()
    api.POST.mockImplementation(() => Promise.resolve(fail('mixes.track_not_found', 404)))
    open('onRepeat')
    fireEvent.click(item(await openMenu(1), /Not this artist/))
    expect(await screen.findByText(/no longer in any of your mixes/)).toBeTruthy()
    await waitFor(() => expect(row(1)).toBeTruthy())
    expect(screen.queryByRole('button', { name: 'Undo' })).toBeNull()
  })

  it('takes it back with undo', async () => {
    accept('notThisArtist')
    open('onRepeat')
    fireEvent.click(item(await openMenu(1), /Not this artist/))
    const undo = await screen.findByRole('button', { name: 'Undo' })
    undo.focus()
    fireEvent.click(undo)
    await waitFor(() => expect(row(1)).toBeTruthy())
    expect(api.DELETE).toHaveBeenCalledWith('/api/v1/me/mixes/statements/{id}', {
      params: { path: { id: 7 } },
    })
    expect(await screen.findByText('Nova may be in your mixes again.')).toBeTruthy()
    expectFocusNotOnBody()
  })

  it('leaves the tracks out again when undo did not work', async () => {
    readOnce()
    accept('notThisArtist')
    api.DELETE.mockImplementation(() => Promise.resolve(fail('internal', 500)))
    open('onRepeat')
    fireEvent.click(item(await openMenu(1), /Not this artist/))
    fireEvent.click(await screen.findByRole('button', { name: 'Undo' }))
    expect(await screen.findByText(/Something went wrong/)).toBeTruthy()
    await waitFor(() => expect(row(1)).toBeNull())
  })

  it('says that a phase counts from the next mixes, and leaves the tracks', async () => {
    accept('phase')
    open('onRepeat')
    fireEvent.click(item(await openMenu(1), /That was a phase/))
    expect(await screen.findByText(/stops counting with your next mixes/)).toBeTruthy()
    expect(screen.getByRole('button', { name: 'Undo' })).toBeTruthy()
    expect(row(1)).toBeTruthy()
  })

  it('offers no undo for what was said before: that would take back the earlier one', async () => {
    accept('phase', 200)
    open('onRepeat')
    fireEvent.click(item(await openMenu(1), /That was a phase/))
    expect(await screen.findByText(/stops counting with your next mixes/)).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Undo' })).toBeNull()
  })

  it('shows no track the member does not want, also when the server is still at it', async () => {
    said = [statement('notThisArtist')]
    open('onRepeat')
    await screen.findByText('Song 3')
    await waitFor(() => expect(row(1)).toBeNull())
  })

  it('says that a mix around the artist is made anew, follows by itself, and stops', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    accept('notThisArtist')
    state = mixesOn([nova()])
    open()
    fireEvent.click(item(await openMenu(1), /Not this artist/))
    expect(await screen.findByText(/is putting this mix together anew/)).toBeTruthy()
    const next = new Date(Date.now() + 1000).toISOString()
    state = mixesOn([
      nova({
        builtAt: next,
        title: 'Around Kestrel',
        about: { kind: 'aroundArtist', artist: 'Kestrel', plays: 90, beside: 8 },
      }),
    ])
    tracks = ok({ builtAt: next, tracks: [21, 22, 23, 24, 25].map((n) => track(n)) })
    await act(() => vi.advanceTimersByTimeAsync(3_500))
    expect(await screen.findByText('Song 21')).toBeTruthy()
    expect(screen.getByRole('heading', { level: 1, name: 'Around Kestrel' })).toBeTruthy()
    expect(screen.getByText('Starr has put this mix together anew.')).toBeTruthy()
    expect(screen.queryByText(/is putting this mix together anew/)).toBeNull()
    expectFocusNotOnBody()

    // The others are done too: nothing is on its way any more.
    state.mixes = state.mixes.map((mix) => ({ ...mix, state: 'inApp' }))
    await act(() => vi.advanceTimersByTimeAsync(60_000))
    api.GET.mockClear()
    await act(() => vi.advanceTimersByTimeAsync(50_000))
    expect(api.GET.mock.calls.length).toBeLessThanOrEqual(2)
  })

  it('says that a mix around a duo is made anew when one of them is unwanted', async () => {
    accept('notThisArtist')
    state = mixesOn([
      nova({ about: { kind: 'aroundArtist', artist: 'Nova & Kestrel', plays: 90, beside: 8 } }),
    ])
    open()
    const menu = await openMenu(2)
    fireEvent.click(menu.getAllByRole('menuitem', { name: 'Nova' })[0])
    expect(await screen.findByText(/is putting this mix together anew/)).toBeTruthy()
  })

  it.each([
    [false, 1],
    [true, 0],
  ])('says so too with fewer than five left, unless it is held up: %s', async (delayed, times) => {
    accept('notThisArtist')
    state.mixes = state.mixes.map((mix) => ({ ...mix, delayed }))
    tracks = ok({ builtAt: BUILT, tracks: songs().slice(0, 6) })
    open('onRepeat')
    fireEvent.click(item(await openMenu(1), /Not this artist/))
    await screen.findByText('Nova is out of your mixes.')
    expect(screen.queryAllByText(/is putting this mix together anew/)).toHaveLength(times)
  })

  it('shows them again when the server has put them back', async () => {
    said = [statement('notThisArtist')]
    const all = tracks
    tracks = ok({ builtAt: BUILT, tracks: songs().slice(2) })
    const { client } = open('onRepeat')
    await screen.findByText('Song 3')
    // Taken back elsewhere: the same edition, whose playlist has more tracks again.
    client.setQueryData(['me', 'mixes', 'statements'], [])
    tracks = all
    const mixes = state.mixes.map((mix) => ({ ...mix, tracks: mix.tracks && mix.tracks + 2 }))
    state = { ...state, mixes }
    await act(() => client.invalidateQueries({ queryKey: ['me', 'mixes'], exact: true }))
    expect(await screen.findByText('Song 1')).toBeTruthy()
  })

  it('no longer says it was made anew once that is taken back', async () => {
    accept('notThisArtist')
    const before = mixesOn([nova()])
    const old = tracks
    state = before
    open()
    const menu = await openMenu(1)
    const next = new Date(Date.now() + 1000).toISOString()
    state = mixesOn([nova({ builtAt: next, title: 'Around Kestrel' })])
    tracks = ok({ builtAt: next, tracks: [21, 22, 23, 24, 25].map((n) => track(n)) })
    fireEvent.click(item(menu, /Not this artist/))
    expect(await screen.findByText('Starr has put this mix together anew.')).toBeTruthy()
    state = before
    tracks = old
    fireEvent.click(await screen.findByRole('button', { name: 'Undo' }))
    expect(await screen.findByText('Song 1')).toBeTruthy()
    expect(screen.queryByText('Starr has put this mix together anew.')).toBeNull()
  })

  it('says when nothing is left of the mix', async () => {
    accept('notThisArtist')
    tracks = ok({ builtAt: BUILT, tracks: songs().slice(0, 2) })
    open('onRepeat')
    const menu = await openMenu(1)
    state = mixesOn([
      aMix('onRepeat', {
        state: 'tooLittle',
        shortage: { plays: null, artists: null, tracks: { found: 0, needed: 20 }, noLead: null },
      }),
    ])
    tracks = fail('mixes.not_found', 404)
    fireEvent.click(item(menu, /Not this artist/))
    expect(await screen.findByText(/No tracks fit at the moment/)).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull()
    await waitFor(() => expectFocusNotOnBody())
  })
})

describe('the words for reasons', () => {
  const NOVA: MixAbout = { kind: 'aroundArtist', artist: 'Nova', plays: 186, beside: 12 }
  const year = new Date().getFullYear()
  function Say({ reason }: { reason: MixReason }) {
    return <p data-testid="said">{useMixWords().reason(reason, NOVA)}</p>
  }
  it.each<[MixReason, string]>([
    [
      { kind: 'playedSince', since: `${year - 1}-11-28T12:00:00Z`, plays: 12 },
      `Played 12 times since November 28, ${year - 1}`,
    ],
    [{ kind: 'playedIn', year: 2023, month: 8, plays: 3 }, 'Played 3 times in August 2023'],
    [{ kind: 'playedIn', year: 2021, month: null, plays: 1 }, 'Played once in 2021'],
    [{ kind: 'playedAt', part: 'evening', plays: 5 }, 'Played 5 times in the evening'],
    [{ kind: 'artistPlayedAt', part: 'night', plays: 7 }, 'The artist played 7 times at night'],
    [
      { kind: 'playedLast', last: '2020-03-10T12:00:00Z', plays: 17 },
      'Played 17 times, last in March 2020',
    ],
    [{ kind: 'artistPlayed', plays: 40 }, 'Never played, the artist 40 times'],
    [{ kind: 'guestPlayed', plays: 2 }, 'Never played, the guest on it 2 times'],
    [{ kind: 'genrePlayed', plays: 1200 }, 'Never played, the genre 1,200 times'],
    [{ kind: 'beside', sessions: 14, plays: 0 }, 'Never played, 14 sessions with Nova'],
    [{ kind: 'beside', sessions: 1, plays: 1 }, 'Played once, 1 session with Nova'],
  ])('%o', (reason, text) => {
    renderWithProviders(<Say reason={reason} />)
    expect(screen.getByTestId('said').textContent).toBe(text)
  })

  it('are German in German', async () => {
    await loadLanguage('de')
    await i18n.changeLanguage('de')
    const said = (reason: MixReason) => {
      const { unmount } = renderWithProviders(<Say reason={reason} />)
      const text = screen.getByTestId('said').textContent
      unmount()
      return text
    }
    try {
      expect(said({ kind: 'beside', sessions: 31, plays: 9 })).toBe(
        '9-mal gehört, 31 Sessions mit Nova',
      )
      expect(said({ kind: 'playedIn', year: 2021, month: null, plays: 7 })).toBe(
        '7-mal gehört im Jahr 2021',
      )
      expect(said({ kind: 'playedSince', since: '2020-11-28T12:00:00Z', plays: 12 })).toBe(
        '12-mal gehört seit dem 28. November 2020',
      )
      expect(said({ kind: 'playedAt', part: 'evening', plays: 1 })).toBe('Einmal abends gehört')
    } finally {
      await i18n.changeLanguage('en')
    }
  })

  it('names the day of a last play not long ago', () => {
    const last = new Date(Date.now() - 86_400_000)
    renderWithProviders(
      <Say reason={{ kind: 'playedLast', last: last.toISOString(), plays: 23 }} />,
    )
    expect(screen.getByTestId('said').textContent).toMatch(/^Played 23 times, last on \w+ \d+/)
  })
})

describe('keeping an edition', () => {
  const NAME = 'Around Nova (December 25, 2026)'
  const kept = (state: string, overrides: object = {}) =>
    mixesOn([nova({ kept: { state, name: NAME, delayed: false, ...overrides } })])
  const button = () => screen.queryByRole('button', { name: 'Keep this edition' })

  it('asks for the edition on the page, says where it is, and keeps the focus', async () => {
    api.POST.mockReset().mockImplementation(() => {
      state = kept('waiting')
      return Promise.resolve(ok(state))
    })
    open()
    const keep = await screen.findByRole('button', { name: 'Keep this edition' })
    expect(keep.getAttribute('aria-describedby')).toBeTruthy()
    keep.focus()
    fireEvent.click(keep)
    const said = await screen.findByText(
      `Starr is saving this edition in your music app as “${NAME}”.`,
    )
    expect(said.getAttribute('role')).toBe('status')
    expect(button()).toBeNull()
    await waitFor(expectFocusNotOnBody)
    expect(api.POST).toHaveBeenCalledExactlyOnceWith('/api/v1/me/mixes/{family}/keep', {
      params: { path: { family: 'aroundArtist' }, query: {} },
      body: { builtAt: BUILT },
    })
  })

  it.each([
    ['waiting', { delayed: true }, /can't save this edition in your music app right now/],
    ['kept', {}, /is saved in your music app as “Around Nova \(December 25, 2026\)”/],
  ])('has no button for one that is %s %o', async (stands, overrides, words) => {
    state = kept(stands, overrides)
    open()
    expect(await screen.findByText('Song 1')).toBeTruthy()
    expect(screen.getByText(words)).toBeTruthy()
    expect(button()).toBeNull()
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull()
  })

  it.each([
    ['noTracks', /none of its tracks/],
    ['refused', /didn't accept the playlist/],
  ])('says why it failed (%s) and can be tried again', async (stands, words) => {
    state = kept(stands)
    api.POST.mockReset().mockImplementation(() => Promise.resolve(ok(kept('waiting'))))
    open()
    fireEvent.click(await screen.findByRole('button', { name: 'Try again' }))
    expect(await screen.findByText(/is saving this edition/)).toBeTruthy()
    expect(screen.queryByText(words)).toBeNull()
  })

  it('names the slot, and says what went wrong', async () => {
    const corner = {
      slot: 2,
      state: 'inApp',
      title: 'Artist A and more',
      builtAt: BUILT,
      about: { kind: 'yourMix', plays: 300 },
    }
    state = mixesOn([aMix('yourMixes', corner)])
    api.POST.mockReset().mockResolvedValue(fail('mixes.edition_not_found', 404))
    open('yourMixes/2')
    fireEvent.click(await screen.findByRole('button', { name: 'Keep this edition' }))
    expect(await screen.findByText(/no longer has this edition/)).toBeTruthy()
    expect(api.POST).toHaveBeenCalledWith('/api/v1/me/mixes/{family}/keep', {
      params: { path: { family: 'yourMixes' }, query: { slot: 2 } },
      body: { builtAt: BUILT },
    })
    expect(button()).toBeTruthy()
  })

  it('offers nothing where there is nothing to keep', async () => {
    state = mixesOn([nova()], { availability: 'noAccount' })
    const { unmount } = open()
    expect(await screen.findByText('Song 1')).toBeTruthy()
    expect(button()).toBeNull()
    unmount()
    state = mixesOn([nova()])
    tracks = ok({ builtAt: BUILT, tracks: [] })
    open()
    expect(await screen.findByRole('heading', { name: 'Why these tracks' })).toBeTruthy()
    expect(button()).toBeNull()
  })
})

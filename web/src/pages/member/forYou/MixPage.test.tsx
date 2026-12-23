import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import i18n from 'i18next'
import { Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { MixAbout, MixReason } from '@/api/mixes'
import { loadLanguage } from '@/lib/language'
import { expectFocusNotOnBody } from '@/test/focus'
import { aMix, aroundNova, MIXES_OFF, mixesOn } from '@/test/mixes'
import { fail, ok, renderWithProviders } from '@/test/render'

import MixPage from './MixPage'
import { useMixWords } from './words'

const api = vi.hoisted(() => ({ GET: vi.fn(), PUT: vi.fn(), PATCH: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const track = (n: number, overrides: object = {}) => ({
  title: `Song ${n}`,
  artist: `Artist ${n}`,
  durationMs: 180_000,
  inLibrary: true,
  reason: { kind: 'beside', sessions: 31, plays: 9 },
  ...overrides,
})

const BUILT = new Date().toISOString()
const nova = (overrides: object = {}) => aroundNova({ builtAt: BUILT, ...overrides })

let state: ReturnType<typeof mixesOn>
let tracks: object
beforeEach(() => {
  state = mixesOn([nova()])
  tracks = ok({ builtAt: BUILT, tracks: Array.from({ length: 20 }, (_, n) => track(n + 1)) })
  api.GET.mockReset().mockImplementation((path: string) =>
    Promise.resolve(path === '/api/v1/me/mixes' ? ok(state) : tracks),
  )
  api.PUT.mockReset().mockImplementation(() => Promise.resolve(ok(state)))
})

const open = (path = 'aroundArtist') =>
  renderWithProviders(
    <Routes>
      <Route path="/for-you/mixes/:family/:slot?" element={<MixPage />} />
    </Routes>,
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
      if (path !== '/api/v1/me/mixes') return Promise.resolve(tracks)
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

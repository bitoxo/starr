import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { ok, renderWithProviders } from '@/test/render'

import { Mixes } from './Mixes'

const api = vi.hoisted(() => ({ GET: vi.fn(), PUT: vi.fn(), PATCH: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const zone = () => {
  const name = Intl.DateTimeFormat().resolvedOptions().timeZone
  return name && name !== 'Etc/Unknown' ? name : 'UTC'
}
const mix = (family: string, overrides: object = {}) => ({
  family,
  slot: null as number | null,
  enabled: true,
  state: 'off',
  title: null,
  builtAt: null,
  tracks: null,
  shortage: null,
  coverVersion: null,
  delayed: false,
  ...overrides,
})
const mixes = (overrides: object = {}, ...changed: ReturnType<typeof mix>[]) => ({
  availability: 'available',
  on: true,
  since: '2026-12-01T08:00:00Z',
  timeZone: zone(),
  mixes: ['onRepeat', 'backThen', 'yourDay'].map(
    (family) => changed.find((one) => one.family === family) ?? mix(family, { state: 'waiting' }),
  ),
  ...overrides,
})
const OFF = {
  ...mixes({ on: false, since: null, timeZone: null }),
  mixes: ['onRepeat', 'backThen', 'yourDay'].map((family) => mix(family)),
}

let state: object
beforeEach(() => {
  state = OFF
  api.GET.mockReset().mockImplementation(() => Promise.resolve(ok(state)))
  for (const call of [api.PUT, api.PATCH, api.DELETE]) {
    call.mockReset().mockImplementation(() => Promise.resolve(ok(state)))
  }
})

const show = async (hasPlays = true) => {
  renderWithProviders(<Mixes hasPlays={hasPlays} />)
  await screen.findByRole('heading', { name: 'Mixes' })
}
const main = () => screen.getByRole('switch', { name: 'Mixes in my music app' })
const row = (name: string) => screen.getByText(name).closest('li') as HTMLElement

const corner = (slot: number, overrides: object = {}) =>
  mix('yourMixes', { slot, state: 'tooLittle', ...overrides })

describe('Mixes', () => {
  it.each(['noMusic', 'noServer', 'noAccount'])(
    'is not there when there can be none: %s',
    async (availability) => {
      state = { ...OFF, availability }
      renderWithProviders(<Mixes hasPlays />)
      await waitFor(() => expect(api.GET).toHaveBeenCalled())
      expect(screen.queryByRole('heading')).toBeNull()
    },
  )

  it('is not there before the first play', async () => {
    renderWithProviders(<Mixes hasPlays={false} />)
    await waitFor(() => expect(api.GET).toHaveBeenCalled())
    expect(screen.queryByRole('heading')).toBeNull()
  })

  it('is off at first, says who can see the playlists, and turns on with the time zone', async () => {
    await show()
    expect(main().getAttribute('aria-checked')).toBe('false')
    expect(screen.getByText(/Admins of the music server can see them/)).toBeTruthy()
    expect(screen.queryByRole('list')).toBeNull()
    state = mixes()
    fireEvent.click(main())
    await waitFor(() => expect(screen.getAllByRole('switch')).toHaveLength(4))
    // One switch for each kind of mix, however many playlists it has.
    expect(api.PUT).toHaveBeenCalledWith('/api/v1/me/mixes', { body: { timeZone: zone() } })
    expect(within(row('Your day')).getByText(/putting the first one together/)).toBeTruthy()
  })

  it('says of each mix where it stands', async () => {
    state = mixes(
      {},
      mix('onRepeat', {
        state: 'inApp',
        title: 'On repeat',
        tracks: 40,
        builtAt: '2026-12-14T08:00:00Z',
      }),
      mix('backThen', {
        state: 'tooLittle',
        shortage: {
          plays: { found: 120, needed: 200 },
          artists: { found: 9, needed: 25 },
          tracks: null,
        },
      }),
      mix('yourDay', { state: 'letGo', enabled: false, title: 'Your Friday evening' }),
    )
    await show()
    expect(screen.getByText('“On repeat” with 40 tracks, from December 14, 2026.')).toBeTruthy()
    // Said once for all mixes, not in the row.
    const heard = screen.getByText(/200 plays by 25 artists/)
    expect(heard.textContent).toContain('120 plays and 9 artists')
    expect(row('Back then').contains(heard)).toBe(false)
    expect(row('Your day').textContent).toContain('You changed “Your Friday evening”')
    const day = within(row('Your day')).getByRole('switch', { name: 'Your day' })
    expect(day.getAttribute('aria-checked')).toBe('false')
    fireEvent.click(day)
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/me/mixes/{family}', {
        params: { path: { family: 'yourDay' } },
        body: { enabled: true },
      }),
    )
  })

  it('shows the cover of a mix in the app, and the tile alone if it does not load', async () => {
    const there = { state: 'inApp', title: 'On repeat', tracks: 40 }
    state = mixes(
      {},
      mix('onRepeat', { ...there, coverVersion: '1765699200000-en' }),
      mix('backThen', { ...there, title: 'Your 2019' }),
    )
    await show()
    const cover = row('On repeat').querySelector('img') as HTMLImageElement
    expect(cover.getAttribute('src')).toBe('/api/v1/me/mixes/onRepeat/cover?v=1765699200000-en')
    expect(cover.alt).toBe('')
    // No gap for a cover this release can't draw; a mix on its way keeps the place for its own.
    expect(row('Back then').querySelector('[data-mix-cover]')).toBeNull()
    expect(row('Your day').querySelector('[data-mix-cover]')).toBeTruthy()
    expect(row('Your day').querySelector('img')).toBeNull()
    fireEvent.error(cover)
    expect(row('On repeat').querySelector('img')).toBeNull()
    expect(row('On repeat').querySelector('[data-mix-cover]')).toBeTruthy()
  })

  it('says what else can be: too few tracks, deleted, removed, a server in trouble', async () => {
    state = mixes(
      {},
      mix('onRepeat', {
        state: 'tooLittle',
        shortage: { plays: null, artists: null, tracks: { found: 12, needed: 20 } },
      }),
      mix('backThen', { state: 'deleted', enabled: false, title: 'Your 2019' }),
      mix('yourDay', { state: 'removing', enabled: false, title: 'Your Sunday', delayed: true }),
    )
    await show()
    expect(row('On repeat').textContent).toContain('Only 12 tracks fit so far; a mix needs 20.')
    expect(row('Back then').textContent).toContain('You deleted “Your 2019”')
    expect(row('Your day').textContent).toContain('“Your Sunday” will be gone')
    expect(row('Your day').textContent).toContain("can't be reached")
  })

  it('asks before turning off and then says that the playlists are still going', async () => {
    state = mixes()
    await show()
    fireEvent.click(main())
    const ask = await screen.findByRole('alertdialog')
    expect(ask.textContent).toContain('Playlists you changed are yours and stay.')
    expect(api.DELETE).not.toHaveBeenCalled()
    state = {
      ...OFF,
      mixes: [mix('onRepeat', { state: 'removing', delayed: true }), mix('backThen')],
    }
    fireEvent.click(within(ask).getByRole('button', { name: 'Turn off' }))
    expect(await screen.findByText(/Starr is removing its playlists/)).toBeTruthy()
    expect(screen.getByText(/can't be reached/)).toBeTruthy()
    expect(main().getAttribute('aria-checked')).toBe('false')
  })

  it('stays while something is left, also without an account', async () => {
    state = { ...OFF, availability: 'noAccount', mixes: [mix('onRepeat', { state: 'removing' })] }
    await show(false)
    expect(main()).toHaveProperty('disabled', true)
  })

  it('tells Starr once about another time zone, and nothing while mixes are off', async () => {
    state = mixes({ timeZone: 'Antarctica/Troll' })
    await show()
    await waitFor(() => expect(api.PATCH).toHaveBeenCalledTimes(1))
    expect(api.PATCH).toHaveBeenCalledWith('/api/v1/me/mixes', { body: { timeZone: zone() } })
    // Never the request that turns mixes on.
    expect(api.PUT).not.toHaveBeenCalled()
  })

  it('leaves the time zone alone when it is the same', async () => {
    state = mixes()
    await show()
    expect(api.PATCH).not.toHaveBeenCalled()
  })

  it('promises nothing while there is no account any more, and can be turned off', async () => {
    state = mixes({ availability: 'noAccount' })
    await show()
    expect(screen.getByText(/knows no account of yours/)).toBeTruthy()
    expect(screen.queryByText(/putting the first one together/)).toBeNull()
    expect(screen.queryByText('On its way')).toBeNull()
    expect(main()).toHaveProperty('disabled', false)
  })

  it('lists each corner of "Your mixes" with its cover, under one switch', async () => {
    const there = { state: 'inApp', tracks: 30, builtAt: '2026-12-22T04:00:00Z' }
    state = {
      ...mixes(),
      mixes: [
        ...mixes().mixes,
        corner(1, { ...there, title: 'Artist A, Artist B and more', coverVersion: '1-en' }),
        corner(2, { state: 'letGo', enabled: false, title: 'Artist C, Artist D and more' }),
        corner(3, { ...there, title: 'Artist E, Artist F and more', coverVersion: '2-en' }),
        corner(4, { shortage: { plays: null, artists: null, tracks: { found: 0, needed: 20 } } }),
        corner(5, { shortage: { plays: null, artists: null, tracks: { found: 0, needed: 20 } } }),
      ],
    }
    await show()
    const kind = within(screen.getByRole('list', { name: 'Your mixes' }))
    const rows = kind.getAllByRole('listitem')
    expect(rows).toHaveLength(3)
    expect(rows[0].textContent).toContain('“Artist A, Artist B and more” with 30 tracks')
    expect(rows[0].querySelector('img')?.getAttribute('src')).toBe(
      '/api/v1/me/mixes/yourMixes/cover?v=1-en&slot=1',
    )
    expect(rows[1].textContent).toContain('You changed “Artist C, Artist D and more”')
    expect(rows[1].textContent).not.toContain('Turn this mix on again')
    expect(rows[1].querySelector('img')).toBeNull()
    expect(rows[2].querySelector('img')?.getAttribute('src')).toContain('slot=3')
    // Slots without a corner are not mentioned.
    expect(screen.queryByText(/Only 0 tracks/)).toBeNull()
    // The one the member changed can start anew on its own.
    fireEvent.click(within(rows[1]).getByRole('button', { name: 'Make a new one' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/me/mixes/{family}', {
        params: { path: { family: 'yourMixes' } },
        body: { enabled: true },
      }),
    )
    const all = screen.getByRole('switch', { name: 'Your mixes' })
    expect(all.getAttribute('aria-checked')).toBe('true')
    fireEvent.click(all)
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/me/mixes/{family}', {
        params: { path: { family: 'yourMixes' } },
        body: { enabled: false },
      }),
    )
  })

  it('says once that there is no corner yet', async () => {
    const none = { shortage: { plays: null, artists: null, tracks: { found: 0, needed: 20 } } }
    state = {
      ...mixes(),
      mixes: [...mixes().mixes, ...[1, 2, 3, 4, 5].map((n) => corner(n, none))],
    }
    await show()
    expect(screen.getAllByText(/doesn't see a corner of your taste/)).toHaveLength(1)
    expect(screen.queryByRole('list', { name: 'Your mixes' })).toBeNull()
  })

  it('says once for all corners that they are on their way', async () => {
    state = {
      ...mixes(),
      mixes: [...mixes().mixes, ...[1, 2, 3, 4, 5].map((n) => corner(n, { state: 'waiting' }))],
    }
    await show()
    await waitFor(() =>
      expect(screen.getAllByText(/putting the first one together/)).toHaveLength(4),
    )
  })

  it('shows "Already here, never heard" as a mix of its own, with its cover and switch', async () => {
    const never = mix('neverHeard', {
      state: 'inApp',
      title: 'Already here, never heard',
      tracks: 30,
      builtAt: '2026-12-21T00:10:00Z',
      coverVersion: '7-en',
    })
    state = { ...mixes(), mixes: [...mixes().mixes, never] }
    await show()
    const own = row('Already here, never heard')
    expect(own.textContent).toContain('never played')
    expect(own.querySelector('img')?.getAttribute('src')).toBe(
      '/api/v1/me/mixes/neverHeard/cover?v=7-en',
    )
    fireEvent.click(screen.getByRole('switch', { name: 'Already here, never heard' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/me/mixes/{family}', {
        params: { path: { family: 'neverHeard' } },
        body: { enabled: false },
      }),
    )
  })

  it('shows "Around an artist" with the artist in its title, its cover and its switch', async () => {
    const around = mix('aroundArtist', {
      state: 'inApp',
      title: 'Around Placeholder Orchestra',
      tracks: 40,
      builtAt: '2026-12-21T00:10:00Z',
      coverVersion: '9-en',
    })
    state = { ...mixes(), mixes: [...mixes().mixes, around] }
    await show()
    const own = row('Around an artist')
    expect(own.textContent).toContain('Around Placeholder Orchestra')
    expect(own.textContent).toContain('beside them')
    expect(own.querySelector('img')?.getAttribute('src')).toBe(
      '/api/v1/me/mixes/aroundArtist/cover?v=9-en',
    )
    fireEvent.click(screen.getByRole('switch', { name: 'Around an artist' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/me/mixes/{family}', {
        params: { path: { family: 'aroundArtist' } },
        body: { enabled: false },
      }),
    )
  })
})

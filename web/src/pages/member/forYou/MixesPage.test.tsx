import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { createMemoryRouter, RouterProvider } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { docsLinks } from '@/test/docs'
import { expectFocusNotOnBody } from '@/test/focus'
import { aMix, aroundNova, MIXES_OFF, mixesOn } from '@/test/mixes'
import { fail, ok } from '@/test/render'

import ForYouLayout from './ForYouLayout'
import MixesPage from './MixesPage'

const api = vi.hoisted(() => ({ GET: vi.fn(), PUT: vi.fn(), PATCH: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

let state: ReturnType<typeof mixesOn>
let music: boolean
let said: object[]
let client: QueryClient
beforeEach(() => {
  state = mixesOn()
  music = true
  said = []
  api.GET.mockReset().mockImplementation((path: string) => {
    if (path === '/api/v1/me/mixes') return Promise.resolve(ok(state))
    if (path === '/api/v1/me/mixes/statements') return Promise.resolve(ok(said))
    if (path === '/api/v1/me/plays') return Promise.resolve(ok({ plays: 0, receiving: false }))
    return Promise.resolve(ok([{ category: 'music', enabled: music }]))
  })
  for (const call of [api.PUT, api.PATCH, api.DELETE]) {
    call.mockReset().mockImplementation(() => Promise.resolve(ok(state)))
  }
})

const open = (from?: string) => {
  const router = createMemoryRouter(
    [
      {
        path: '/for-you',
        element: <ForYouLayout />,
        children: [
          { index: true, element: <MixesPage /> },
          { path: 'listening', element: <p>The profile</p> },
        ],
      },
    ],
    { initialEntries: [{ pathname: '/for-you', state: from && { mix: from } }] },
  )
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  )
  return router
}
const settings = () => screen.findByRole('region', { name: 'Mixes in my music app' })
const row = (name: string) =>
  screen.getByRole('heading', { level: 3, name }).closest('li') as HTMLElement
const none = { plays: null, artists: null, tracks: null, noLead: null, measured: null }

describe('the way in', () => {
  it('opens on the mixes, with the listening profile beside them', async () => {
    open()
    await settings()
    expect(screen.getByRole('heading', { level: 1, name: 'For you' })).toBeTruthy()
    const tabs = within(screen.getByRole('navigation', { name: 'Sections of For you' }))
    const [mixes, listening] = tabs.getAllByRole('link')
    expect(mixes.getAttribute('aria-current')).toBe('page')
    expect(listening.getAttribute('href')).toBe('/for-you/listening')
    fireEvent.click(listening)
    expect(await screen.findByText('The profile')).toBeTruthy()
    expect(listening.getAttribute('aria-current')).toBe('page')
  })

  it.each(['noServer', 'noAccount'])(
    'goes on to the listening profile where there can be no mixes: %s',
    async (availability) => {
      state = { ...MIXES_OFF, availability }
      const router = open()
      expect(await screen.findByText('The profile')).toBeTruthy()
      expect(router.state.location.pathname).toBe('/for-you/listening')
      expect(screen.queryByRole('navigation')).toBeNull()
    },
  )

  it('says that mixes rest when the last went and there is no listening profile', async () => {
    music = false
    state = {
      ...MIXES_OFF,
      availability: 'noMusic',
      mixes: [aMix('onRepeat', { state: 'removing' })],
    }
    const router = open()
    const status = await screen.findByText(/Starr is removing its playlists/)
    state = { ...MIXES_OFF, availability: 'noMusic' }
    client.setQueryData(['me', 'mixes'], state)
    await waitFor(() => expect(status.isConnected).toBe(false))
    expect(screen.getByText(/so your mixes rest/)).toBeTruthy()
    expect(router.state.location.pathname).toBe('/for-you')
  })

  it('is not there without music, history or mixes', async () => {
    music = false
    state = { ...MIXES_OFF, availability: 'noMusic' }
    open()
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'For you' })).toBeNull())
    expect(screen.queryByText('The profile')).toBeNull()
  })
})

describe('mixes that are off', () => {
  it('says what they are and who sees them, and turns them on with the time zone', async () => {
    state = MIXES_OFF
    open()
    const button = await screen.findByRole('button', { name: 'Turn on mixes' })
    expect(button.className).toContain('bg-polaris ')
    expect(screen.getByText(/Admins of the music server can see them/)).toBeTruthy()
    expect(screen.queryByRole('switch')).toBeNull()
    expect(docsLinks()).toEqual(['/your-listening/#turn-on-mixes'])
    state = mixesOn()
    button.focus()
    fireEvent.click(button)
    await settings()
    expect(docsLinks()).toEqual(['/your-listening/#turn-on-mixes'])
    const { timeZone } = state
    expect(api.PUT).toHaveBeenCalledWith('/api/v1/me/mixes', { body: { timeZone } })
    expectFocusNotOnBody()
  })

  it('says while playlists are still being removed, also without an account', async () => {
    state = {
      ...MIXES_OFF,
      availability: 'noAccount',
      mixes: [aMix('onRepeat', { state: 'removing', enabled: false, delayed: true })],
    }
    open()
    const status = await screen.findByRole('status')
    expect(status.textContent).toContain('Starr is removing its playlists')
    expect(status.textContent).toContain("can't be reached")
    expect(screen.queryByRole('button', { name: 'Turn on mixes' })).toBeNull()
  })
})

describe('mixes that are on', () => {
  it('shows those in the app as covers with one reason, by how often they are renewed', async () => {
    const inApp = { state: 'inApp', builtAt: new Date().toISOString(), coverVersion: '7-en' }
    state = mixesOn([
      aroundNova(),
      aMix('yourMixes', {
        ...inApp,
        slot: 2,
        title: 'Artist A, Artist B and more',
        about: { kind: 'yourMix', plays: 1204 },
      }),
    ])
    open()
    const today = within(await screen.findByRole('region', { name: 'Today' }))
    const corner = today.getByRole('link', { name: 'Artist A, Artist B and more' })
    expect(corner.getAttribute('href')).toBe('/for-you/mixes/yourMixes/2')
    const tile = corner.closest('li') as HTMLElement
    expect(tile.textContent).toContain('1,204 plays, often in the same sessions.')
    const image = tile.querySelector('img') as HTMLImageElement
    expect(image.getAttribute('src')).toBe('/api/v1/me/mixes/yourMixes/cover?v=7-en&slot=2')
    expect(image.alt).toBe('')
    fireEvent.error(image)
    expect(tile.querySelector('img')).toBeNull()
    expect(tile.querySelector('[data-mix-cover]')).toBeTruthy()

    const week = within(screen.getByRole('region', { name: 'This week' }))
    const nova = week.getByRole('link', { name: 'Around Nova' }).closest('li') as HTMLElement
    expect(nova.textContent).toContain('186 plays, plus 12 artists you play beside them.')
  })

  it('says of the others where they stand', async () => {
    state = mixesOn([
      aMix('onRepeat', {
        state: 'tooLittle',
        shortage: { ...none, tracks: { found: 12, needed: 20 } },
      }),
      aMix('backThen', { state: 'deleted', enabled: false, title: 'Your 2019' }),
      aMix('yourDay', { state: 'removing', enabled: false, title: 'Your Sunday', delayed: true }),
      aMix('yourMixes', { slot: 1, state: 'letGo', enabled: false, title: 'Artist C and more' }),
    ])
    open()
    await settings()
    expect(row('On repeat').textContent).toContain('Only 12 tracks fit so far; a mix needs 20.')
    expect(row('Your 2019').textContent).toContain('You deleted the playlist')
    expect(row('Your Sunday').textContent).toContain('will be gone from your music app soon')
    expect(row('Your Sunday').textContent).toContain("can't be reached")
    expect(row('Already here, never heard').textContent).toContain('putting the first one together')
    expect(row('Artist C and more').textContent).toContain('Starr leaves it alone')
    // Nothing of these has a page of its own to open.
    expect(screen.queryByRole('link', { name: 'Your 2019' })).toBeNull()
    const again = screen.getByRole('button', { name: 'Artist C and more: make a new one' })
    again.focus()
    state = mixesOn()
    fireEvent.click(again)
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/me/mixes/{family}', {
        params: { path: { family: 'yourMixes' } },
        body: { enabled: true },
      }),
    )
    await waitFor(() => expect(document.activeElement?.tagName).toBe('H1'))
  })

  it.each([
    [{ kind: 'tooSmall', songsNeeded: 8, playsNeeded: 10 }, 'at least 8 songs and 10 plays'],
    [{ kind: 'alone', sessionsNeeded: 2 }, 'at least 2 sessions together'],
  ])('says why no artist can lead "Around an artist": %o', async (noLead, text) => {
    state = mixesOn([aMix('aroundArtist', { state: 'tooLittle', shortage: { ...none, noLead } })])
    open()
    await settings()
    expect(row('Around an artist').textContent).toContain(text)
  })

  it('does not say a mix is in the app that could not be delivered', async () => {
    state = mixesOn([aroundNova({ state: 'waiting', delayed: true, tracks: null })])
    open()
    await settings()
    const nova = row('Around Nova')
    expect(nova.textContent).toContain('The new mix is ready and comes as soon as it works again.')
    expect(nova.querySelector('img')).toBeTruthy()
    expect(within(nova).getByRole('link').getAttribute('href')).toBe('/for-you/mixes/aroundArtist')
  })

  it('says once that the music server cannot be reached, and of each mix the rest', async () => {
    state = mixesOn([
      aroundNova({ state: 'waiting', delayed: true, tracks: null }),
      aMix('yourDay', { state: 'removing', enabled: false, title: 'Your Sunday', delayed: true }),
      aMix('onRepeat', { delayed: true }),
      aMix('neverHeard', { delayed: true }),
      aMix('backThen', {
        state: 'tooLittle',
        shortage: { ...none, tracks: { found: 12, needed: 20 } },
      }),
    ])
    open()
    const once = await screen.findAllByText(/can't be reached/)
    expect(once).toHaveLength(1)
    const today = screen.getByRole('region', { name: 'Today' })
    expect(once[0].compareDocumentPosition(today)).toBe(Node.DOCUMENT_POSITION_FOLLOWING)
    expect(row('Around Nova').textContent).toContain('comes as soon as it works again')
    expect(row('Your Sunday').textContent).toContain('will be gone from your music app soon')
    expect(row('On repeat').textContent).toContain('putting the first one together')
    expect(row('Back then').textContent).toContain('Only 12 tracks fit so far')
  })

  it('says it once too when some are in the app and others are not', async () => {
    state = mixesOn([
      aroundNova({ delayed: true }),
      aMix('onRepeat', { delayed: true }),
      aMix('yourDay', { state: 'removing', enabled: false, delayed: true }),
    ])
    open()
    expect(await screen.findAllByText(/can't be reached/)).toHaveLength(1)
    expect(screen.getByText(/New mixes are ready/)).toBeTruthy()
  })

  it('says once that newer ones wait for the music server', async () => {
    state = mixesOn([
      aroundNova({ delayed: true }),
      aMix('onRepeat', { state: 'inApp', delayed: true }),
    ])
    open()
    expect(await screen.findAllByText(/New mixes are ready/)).toHaveLength(1)
    expect(screen.getByRole('link', { name: 'Around Nova' })).toBeTruthy()
  })

  it('says once that too little was heard, and where to change that', async () => {
    const heard = {
      ...none,
      plays: { found: 120, needed: 200 },
      artists: { found: 9, needed: 25 },
    }
    state = mixesOn()
    state.mixes = state.mixes.map((mix) => ({
      ...mix,
      state: 'tooLittle',
      shortage: heard as never,
    }))
    open()
    expect(await screen.findAllByText(/120 plays and 9 artists/)).toHaveLength(1)
    expect(screen.getByRole('link', { name: 'Go to your listening' })).toBeTruthy()
    expect(screen.queryByRole('region', { name: 'Today' })).toBeNull()
  })

  it.each([
    [1, 1, /So far: 1 play and 1 artist\./],
    [2, 1, /So far: 2 plays and 1 artist\./],
  ])('counts %i plays by %i artists', async (plays, artists, text) => {
    const shortage = {
      ...none,
      plays: { found: plays, needed: 200 },
      artists: { found: artists, needed: 25 },
    }
    state = mixesOn([aMix('onRepeat', { state: 'tooLittle', shortage })])
    open()
    expect(await screen.findByText(text)).toBeTruthy()
  })

  it('says of a single track that it fits', async () => {
    const shortage = { ...none, tracks: { found: 1, needed: 20 } }
    state = mixesOn([aMix('onRepeat', { state: 'tooLittle', shortage })])
    open()
    await settings()
    expect(row('On repeat').textContent).toContain('Only 1 track fits so far; a mix needs 20.')
  })

  it('says once which mixes wait for more songs to be measured', async () => {
    const measured = { found: 300, needed: 1000 }
    const waits = { state: 'tooLittle', shortage: { ...none, measured } }
    state = mixesOn([aMix('windDown', waits), aMix('party', waits)])
    open()
    const text = await screen.findByText(/how at least 1,000 songs here sound/)
    expect(text.textContent).toContain('So far it knows that of 300. The mixes appear')
    expect(screen.getByRole('heading', { name: 'Wind down and Party' })).toBeTruthy()
    expect(screen.queryByRole('heading', { level: 3, name: 'Party' })).toBeNull()
  })

  it('promises nothing while there is no account any more, and can be turned off', async () => {
    state = mixesOn([], { availability: 'noAccount' })
    open()
    expect(await screen.findByText(/knows no account of yours/)).toBeTruthy()
    expect(screen.queryByText(/putting the first/)).toBeNull()
    expect(screen.getByRole('switch', { name: 'Mixes in my music app' })).toHaveProperty(
      'disabled',
      false,
    )
  })
})

describe('coming back from a mix', () => {
  it('puts the focus on it, once', async () => {
    state = mixesOn([aroundNova()])
    const router = open('/for-you/mixes/aroundArtist')
    const link = await screen.findByRole('link', { name: 'Around Nova' })
    await waitFor(() => expect(document.activeElement).toBe(link))
    expect(router.state.location.state).toBeNull()
  })

  it('puts it on the heading when the mix is gone', async () => {
    open('/for-you/mixes/aroundArtist')
    await settings()
    await waitFor(() => expect(document.activeElement?.tagName).toBe('H1'))
  })
})

describe('the switches', () => {
  it('has one for each kind, however many playlists it has', async () => {
    open()
    const block = within(await settings())
    expect(block.getAllByRole('switch').map((one) => one.id)).toEqual([
      'mixes-on',
      'mix-yourDay',
      'mix-yourMixes',
      'mix-onRepeat',
      'mix-aroundArtist',
      'mix-neverHeard',
      'mix-backThen',
      'mix-windDown',
      'mix-party',
      'mix-sport',
    ])
    fireEvent.click(block.getByRole('switch', { name: 'Your mixes' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/me/mixes/{family}', {
        params: { path: { family: 'yourMixes' } },
        body: { enabled: false },
      }),
    )
  })

  it('asks before turning off, and then says that the playlists are still going', async () => {
    open()
    await settings()
    fireEvent.click(screen.getByRole('switch', { name: 'Mixes in my music app' }))
    const ask = await screen.findByRole('alertdialog')
    expect(ask.textContent).toContain(
      'Playlists you changed and editions you kept are yours and stay.',
    )
    expect(api.DELETE).not.toHaveBeenCalled()
    state = { ...MIXES_OFF, mixes: [aMix('onRepeat', { state: 'removing', enabled: false })] }
    fireEvent.click(within(ask).getByRole('button', { name: 'Turn off' }))
    expect(await screen.findByText(/Starr is removing its playlists/)).toBeTruthy()
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expectFocusNotOnBody()
  })
})

describe('the time zone', () => {
  it('is told once when it is another one, and never turns mixes on', async () => {
    state = mixesOn([], { timeZone: 'Antarctica/Troll' })
    open()
    await waitFor(() => expect(api.PATCH).toHaveBeenCalledTimes(1))
    const { timeZone } = mixesOn()
    expect(api.PATCH).toHaveBeenCalledWith('/api/v1/me/mixes', { body: { timeZone } })
    expect(api.PUT).not.toHaveBeenCalled()
  })

  it('is left alone when it is the same', async () => {
    open()
    await settings()
    expect(api.PATCH).not.toHaveBeenCalled()
  })
})

describe('what the member told their mixes', () => {
  const NAME = 'What you told your mixes'
  beforeEach(() => {
    said = [
      {
        id: 4,
        kind: 'phase',
        artist: { id: 'k', name: 'Kestrel' },
        statedAt: '2026-12-20T12:00:00Z',
      },
      {
        id: 3,
        kind: 'notThisArtist',
        artist: { id: 'n', name: 'Nova' },
        statedAt: '2026-12-10T12:00:00Z',
      },
    ]
    api.DELETE.mockImplementation((_: string, { params }) => {
      said = said.filter((one) => (one as { id: number }).id !== params.path.id)
      return Promise.resolve(ok(undefined, 204))
    })
  })

  it('is not there while there is nothing', async () => {
    said = []
    open()
    await settings()
    expect(screen.queryByRole('region', { name: NAME })).toBeNull()
  })

  it('has a line for each, and takes them back one by one with the focus kept', async () => {
    open()
    const list = within(await screen.findByRole('region', { name: NAME }))
    const lines = list.getAllByRole('listitem').map(({ textContent }) => textContent)
    expect(lines[0]).toMatch(/^KestrelThat was a phase: what you played up to .*20.* doesn't count/)
    expect(lines[1]).toMatch(/^NovaNot this artist: in none of your mixes since .*10/)
    const first = list.getByRole('button', { name: 'Take back: That was a phase, Kestrel' })
    first.focus()
    fireEvent.click(first)
    await waitFor(() => expect(list.getAllByRole('listitem')).toHaveLength(1))
    const second = list.getByRole('button', { name: 'Take back: Not this artist, Nova' })
    expect(document.activeElement).toBe(second)
    fireEvent.click(second)
    await waitFor(() => expect(screen.queryByRole('region', { name: NAME })).toBeNull())
    expectFocusNotOnBody()
    expect(api.DELETE).toHaveBeenCalledWith('/api/v1/me/mixes/statements/{id}', {
      params: { path: { id: 3 } },
    })
  })

  it('keeps the line when taking back did not work', async () => {
    api.DELETE.mockImplementation(() => Promise.resolve(fail('internal', 500)))
    open()
    await screen.findByRole('region', { name: NAME })
    // Only the page itself can bring it back.
    const answer = api.GET.getMockImplementation() as (path: string) => unknown
    api.GET.mockImplementation((path: string) =>
      path === '/api/v1/me/mixes/statements' ? new Promise(() => undefined) : answer(path),
    )
    fireEvent.click(await screen.findByRole('button', { name: 'Take back: Not this artist, Nova' }))
    await waitFor(() => expect(api.DELETE).toHaveBeenCalled())
    await waitFor(() =>
      expect(
        within(screen.getByRole('region', { name: NAME })).getAllByRole('listitem'),
      ).toHaveLength(2),
    )
  })

  it('counts one as taken back that was so already', async () => {
    api.DELETE.mockImplementation(() => {
      said = said.slice(0, 1)
      return Promise.resolve(fail('mixes.statement_not_found', 404))
    })
    open()
    const button = await screen.findByRole('button', { name: 'Take back: Not this artist, Nova' })
    fireEvent.click(button)
    await waitFor(() => expect(button.isConnected).toBe(false))
  })

  it('leaves out one that is not confirmed yet', async () => {
    said = [{ ...said[1], id: -1 }]
    open()
    await settings()
    expect(screen.queryByRole('region', { name: NAME })).toBeNull()
  })

  it('says when they cannot be loaded', async () => {
    const answer = api.GET.getMockImplementation() as (path: string) => unknown
    api.GET.mockImplementation((path: string) =>
      path === '/api/v1/me/mixes/statements'
        ? Promise.resolve(fail('unavailable', 503))
        : answer(path),
    )
    open()
    const region = within(await screen.findByRole('region', { name: NAME }))
    expect(region.getByRole('button', { name: 'Try again' })).toBeTruthy()
  })

  it('is there while mixes are off too', async () => {
    state = MIXES_OFF
    open()
    expect(await screen.findByRole('region', { name: NAME })).toBeTruthy()
  })
})

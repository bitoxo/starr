import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { docsLinks } from '@/test/docs'
import { expectFocusNotOnBody } from '@/test/focus'
import { ok, renderWithProviders } from '@/test/render'

import ListeningPage from './ListeningPage'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn(), PUT: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const PLAYS = {
  receiving: false,
  lastUsedAt: null,
  plays: 0,
  firstPlayedAt: null,
  lastPlayedAt: null,
  spotifyUntil: null,
  spotifyRequestedAt: null,
  sources: [],
  nothingArrives: false,
}
const HISTORY = {
  ...PLAYS,
  plays: 68_520,
  firstPlayedAt: '2015-04-11T08:00:00Z',
  lastPlayedAt: '2026-12-01T08:00:00Z',
  spotifyUntil: '2025-08-28T08:00:00Z',
  sources: [
    {
      source: 'spotify',
      plays: 68_400,
      firstPlayedAt: '2015-04-11T08:00:00Z',
      lastPlayedAt: '2025-08-28T08:00:00Z',
    },
    {
      source: 'received',
      plays: 120,
      firstPlayedAt: '2026-11-01T08:00:00Z',
      lastPlayedAt: '2026-12-01T08:00:00Z',
    },
  ],
}
const SERVER = { id: 4, name: 'Keller', tooOld: false }

const anImport = (overrides: object) => ({
  id: 9,
  state: 'checked',
  source: 'spotify',
  service: null,
  failure: null,
  uploadedAt: '2026-12-19T10:00:00Z',
  finishedAt: null,
  plays: 1_000,
  shortPlays: 300,
  firstPlayedAt: '2015-04-11T08:00:00Z',
  lastPlayedAt: '2025-08-28T08:00:00Z',
  leftOut: { privateSession: 12, notMusic: 0, incomplete: 0, notHeard: 0 },
  processed: 0,
  result: null,
  ...overrides,
})
const fromServer = (overrides: object) =>
  anImport({ source: 'musicServer', service: { id: 4, name: 'Keller' }, ...overrides })

const NO_MIXES = {
  availability: 'noAccount',
  on: false,
  since: null,
  timeZone: null,
  mixes: [],
}

/** What the server says now; a test changes it as the server would. */
let state: {
  plays: object
  import: object | null
  servers: object[]
  music: boolean
  requestable: boolean
  mixes: object
}

beforeEach(() => {
  state = {
    plays: PLAYS,
    import: null,
    servers: [SERVER],
    music: true,
    requestable: true,
    mixes: NO_MIXES,
  }
  api.GET.mockReset().mockImplementation((path: string) => {
    if (path === '/api/v1/me/plays') return Promise.resolve(ok(state.plays))
    if (path === '/api/v1/me/mixes') return Promise.resolve(ok(state.mixes))
    if (path === '/api/v1/me/plays/import') return Promise.resolve(ok({ import: state.import }))
    if (path === '/api/v1/me/plays/import/servers') {
      return Promise.resolve(ok({ servers: state.servers }))
    }
    return Promise.resolve(
      ok([{ category: 'music', enabled: state.music, requestable: state.requestable }]),
    )
  })
  for (const call of [api.POST, api.PUT, api.DELETE]) call.mockReset().mockResolvedValue(ok(null))
})

/** Under the heading of "For you", as in the app. */
const renderPage = () =>
  renderWithProviders(
    <>
      <h1>For you</h1>
      <ListeningPage />
    </>,
  )
const show = async () => {
  renderPage()
  await screen.findByRole('heading', { name: 'Your data' })
}
const card = (name: string) =>
  screen.getByRole('heading', { level: 3, name }).closest('li') as HTMLElement
const press = (name: string, within_: HTMLElement = document.body) =>
  fireEvent.click(within(within_).getByRole('button', { name }))
const step = (name: string | RegExp) => screen.findByRole('heading', { level: 3, name })
const isGold = (el: HTMLElement) => el.className.includes('bg-polaris ')

describe('Your listening', () => {
  it('shows how much there is, from when to when, and from where', async () => {
    state.plays = HISTORY
    await show()
    expect(screen.getByText('68,520 plays')).toBeTruthy()
    expect(docsLinks()).toEqual(['/your-listening/'])
    expect(screen.getByText('April 11, 2015 to December 1, 2026')).toBeTruthy()
    const spotify = screen.getByText('Spotify', { selector: 'dt' }).closest('div') as HTMLElement
    expect(spotify.textContent).toContain('68,400')
    expect(spotify.textContent).toContain('April 11, 2015 to August 28, 2025')
    expect(screen.getByText('Sent by your music server')).toBeTruthy()
  })

  it('says who can see it, and offers to delete only what is there', async () => {
    await show()
    expect(screen.getByText(/only you see your history; admins can't open it/)).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Delete everything' })).toBeNull()
  })

  it('is not there without music and without a history', async () => {
    state.music = false
    renderPage()
    await waitFor(() => expect(screen.queryByText('Loading your listening…')).toBeNull())
    expect(screen.queryByRole('heading', { name: 'Your data' })).toBeNull()
  })

  it('offers to try again when it cannot be loaded', async () => {
    api.GET.mockResolvedValue({
      error: { code: 'unavailable' },
      response: new Response(null, { status: 503 }),
    })
    renderPage()
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeTruthy()
  })

  it('stays after deleting a history from when there was music', async () => {
    state.music = false
    state.plays = HISTORY
    await show()
    press('Delete everything')
    const ask = await screen.findByRole('alertdialog')
    state.plays = PLAYS
    press('Delete everything', ask)
    expect(await screen.findByText(/Nothing here yet/)).toBeTruthy()
    expect(screen.getByRole('heading', { name: 'Your data' })).toBeTruthy()
  })

  it('says that the mixes end with the history', async () => {
    state.plays = HISTORY
    const { timeZone } = Intl.DateTimeFormat().resolvedOptions()
    state.mixes = { ...NO_MIXES, availability: 'available', on: true, timeZone }
    await show()
    await waitFor(() => expect(api.GET).toHaveBeenCalledWith('/api/v1/me/mixes'))
    press('Delete everything')
    const ask = await screen.findByRole('alertdialog')
    expect(ask.textContent).toContain('Your mixes end too')
  })

  it('deletes everything only after asking', async () => {
    state.plays = { ...HISTORY, receiving: true }
    await show()
    press('Delete everything')
    const ask = await screen.findByRole('alertdialog')
    expect(ask.textContent).toContain('68,520 plays')
    expect(ask.textContent).toContain('New plays keep coming in')
    expect(api.DELETE).not.toHaveBeenCalled()
    state.plays = PLAYS
    press('Delete everything', ask)
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(api.DELETE).toHaveBeenCalledWith('/api/v1/me/plays')
    expect(await screen.findByText(/Nothing here yet/)).toBeTruthy()
    expectFocusNotOnBody()
  })
})

describe('receiving new plays', () => {
  it('shows the token once', async () => {
    api.POST.mockResolvedValue(ok({ token: 'placeholder-token', address: '/listenbrainz/1/' }))
    await show()
    state.plays = { ...PLAYS, receiving: true }
    press('Turn on', card('New plays'))
    const dialog = await screen.findByRole('dialog', { name: 'Connect your music server' })
    expect(within(dialog).getByText('placeholder-token')).toBeTruthy()
    // The server knows only the path without a public address.
    expect(within(dialog).getByText(`${window.location.origin}/listenbrainz/1/`)).toBeTruthy()
    press('Entered', dialog)
    await waitFor(() => expect(screen.queryByText('placeholder-token')).toBeNull())
    expect(within(card('New plays')).getByText('Nothing has arrived yet')).toBeTruthy()
  })

  it('says when it works, and turns off after asking', async () => {
    state.plays = { ...PLAYS, receiving: true, lastUsedAt: new Date().toISOString() }
    await show()
    expect(within(card('New plays')).getByText('Connected')).toBeTruthy()
    press('Turn off')
    const ask = await screen.findByRole('alertdialog')
    expect(ask.textContent).toContain('Everything in your history stays.')
    state.plays = PLAYS
    press('Turn off', ask)
    await waitFor(() => expect(api.DELETE).toHaveBeenCalledWith('/api/v1/me/plays/token'))
    expect(await screen.findByRole('button', { name: 'Turn on' })).toBeTruthy()
  })
})

describe('when nothing arrives', () => {
  const note = /check in the app's settings that scrobbling is turned on/

  const token = /check in your music server that your token is entered/
  const silent = {
    receiving: true,
    nothingArrives: true,
    createdAt: '2026-11-01T08:00:00Z',
    lastUsedAt: '2026-12-02T08:00:00Z',
  }

  it('says since when, not counting imported plays', async () => {
    state.plays = { ...HISTORY, ...silent, lastPlayedAt: '2026-12-20T08:00:00Z' }
    await show()
    expect(screen.getByText(note).textContent).toContain(
      'Nothing has arrived from your music app since December 1, 2026.',
    )
    expect(screen.queryByText(token)).toBeNull()
  })

  it('counts from when receiving was turned on again, and names an unused token', async () => {
    state.plays = {
      ...HISTORY,
      ...silent,
      createdAt: '2026-12-16T08:00:00Z',
      lastUsedAt: null,
    }
    await show()
    expect(screen.getByText(note).textContent).toContain('since December 16, 2026.')
    expect(screen.getByText(token)).toBeTruthy()
  })

  it('says so when there is no play at all', async () => {
    state.plays = { ...PLAYS, ...silent }
    await show()
    expect(screen.getByText(note).textContent).toContain(
      'There are no plays from your music app here yet.',
    )
    expect(screen.queryByText(token)).toBeNull()
  })

  it('keeps quiet otherwise', async () => {
    state.plays = { ...HISTORY, receiving: true }
    await show()
    expect(screen.queryByText(note)).toBeNull()
  })
})

describe('the history from Spotify', () => {
  it('remembers on the server that the member waits', async () => {
    await show()
    press('Get history')
    await step('Ask Spotify for your history')
    const link = screen.getByRole('link', { name: /Open Spotify/ })
    expect(link.getAttribute('href')).toBe('https://www.spotify.com/account/privacy/')
    state.plays = { ...PLAYS, spotifyRequestedAt: '2026-12-19T10:00:00Z' }
    press('Requested, next')
    await step('Confirm the email from Spotify')
    expect(api.PUT).toHaveBeenCalledWith('/api/v1/me/plays/spotify-request')
    press('Confirmed, next')
    await step("Now it's Spotify's turn")
    expect(screen.getAllByText(/Requested on December 19, 2026/).length).toBeGreaterThan(0)
  })

  it('reopens at Wait, also elsewhere, and can stop waiting', async () => {
    state.plays = { ...PLAYS, spotifyRequestedAt: '2026-12-10T10:00:00Z' }
    await show()
    const go = within(card('Spotify')).getByRole('button', { name: 'Continue' })
    expect(isGold(go)).toBe(true)
    fireEvent.click(go)
    await step("Now it's Spotify's turn")
    state.plays = PLAYS
    press("I'm no longer waiting")
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(api.DELETE).toHaveBeenCalledWith('/api/v1/me/plays/spotify-request')
    expect(within(card('Spotify')).getByRole('button', { name: 'Get history' })).toBeTruthy()
  })

  it('says from when a later file is needed', async () => {
    state.plays = HISTORY
    await show()
    press('Get newer history')
    await step('Ask Spotify for your history')
    expect(screen.getByText(/has your Spotify history up to August 28, 2025/)).toBeTruthy()
  })

  it('uploads, shows what was found, and imports only when told to', async () => {
    await show()
    press('Get history')
    press('I already have the file')
    await step('Upload the file')
    expect(api.PUT).not.toHaveBeenCalled()
    const checked = anImport({})
    api.POST.mockImplementation(() => {
      state.import = checked
      return Promise.resolve(ok(checked))
    })
    const pick = screen.getByLabelText(/Drop the file here or choose it/)
    fireEvent.change(pick, { target: { files: [new File(['x'], 'a.zip')] } })
    await step('1,000 plays found')
    expect(screen.getByText(/Nothing is imported yet/)).toBeTruthy()
    expect(screen.getByText('Private sessions, left out').nextSibling?.textContent).toBe('12')
    // Nothing that is zero.
    expect(screen.queryByText(/Podcasts/)).toBeNull()

    state.import = anImport({ state: 'waiting' })
    api.POST.mockResolvedValue(ok(state.import))
    press('Import')
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(api.POST).toHaveBeenLastCalledWith('/api/v1/me/plays/import/confirm', {
      body: { id: 9 },
    })
    expect(within(card('Spotify')).getByText('Starts in a moment')).toBeTruthy()
  })

  it('keeps the date of the request when only going back to read again', async () => {
    state.plays = { ...PLAYS, spotifyRequestedAt: '2026-12-10T10:00:00Z' }
    await show()
    press('Continue')
    await step("Now it's Spotify's turn")
    press('Back')
    press('Back')
    press('Requested, next')
    await step('Confirm the email from Spotify')
    expect(api.PUT).not.toHaveBeenCalled()
  })

  it('discards only what still waits for confirmation', async () => {
    state.import = anImport({})
    await show()
    press('Discard')
    await waitFor(() =>
      expect(api.DELETE).toHaveBeenCalledWith('/api/v1/me/plays/import', {
        params: { query: { id: 9, unconfirmed: true } },
      }),
    )
    await waitFor(() => expect(document.activeElement?.tagName).toBe('H1'))
    // Confirmed on another device meanwhile: now the page shows that.
    state.import = anImport({ state: 'running' })
    api.DELETE.mockResolvedValue({
      error: { code: 'plays.import_under_way' },
      response: new Response(null, { status: 409 }),
    })
    press('Discard')
    expect(await screen.findByText('Being imported')).toBeTruthy()
  })

  it('leads from the wrong package back to the first step', async () => {
    api.POST.mockResolvedValue({
      error: { code: 'plays.import_wrong_package' },
      response: new Response(null, { status: 422 }),
    })
    await show()
    press('Get history')
    press('I already have the file')
    const pick = await screen.findByLabelText(/Drop the file here or choose it/)
    fireEvent.change(pick, { target: { files: [new File(['x'], 'a.zip')] } })
    await step('This is a different package')
    press('Back to requesting')
    await step('Ask Spotify for your history')
  })
})

describe('an import under way', () => {
  it('shows how far it is and ends only after asking', async () => {
    state.import = anImport({ state: 'running', processed: 250 })
    await show()
    const spotify = card('Spotify')
    expect(within(spotify).getByRole('progressbar').getAttribute('aria-valuenow')).toBe('25')
    // One import at a time.
    expect(within(card('Keller')).queryByRole('button')).toBeNull()
    press('Stop import', spotify)
    const ask = await screen.findByRole('alertdialog')
    expect(ask.textContent).toContain('Plays imported so far stay.')
    expect(api.DELETE).not.toHaveBeenCalled()
    state.import = null
    press('Stop import', ask)
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(api.DELETE).toHaveBeenCalledWith('/api/v1/me/plays/import', {
      params: { query: { id: 9, unconfirmed: false } },
    })
    expectFocusNotOnBody()
  })
})

describe('plays from a music server', () => {
  const signIn = (username: string) => {
    fireEvent.change(screen.getByLabelText('Username there'), { target: { value: username } })
    fireEvent.change(screen.getByLabelText('Password there'), { target: { value: 'pw' } })
  }
  const answerWith = (next: object) =>
    api.POST.mockImplementation(() => {
      state.import = next
      return Promise.resolve(ok(next))
    })

  it('skips the choice with one server, and says what happens to the password', async () => {
    await show()
    press('Get plays', card('Keller'))
    await step('Sign in to Keller')
    expect(
      screen.getByText(/uses the password once to fetch your plays, then deletes it/),
    ).toBeTruthy()
    const password = screen.getByLabelText('Password there')
    expect(password.getAttribute('type')).toBe('password')
    expect(password.getAttribute('autocomplete')).toBe('new-password')
    // Nothing is sent without both.
    press('Get plays', screen.getByRole('dialog'))
    expect(api.POST).not.toHaveBeenCalled()
    expect(document.activeElement).toBe(screen.getByLabelText('Username there'))
  })

  it('clears the password once sent, keeps the name for another try', async () => {
    await show()
    press('Get plays', card('Keller'))
    signIn('lena')
    answerWith(fromServer({ state: 'failed', failure: 'wrongLogin', plays: 0 }))
    press('Get plays', screen.getByRole('dialog'))
    await step("That sign-in didn't work")
    expect(api.POST).toHaveBeenCalledWith('/api/v1/me/plays/import/servers', {
      body: { serviceId: 4, username: 'lena', password: 'pw' },
    })
    press('Try again', screen.getByRole('dialog'))
    expect(screen.getByLabelText('Username there')).toHaveProperty('value', 'lena')
    expect(screen.getByLabelText('Password there')).toHaveProperty('value', '')
  })

  it('does not say everything was there already when there was no room', async () => {
    await show()
    press('Get plays', card('Keller'))
    signIn('lena')
    const result = { added: 0, alreadyThere: 10, notStored: 3_000, unreadable: 0 }
    answerWith(fromServer({ state: 'done', finishedAt: '2026-12-19T11:00:00Z', result }))
    press('Get plays', screen.getByRole('dialog'))
    await step('No plays added')
  })

  it('leads to following artists: with a history, and where an import has ended', async () => {
    state.plays = HISTORY
    state.import = fromServer({
      state: 'done',
      finishedAt: '2026-12-19T11:00:00Z',
      result: { added: 3_465, alreadyThere: 0, notStored: 0, unreadable: 0 },
    })
    await show()
    const links = [
      screen.getByRole('link', { name: 'Choose artists' }),
      within(card('Keller')).getByRole('link', { name: 'Follow your artists' }),
    ]
    for (const link of links) expect(link.getAttribute('href')).toBe('/for-you/artists')
  })

  it.each([
    ['who has no history yet', PLAYS, true],
    ['who cannot follow artists', HISTORY, false],
  ])('does not lead a member there %s', async (_, plays, requestable) => {
    state.plays = plays
    state.requestable = requestable
    await show()
    expect(screen.queryByRole('link', { name: 'Choose artists' })).toBeNull()
  })

  it('offers to follow artists at the end of an import from a server', async () => {
    await show()
    press('Get plays', card('Keller'))
    signIn('lena')
    answerWith(
      fromServer({
        state: 'done',
        finishedAt: '2026-12-19T11:00:00Z',
        result: { added: 3_465, alreadyThere: 0, notStored: 0, unreadable: 0 },
      }),
    )
    press('Get plays', screen.getByRole('dialog'))
    await step('3,465 plays added')
    press('Follow your artists', screen.getByRole('dialog'))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  })

  it('offers a second account after a success', async () => {
    await show()
    press('Get plays', card('Keller'))
    signIn('lena')
    answerWith(
      fromServer({
        state: 'done',
        finishedAt: '2026-12-19T11:00:00Z',
        result: { added: 3_465, alreadyThere: 0, notStored: 0, unreadable: 15 },
      }),
    )
    press('Get plays', screen.getByRole('dialog'))
    await step('3,465 plays added')
    press('Another account', screen.getByRole('dialog'))
    expect(screen.getByLabelText('Username there')).toHaveProperty('value', '')
  })

  it.each([
    ['wrongLogin', "That sign-in didn't work", 'Try again'],
    ['loginLocked', 'Keller takes no sign-ins right now', 'Close'],
    ['unreachable', "Keller isn't answering", 'Close'],
    ['tooOld', 'Keller needs an update', 'Close'],
    ['noPlays', 'No plays found', 'Another account'],
    ['interrupted', 'The import was interrupted', 'Try again'],
    ['unexpectedAnswer', 'Keller gave an odd answer', 'Close'],
    [null, "The import didn't work", 'Try again'],
  ])('explains the failure %s and what to do', async (failure, heading, gold) => {
    await show()
    press('Get plays', card('Keller'))
    signIn('lena')
    answerWith(fromServer({ state: 'failed', failure, plays: 0 }))
    press('Get plays', screen.getByRole('dialog'))
    await step(heading)
    const buttons = within(screen.getByRole('dialog')).getAllByRole('button')
    expect(buttons.filter(isGold).map((b) => b.textContent)).toEqual([gold])
  })

  it('lets choose between several, but not one that is too old', async () => {
    state.servers = [
      { id: 3, name: 'Alt', tooOld: true },
      SERVER,
      { id: 5, name: 'Garten', tooOld: false },
    ]
    await show()
    press('Get plays', card('Your music server'))
    await step('Which music server?')
    expect(screen.getByRole('radio', { name: /Alt/ })).toHaveProperty('disabled', true)
    expect(screen.getByRole('radio', { name: 'Keller' })).toHaveProperty('checked', true)
    fireEvent.click(screen.getByRole('radio', { name: 'Garten' }))
    press('Next')
    await step('Sign in to Garten')
    signIn('lena')
    answerWith(fromServer({ state: 'waiting', plays: 0 }))
    press('Get plays', screen.getByRole('dialog'))
    await step('Starr is signing in')
    expect(api.POST.mock.calls[0]?.[1].body.serviceId).toBe(5)
  })

  it('warns that a checked Spotify file would be discarded', async () => {
    state.import = anImport({})
    await show()
    press('Get plays', card('Keller'))
    expect(await screen.findByText(/Your Spotify file isn't imported yet/)).toBeTruthy()
  })

  it('has no card without a server', async () => {
    state.servers = []
    await show()
    expect(screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent)).toEqual([
      'New plays',
      'Spotify',
    ])
  })

  it('offers the history as a file, and nothing to take along without plays', async () => {
    state.plays = HISTORY
    state.import = anImport({ state: 'running', processed: 10 })
    const { unmount } = renderPage()
    const link = await screen.findByRole('link', { name: 'Download' })
    expect(link.getAttribute('href')).toBe('/api/v1/me/plays/export')
    expect(link.hasAttribute('download')).toBe(true)
    expect(screen.getByText(/^68,520 plays in one JSON file/)).toBeTruthy()
    expect(screen.getByText(/The file holds what is there so far/)).toBeTruthy()
    unmount()

    state.plays = PLAYS
    state.import = null
    renderPage()
    await screen.findByText(/Nothing here yet/)
    expect(screen.queryByRole('link', { name: 'Download' })).toBeNull()
  })
})

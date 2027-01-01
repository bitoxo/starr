import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { useState } from 'react'
import { useLocation } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { Service, ServiceType } from '@/api/services'
import { docsLinks } from '@/test/docs'
import { expectFocusNotOnBody } from '@/test/focus'
import { fail, ok, renderWithProviders } from '@/test/render'

import { AddServiceWizard } from './AddServiceWizard'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn(), PUT: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const type = (
  typeId: string,
  displayName: string,
  capabilities: string[],
  categories: string[],
  more: Partial<ServiceType> = {},
) =>
  ({
    typeId,
    displayName,
    capabilities,
    categories,
    minVersion: '1.0.0.0',
    needsCredential: true,
    credential: 'api_key',
    defaultBaseUrl: null,
    ...more,
  }) as ServiceType

const NO_KEY = { needsCredential: false, credential: 'none' } as const
const TYPES = [
  type('radarr', 'Radarr', ['requests'], ['movies']),
  type('sonarr', 'Sonarr', ['requests'], ['series']),
  type('whisparr', 'Whisparr', ['requests'], ['adult']),
  type('tmdb', 'TMDB', ['metadata'], ['movies', 'series'], {
    defaultBaseUrl: 'https://api.themoviedb.org',
  }),
  type('musicbrainz', 'MusicBrainz', ['metadata'], ['music'], {
    ...NO_KEY,
    defaultBaseUrl: 'https://musicbrainz.org',
  }),
  type('deezer', 'Deezer', ['metadata'], ['music'], {
    ...NO_KEY,
    defaultBaseUrl: 'https://api.deezer.com',
    termsUrl: 'https://developers.deezer.com/termsofuse',
  }),
  type('jellyfin', 'Jellyfin', ['libraries', 'accounts'], ['movies', 'series', 'music', 'adult']),
  type('navidrome', 'Navidrome', ['libraries', 'accounts'], ['music'], { credential: 'login' }),
]

type Lib = { id: string; name: string; content: string }

/** A small Starr: services, their checks, categories and the libraries a server lists. */
const server = {
  services: [] as Service[],
  /** How the next checks end: an error code, or null for success. */
  checks: [] as (string | null)[],
  /** Which of the next PUTs fails, counted from 1; 0: none. */
  failPut: 0,
  /** How the next runs end, if not well. */
  runs: [] as string[],
  /** The check never finishes. */
  stuck: false,
  libraries: [] as Lib[],
  listError: null as string | null,
  categories: [] as Record<string, unknown>[],
  nextId: 10,
  outcome: new Map<number, string | null>(),
}

const category = (name: string, enabled = true) => ({
  category: name,
  enabled,
  catalogs: [],
  source: null,
  consumers: [] as unknown[],
})

beforeEach(() => {
  for (const call of Object.values(api)) call.mockReset()
  Object.assign(server, {
    services: [],
    checks: [],
    stuck: false,
    runs: [],
    failPut: 0,
    libraries: [],
    listError: null,
    nextId: 10,
    categories: [
      category('movies'),
      category('series', false),
      category('music'),
      category('adult', false),
    ],
  })
  server.outcome.clear()

  type Init = {
    params?: { path?: Record<string, string | number>; query?: Record<string, number> }
    body?: Record<string, unknown>
  }
  api.GET.mockImplementation((path: string, init?: Init) => {
    const id = Number(init?.params?.path?.id)
    switch (path) {
      case '/api/v1/service-types':
        return Promise.resolve(ok(TYPES))
      case '/api/v1/services':
        return Promise.resolve(ok([...server.services]))
      case '/api/v1/categories':
        return Promise.resolve(ok(structuredClone(server.categories)))
      case '/api/v1/runs': {
        const jobId = Number(init?.params?.query?.jobId)
        const runs = server.stuck
          ? []
          : [{ id: jobId, state: server.runs.shift() ?? 'succeeded', error: null }]
        return Promise.resolve(ok({ runs }))
      }
      case '/api/v1/runs/{id}':
        return Promise.resolve(
          ok({ id, state: 'succeeded', report: { items: [{ detail: 'the service said no' }] } }),
        )
      case '/api/v1/services/{id}': {
        const found = server.services.find((s) => s.id === id)
        if (!found) return Promise.resolve(fail('services.not_found', 404))
        const lastError = server.outcome.get(id) ?? null
        return Promise.resolve(
          ok({
            ...found,
            lastError,
            lastCheckAt: '2026-12-19T10:00:00Z',
            detectedVersion: lastError && lastError !== 'version_unsupported' ? null : '6.4.4',
          }),
        )
      }
      case '/api/v1/services/{id}/libraries':
        return Promise.resolve(
          ok({
            serviceId: id,
            listedAt: '2026-12-19T10:00:01Z',
            complete: server.listError ? null : true,
            error: server.listError,
            libraries: server.listError ? [] : server.libraries,
          }),
        )
    }
    return Promise.resolve(ok([]))
  })
  api.POST.mockImplementation((path: string, init: Init) => {
    const body = init?.body ?? {}
    if (path === '/api/v1/services') {
      if (server.services.some((s) => s.name === body.name)) {
        return Promise.resolve(fail('services.name_taken', 409))
      }
      // Like SQLite: the id of the last service is given again once that is removed.
      const id = Math.max(9, ...server.services.map((s) => s.id)) + 1
      const service = {
        id,
        adapterType: body.adapterType,
        name: body.name,
        baseUrl: body.baseUrl,
        publicUrl: body.publicUrl ?? null,
        capabilities: [],
        notices: [],
        lastCheckAt: null,
        lastError: null,
        writes: { kind: 'none', automatic: false },
        createdAt: '2026-12-19T10:00:00Z',
        updatedAt: '2026-12-19T10:00:00Z',
      } as unknown as Service
      server.services.push(service)
      server.outcome.set(id, server.checks.shift() ?? null)
      return Promise.resolve(ok({ service, jobId: server.nextId++ }, 202))
    }
    if (path === '/api/v1/categories/{category}/roles') {
      const entry = server.categories.find((c) => c.category === init.params?.path?.category) as {
        consumers: unknown[]
      }
      entry.consumers.push({
        id: server.nextId++,
        serviceId: body.serviceId,
        serviceName: 'Jellyfin',
        libraries: [],
      })
      return Promise.resolve(ok(structuredClone(entry), 201))
    }
    if (path === '/api/v1/services/{id}/check') {
      server.outcome.set(Number(init.params?.path?.id), server.checks.shift() ?? null)
    }
    return Promise.resolve(ok({ jobId: server.nextId++ }, 202))
  })
  api.PUT.mockImplementation((path: string, init: Init) => {
    if (server.failPut > 0 && --server.failPut === 0) {
      return Promise.resolve(fail('unavailable', 500))
    }
    const entry = server.categories.find((c) => c.category === init.params?.path?.category) as
      { consumers: { id: number; libraries: { id: string }[] }[] } | undefined
    if (path.endsWith('/roles/{id}/libraries')) {
      const role = entry?.consumers.find((c) => c.id === init.params?.path?.id)
      if (role) role.libraries = (init.body?.libraryIds as string[]).map((id) => ({ id }))
    }
    return Promise.resolve(ok(structuredClone(entry ?? {})))
  })
  api.DELETE.mockImplementation((_path: string, init: Init) => {
    server.services = server.services.filter((s) => s.id !== init.params?.path?.id)
    return Promise.resolve(ok(undefined, 204))
  })
})

function Where() {
  return <output aria-label="path">{useLocation().pathname}</output>
}

function Page() {
  const [open, setOpen] = useState(false)
  return (
    <main>
      <h1>Services</h1>
      <button type="button" onClick={() => setOpen(true)}>
        Add service
      </button>
      <Where />
      {open && <AddServiceWizard onClosed={() => setOpen(false)} />}
    </main>
  )
}

async function open() {
  const view = renderWithProviders(<Page />)
  const opener = screen.getByRole('button', { name: 'Add service' })
  opener.focus()
  fireEvent.click(opener)
  await screen.findByRole('radio', { name: /^Radarr/ })
  return view
}

const heading = (name: string | RegExp) => screen.findByRole('heading', { name, level: 3 })
const press = (name: string | RegExp) => fireEvent.click(screen.getByRole('button', { name }))
const fill = (label: string, value: string) =>
  fireEvent.change(screen.getByLabelText(label), { target: { value } })
const value = (label: string) => (screen.getByLabelText(label) as HTMLInputElement).value

async function choose(name: string) {
  fireEvent.click(screen.getByRole('radio', { name: new RegExp(`^${name}`) }))
  press('Continue')
  await heading(`Connect ${name}`)
}

async function connectRadarr() {
  const view = await open()
  await choose('Radarr')
  fill('URL', 'http://radarr:7878')
  fill('API key', 'k3y')
  press('Connect and check')
  return view
}

const created = () => api.POST.mock.calls.filter(([path]) => path === '/api/v1/services')

describe('Adding a service: choose', () => {
  it('offers every type in groups with what it does, and goes on only with a choice', async () => {
    await open()
    const servers = screen.getByRole('group', { name: 'Where members watch and listen' })
    expect(within(servers).getAllByRole('radio')).toHaveLength(2)
    const sources = screen.getByRole('group', { name: 'Fetch what members request' })
    expect(
      within(sources).getByRole('radio', { name: /Gets the movies members request/ }),
    ).toBeTruthy()
    // The private category's own types stand apart, under the name admins know.
    const apart = screen.getByRole('group', { name: 'Private' })
    expect(within(apart).getAllByRole('radio')).toHaveLength(1)
    expect(screen.getByRole('button', { name: 'Continue' })).toHaveProperty('disabled', true)
  })

  it('marks what is there already and does not offer a second one where one is enough', async () => {
    server.services = [
      { id: 1, adapterType: 'radarr', name: 'Radarr' },
      { id: 2, adapterType: 'musicbrainz', name: 'MusicBrainz' },
    ] as Service[]
    await open()
    const radarr = await screen.findByRole('radio', { name: /Radarr.*Already added/ })
    expect(radarr).toHaveProperty('disabled', false)
    expect(screen.getByRole('radio', { name: /MusicBrainz.*needs only one/ })).toHaveProperty(
      'disabled',
      true,
    )
  })

  it('shows the Libraries step only for types that have libraries', async () => {
    await open()
    const steps = () =>
      within(screen.getByRole('list', { name: 'Steps' }))
        .getAllByRole('listitem')
        .map((li) => li.textContent)
    fireEvent.click(screen.getByRole('radio', { name: /^Jellyfin/ }))
    expect(steps()).toEqual(['Choose', 'Connect', 'Check', 'Libraries'])
    fireEvent.click(screen.getByRole('radio', { name: /^Radarr/ }))
    expect(steps()).toEqual(['Choose', 'Connect', 'Check'])
  })
})

describe('Adding a service: connect', () => {
  it('says where the key is and reports all missing fields at once', async () => {
    await open()
    await choose('Sonarr')
    expect(screen.getByText(/API key of Sonarr: there, open Settings → General/)).toBeTruthy()
    expect(docsLinks()).toEqual(['/services/#address-and-key'])
    expect(value('Name')).toBe('Sonarr')
    expect(screen.getByLabelText('URL').getAttribute('placeholder')).toBe('http://sonarr:8989')
    press('Connect and check')
    await waitFor(() => expect(screen.getAllByText('This field is required.')).toHaveLength(1))
    expect(screen.getByLabelText('URL').getAttribute('aria-invalid')).toBe('true')
    expect(screen.getByLabelText('API key').getAttribute('aria-invalid')).toBe('true')
    await waitFor(() => expect(document.activeElement).toBe(screen.getByLabelText('URL')))
    expect(api.POST).not.toHaveBeenCalled()
  })

  it('takes a login where there is no key, the password exactly as typed', async () => {
    await open()
    await choose('Navidrome')
    expect(screen.queryByLabelText(/API key/)).toBeNull()
    fill('URL', 'http://navidrome:4533')
    fill('Public URL (optional)', 'https://music.example.com')
    press('Connect and check')
    await waitFor(() =>
      expect(screen.getByLabelText('Admin username').getAttribute('aria-invalid')).toBe('true'),
    )
    fill('Admin username', 'starr')
    fill('Password', ' secret ')
    press('Connect and check')
    await heading('Navidrome is connected')
    expect(created()[0]?.[1].body).toEqual({
      adapterType: 'navidrome',
      name: 'Navidrome',
      baseUrl: 'http://navidrome:4533',
      username: 'starr',
      password: ' secret ',
      publicUrl: 'https://music.example.com',
    })
  })

  it('leads to the mirror guide for MusicBrainz, and nowhere where nothing is to be found', async () => {
    await open()
    await choose('MusicBrainz')
    expect(docsLinks()).toEqual(['/musicbrainz-mirror/'])
    press('Back')
    await choose('Deezer')
    expect(docsLinks()).toEqual([])
    press('Back')
    // Its text has the link to TMDB's own page.
    await choose('TMDB')
    expect(docsLinks()).toEqual([])
  })

  it('links the terms of a type that has them and adds it only once they are accepted', async () => {
    await open()
    await choose('Deezer')
    expect(value('URL')).toBe('https://api.deezer.com')
    expect(
      screen.getByRole('link', { name: "Read Deezer's terms of use" }).getAttribute('href'),
    ).toBe('https://developers.deezer.com/termsofuse')
    press('Connect and check')
    await screen.findByText("Accept Deezer's terms to add it.")
    expect(api.POST).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('checkbox', { name: /accept Deezer's terms/ }))
    press('Connect and check')
    await heading('Deezer is connected')
    expect(created()[0]?.[1].body).toMatchObject({ termsAccepted: true })
  })

  it('keeps what was typed when going back, and starts over for another type', async () => {
    await open()
    await choose('Radarr')
    fill('Name', 'Movies 4K')
    fill('URL', 'http://radarr:7878')
    fill('API key', 'k3y')
    press('Back')
    await heading('What do you want to connect?')
    expect(screen.getByRole('radio', { name: /^Radarr/ })).toHaveProperty('checked', true)
    press('Continue')
    await heading('Connect Radarr')
    expect([value('Name'), value('URL'), value('API key')]).toEqual([
      'Movies 4K',
      'http://radarr:7878',
      'k3y',
    ])
    // Another product never gets the first one's key.
    press('Back')
    await choose('Sonarr')
    expect([value('Name'), value('URL'), value('API key')]).toEqual(['Sonarr', '', ''])
  })

  it('shows why the server refused it, with the input kept and nothing to check', async () => {
    server.services = [{ id: 1, adapterType: 'sonarr', name: 'Radarr' }] as Service[]
    await connectRadarr()
    expect((await screen.findByRole('alert')).textContent).toBe(
      'A service with this name already exists.',
    )
    expect(value('API key')).toBe('k3y')
  })

  it('asks before typed input is lost', async () => {
    await open()
    await choose('Radarr')
    fill('URL', 'http://radarr:7878')
    press('Close')
    const ask = await screen.findByRole('alertdialog', { name: 'Leave without saving?' })
    fireEvent.click(within(ask).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(value('URL')).toBe('http://radarr:7878')
    press('Close')
    fireEvent.click(await screen.findByRole('button', { name: 'Leave' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(api.POST).not.toHaveBeenCalled()
  })

  it('closes at once while nothing was typed and gives the focus back', async () => {
    await open()
    await choose('Radarr')
    fireEvent.keyDown(document.activeElement as Element, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expectFocusNotOnBody()
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Add service' }))
  })
})

describe('Adding a service: check', () => {
  it('finishes with what comes next for a type without libraries', async () => {
    await connectRadarr()
    const done = await heading('Radarr is connected')
    await waitFor(() => expect(document.activeElement).toBe(done))
    expect(screen.getByText('Connected to Radarr 6.4.4.')).toBeTruthy()
    expect(screen.getByText(/make it the source of Movies/)).toBeTruthy()
    expect(api.DELETE).not.toHaveBeenCalled()
    press('Set up Movies')
    expect(screen.getByLabelText('path').textContent).toBe('/admin/media/categories/movies')
  })

  it('can be closed without asking once the service is saved', async () => {
    await connectRadarr()
    await heading('Radarr is connected')
    press('Done')
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(server.services).toHaveLength(1)
  })

  it('says that the service is saved while the check still runs', async () => {
    server.stuck = true
    await connectRadarr()
    await heading('Checking Radarr')
    expect(screen.getByText(/Radarr is saved\. You can close this window/)).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Back' })).toBeNull()
  })

  it.each([
    ['a wrong key', 'credentials_invalid', 'The service rejected the credentials.'],
    ['an address nobody answers at', 'transient', /could not reach the service/],
  ])('leaves nothing behind after %s, and a retry adds one service', async (_, code, message) => {
    server.checks = [code]
    await connectRadarr()
    const failed = await heading('Radarr could not be connected')
    expect(document.activeElement).toBe(failed)
    expect(screen.getByText(message)).toBeTruthy()
    await screen.findByText(/Nothing was saved/)
    expect(docsLinks()).toEqual(['/troubleshooting/#connecting-services'])
    expect(server.services).toEqual([])

    press('Correct the details')
    await heading('Connect Radarr')
    expect([value('URL'), value('API key')]).toEqual(['http://radarr:7878', 'k3y'])
    fill('API key', 'right')
    press('Connect and check')
    await heading('Radarr is connected')
    expect(created()).toHaveLength(2)
    expect(server.services.map((s) => s.name)).toEqual(['Radarr'])
  })

  it('tries again with the same details', async () => {
    server.checks = ['transient']
    await connectRadarr()
    await screen.findByText(/Nothing was saved/)
    press('Try again')
    await heading('Radarr is connected')
    expect(created()[1]?.[1].body).toEqual(created()[0]?.[1].body)
    expect(server.services).toHaveLength(1)
  })

  it('asks before the input of a failed attempt is lost', async () => {
    server.checks = ['credentials_invalid']
    await connectRadarr()
    await screen.findByText(/Nothing was saved/)
    press('Close')
    expect(await screen.findByRole('alertdialog', { name: 'Leave without saving?' })).toBeTruthy()
  })

  it('says so when the failed attempt could not be removed, and replaces it on retry', async () => {
    server.checks = ['credentials_invalid']
    api.DELETE.mockResolvedValueOnce(fail('unavailable', 500))
    await connectRadarr()
    expect(await screen.findByText(/is still listed under Services/)).toBeTruthy()
    press('Correct the details')
    await heading('Connect Radarr')
    press('Connect and check')
    await heading('Radarr is connected')
    expect(server.services).toHaveLength(1)
  })

  it('keeps a service whose version is too old and says what that means', async () => {
    server.checks = ['version_unsupported']
    await connectRadarr()
    await heading('Radarr is connected, but needs a look')
    expect(screen.getByText(/older than Starr supports\. Starr stays read-only/)).toBeTruthy()
    expect(docsLinks()).toEqual(['/services/#older-versions'])
    expect(api.DELETE).not.toHaveBeenCalled()
    expect(screen.getByRole('button', { name: 'Set up Movies' })).toBeTruthy()
  })

  it('removes every failed attempt, one after the other', async () => {
    server.checks = ['credentials_invalid', 'transient']
    await connectRadarr()
    await screen.findByText(/Nothing was saved/)
    press('Try again')
    expect(await screen.findByText(/could not reach the service/)).toBeTruthy()
    await screen.findByText(/Nothing was saved/)
    expect(server.services).toEqual([])
    expect(api.DELETE).toHaveBeenCalledTimes(2)
  })

  it('does not call a service connected whose check was put off, and checks it again', async () => {
    server.checks = ['throttled', 'credentials_invalid']
    await connectRadarr()
    await heading('Radarr is saved, but not checked yet')
    expect(server.services).toHaveLength(1)
    press('Check again')
    // Only now it shows that the key is wrong: the usual way back, with the input.
    await heading('Radarr could not be connected')
    await screen.findByText(/Nothing was saved/)
    expect(created()).toHaveLength(1)
    press('Correct the details')
    await heading('Connect Radarr')
    expect(value('API key')).toBe('k3y')
  })

  it('keeps a service whose check broke off, and reads the same job anew', async () => {
    server.runs = ['aborted']
    await connectRadarr()
    await heading('Radarr is saved, but not checked yet')
    expect(api.DELETE).not.toHaveBeenCalled()
    // The server still has that job waiting for its second try.
    const jobId = server.nextId - 1
    api.POST.mockResolvedValueOnce(ok({ jobId }, 202))
    press('Check again')
    await heading('Radarr is connected')
    expect(created()).toHaveLength(1)
  })

  it('offers another check when the result cannot be read', async () => {
    const get = api.GET.getMockImplementation() as (path: string, init?: unknown) => unknown
    let broken = true
    api.GET.mockImplementation((path: string, init?: unknown) =>
      broken && path === '/api/v1/services/{id}'
        ? Promise.resolve(fail('unavailable', 500))
        : get(path, init),
    )
    await connectRadarr()
    await heading('Radarr is saved, but not checked yet')
    broken = false
    press('Check again')
    await heading('Radarr is connected')
  })

  it('removes a service that comes back after the window was left', async () => {
    const post = api.POST.getMockImplementation() as (path: string, init: unknown) => unknown
    let answer = () => {}
    api.POST.mockImplementationOnce(
      (path: string, init: unknown) =>
        new Promise((resolve) => {
          answer = () => resolve(post(path, init))
        }),
    )
    await connectRadarr()
    await waitFor(() => expect(created()).toHaveLength(1))
    press('Close')
    fireEvent.click(await screen.findByRole('button', { name: 'Leave' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    answer()
    await waitFor(() => expect(api.DELETE).toHaveBeenCalledTimes(1))
    expect(server.services).toEqual([])
  })

  it('says that a service may be saved when the server broke off', async () => {
    api.POST.mockResolvedValueOnce(fail('internal', 500))
    await connectRadarr()
    expect(await screen.findByText(/may have been saved all the same/)).toBeTruthy()
    expect(value('API key')).toBe('k3y')
  })

  it('lets go of the key once the service is connected', async () => {
    const { client } = await connectRadarr()
    await heading('Radarr is connected')
    await waitFor(() =>
      expect(
        JSON.stringify(
          client
            .getMutationCache()
            .getAll()
            .map((m) => m.state),
        ),
      ).not.toContain('k3y'),
    )
    expect(
      JSON.stringify(
        client
          .getQueryCache()
          .getAll()
          .map((q) => q.state),
      ),
    ).not.toContain('k3y')
  })

  it('speaks of the login, not of a key, for a type with a login', async () => {
    server.checks = ['credentials_invalid']
    await open()
    await choose('Navidrome')
    fill('URL', 'http://navidrome:4533')
    fill('Admin username', 'starr')
    fill('Password', 'x')
    press('Connect and check')
    expect(await screen.findByText(/rejected the username or password/)).toBeTruthy()
    expect(screen.queryByText(/API key/)).toBeNull()
  })
})

describe('Adding a service: libraries', () => {
  async function toLibraries() {
    await open()
    await choose('Jellyfin')
    fill('URL', 'http://jellyfin:8096')
    fill('API key', 'k3y')
    press('Connect and check')
    await heading('Jellyfin is connected')
    press('Go to libraries')
    await heading('What is Jellyfin used for?')
  }

  it('reads the libraries for the chosen categories and saves where each belongs', async () => {
    server.libraries = [
      { id: 'm', name: 'Films', content: 'movies' },
      { id: 's', name: 'Shows', content: 'series' },
      { id: 'b', name: 'Books', content: 'books' },
      { id: 'x', name: 'Mixed', content: 'other' },
    ]
    await toLibraries()
    expect(screen.getByRole('button', { name: 'Read libraries' })).toHaveProperty('disabled', true)
    // The private category is off here, so it is not offered.
    expect(screen.getAllByRole('checkbox')).toHaveLength(3)
    fireEvent.click(screen.getByRole('checkbox', { name: 'Movies' }))
    fireEvent.click(screen.getByRole('checkbox', { name: 'Series' }))
    press('Read libraries')
    await heading('Which library belongs where?')
    expect(value('Films')).toBe('movies')
    expect(value('Shows')).toBe('series')
    expect([value('Books'), value('Mixed')]).toEqual(['', ''])
    fireEvent.change(screen.getByLabelText('Books'), { target: { value: 'none' } })
    press('Save libraries')
    await heading('Jellyfin is set up')

    const puts = api.PUT.mock.calls.map(([path, init]) => [path, init.params.path, init.body])
    const role = (name: string) =>
      (server.categories.find((c) => c.category === name) as { consumers: { id: number }[] })
        .consumers[0]?.id
    expect(puts).toEqual([
      [
        '/api/v1/categories/{category}/roles/{id}/libraries',
        { category: 'movies', id: role('movies') },
        { libraryIds: ['m'] },
      ],
      [
        '/api/v1/categories/{category}/roles/{id}/libraries',
        { category: 'series', id: role('series') },
        { libraryIds: ['s'] },
      ],
      [
        '/api/v1/services/{id}/libraries/{libraryId}/ignored',
        { id: 10, libraryId: 'b' },
        { ignored: true },
      ],
    ])
    // What is still to do: series is off, one library is open, accounts are the admin's call.
    expect(screen.getByText(/Still switched off: Series/)).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Inbox' })).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Accounts' })).toBeTruthy()
    press('Set up Series')
    expect(screen.getByLabelText('path').textContent).toBe('/admin/media/categories/series')
  })

  it('adds each category once, also when reading is tried again', async () => {
    server.listError = 'transient'
    await toLibraries()
    fireEvent.click(screen.getByRole('checkbox', { name: 'Movies' }))
    press('Read libraries')
    await heading('The libraries could not be read')
    expect(screen.getByText(/could not reach the service/)).toBeTruthy()
    press('Try again')
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/jobs/{kind}/trigger', expect.anything()),
    )
    const roles = api.POST.mock.calls.filter(([path]) => path.endsWith('/roles'))
    expect(roles).toHaveLength(1)
  })

  it('moves a library after a save that got only half way', async () => {
    server.libraries = [
      { id: 'm', name: 'Films', content: 'movies' },
      { id: 's', name: 'Shows', content: 'series' },
      { id: 'x', name: 'Mixed', content: 'other' },
    ]
    await toLibraries()
    fireEvent.click(screen.getByRole('checkbox', { name: 'Movies' }))
    fireEvent.click(screen.getByRole('checkbox', { name: 'Series' }))
    press('Read libraries')
    await heading('Which library belongs where?')
    fireEvent.change(screen.getByLabelText('Mixed'), { target: { value: 'movies' } })
    server.failPut = 2
    press('Save libraries')
    await screen.findByRole('alert')
    // Movies has it already; now it goes to series after all.
    fireEvent.change(screen.getByLabelText('Mixed'), { target: { value: 'series' } })
    api.PUT.mockClear()
    press('Save libraries')
    await heading('Jellyfin is set up')
    expect(api.PUT.mock.calls.map(([, init]) => [init.params.path.category, init.body])).toEqual([
      ['movies', { libraryIds: ['m'] }],
      ['series', { libraryIds: ['s', 'x'] }],
    ])
  })

  it('does not go on without the categories, and loads them again', async () => {
    const get = api.GET.getMockImplementation() as (path: string, init?: unknown) => unknown
    let broken = true
    api.GET.mockImplementation((path: string, init?: unknown) =>
      broken && path === '/api/v1/categories'
        ? Promise.resolve(fail('unavailable', 500))
        : get(path, init),
    )
    await toLibraries()
    expect(await screen.findByRole('alert')).toBeTruthy()
    expect(screen.queryByRole('checkbox')).toBeNull()
    broken = false
    press('Try again')
    expect(await screen.findByRole('checkbox', { name: 'Movies' })).toBeTruthy()
  })

  it('offers the private category only where it is on, and never suggests it', async () => {
    server.categories = [category('movies'), category('adult')]
    server.libraries = [{ id: 'x', name: 'Lorem', content: 'other' }]
    await toLibraries()
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Private' }))
    press('Read libraries')
    await heading('Which library belongs where?')
    expect(value('Lorem')).toBe('')
  })

  it('says so when the server has no libraries', async () => {
    await toLibraries()
    fireEvent.click(screen.getByRole('checkbox', { name: 'Movies' }))
    press('Read libraries')
    await heading('Jellyfin has no libraries yet')
  })

  it('can be left for later without changing anything', async () => {
    await toLibraries()
    press('Later')
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(api.POST.mock.calls.filter(([path]) => path.endsWith('/roles'))).toEqual([])
    expect(server.services).toHaveLength(1)
  })

  it('does not ask for the category where there is only one', async () => {
    await open()
    await choose('Navidrome')
    fill('URL', 'http://navidrome:4533')
    fill('Admin username', 'starr')
    fill('Password', 'x')
    press('Connect and check')
    await heading('Navidrome is connected')
    press('Go to libraries')
    expect(await screen.findByText(/adds Navidrome to Music/)).toBeTruthy()
    expect(screen.queryByRole('checkbox')).toBeNull()
    expect(screen.getByRole('button', { name: 'Read libraries' })).toHaveProperty('disabled', false)
  })
})

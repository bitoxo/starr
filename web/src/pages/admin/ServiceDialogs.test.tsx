import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { Service, ServiceType } from '@/api/services'
import { fail, ok, renderWithProviders } from '@/test/render'

import { DeleteServiceDialog, ServiceFormDialog } from './ServiceDialogs'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn(), PATCH: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const TYPES = [
  {
    typeId: 'navidrome',
    displayName: 'Navidrome',
    capabilities: ['libraries'],
    categories: ['music'],
    minVersion: '0.58.0.0',
    needsCredential: true,
    credential: 'login',
    defaultBaseUrl: null,
  },
] satisfies ServiceType[]

describe('Editing a source in use', () => {
  const radarr = {
    id: 3,
    adapterType: 'radarr',
    name: 'Radarr',
    baseUrl: 'http://radarr:7878',
    publicUrl: null,
    writes: { kind: 'source', state: 'live', automatic: false },
    capabilities: ['requests'],
    notices: [],
    createdAt: '2026-11-03T10:00:00Z',
    updatedAt: '2026-11-03T10:00:00Z',
  }
  const types = [
    {
      typeId: 'radarr',
      displayName: 'Radarr',
      capabilities: ['requests'],
      categories: ['movies'],
      minVersion: '5.0.0.0',
      needsCredential: true,
      credential: 'api_key',
      defaultBaseUrl: null,
    },
  ] satisfies ServiceType[]

  beforeEach(() => {
    api.GET.mockReset()
    api.PATCH.mockReset()
    api.POST.mockReset()
    api.GET.mockResolvedValue(ok(types))
  })

  it('names what a new URL does to the categories and saves only when confirmed', async () => {
    api.PATCH.mockImplementation((_path: string, init: { body: { confirm?: boolean } }) =>
      Promise.resolve(
        init.body.confirm
          ? ok({ service: { ...radarr, baseUrl: 'http://radarr.lan:7878' }, jobId: null })
          : {
              data: undefined,
              error: {
                code: 'services.confirm_required',
                effects: [{ kind: 'sourceSettingsRechecked', category: 'movies' }],
              },
              response: new Response(null, { status: 409 }),
            },
      ),
    )
    const onOpenChange = vi.fn()
    renderWithProviders(
      <ServiceFormDialog open onOpenChange={onOpenChange} service={radarr as never} />,
    )
    fireEvent.change(await screen.findByLabelText('URL'), {
      target: { value: 'http://radarr.lan:7878' },
    })
    fireEvent.change(screen.getByLabelText('API key'), { target: { value: 'k' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    expect(await screen.findByText(/Movies keeps its quality profile/)).toBeTruthy()
    expect(api.PATCH).toHaveBeenCalledTimes(1)
    fireEvent.click(screen.getByRole('button', { name: 'Save the new URL' }))
    await waitFor(() =>
      expect(api.PATCH).toHaveBeenLastCalledWith('/api/v1/services/{id}', {
        params: { path: { id: 3 } },
        body: expect.objectContaining({ baseUrl: 'http://radarr.lan:7878', confirm: true }),
      }),
    )
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false))
  })

  it('asks for the API key again when the URL points to another server', async () => {
    renderWithProviders(<ServiceFormDialog open onOpenChange={vi.fn()} service={radarr as never} />)
    fireEvent.change(await screen.findByLabelText('URL'), {
      target: { value: 'http://elsewhere:7878' },
    })
    expect(
      await screen.findByText(/points to another server: enter the API key again/),
    ).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() =>
      expect(screen.getByLabelText('API key').getAttribute('aria-invalid')).toBe('true'),
    )
    expect(screen.getByText(/never sends the stored one to a new server/)).toBeTruthy()
    expect(api.PATCH).not.toHaveBeenCalled()
  })

  it('keeps the stored key for another path on the same server', async () => {
    api.PATCH.mockResolvedValue(
      ok({ service: { ...radarr, baseUrl: 'http://radarr:7878/radarr' }, jobId: null }),
    )
    renderWithProviders(<ServiceFormDialog open onOpenChange={vi.fn()} service={radarr as never} />)
    fireEvent.change(await screen.findByLabelText('URL'), {
      target: { value: 'http://radarr:7878/radarr' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(api.PATCH).toHaveBeenCalledTimes(1))
    expect(api.PATCH.mock.calls[0]?.[1].body.apiKey).toBeUndefined()
  })

  it('asks to re-authenticate when the server wants it, then saves', async () => {
    api.PATCH.mockResolvedValueOnce(fail('auth.elevation_required', 403)).mockResolvedValueOnce(
      ok({ service: { ...radarr, baseUrl: 'http://radarr:7878/radarr' }, jobId: null }),
    )
    api.POST.mockResolvedValue(ok({ elevatedUntil: '2099-01-01T00:00:00Z' }))
    const onOpenChange = vi.fn()
    renderWithProviders(
      <ServiceFormDialog open onOpenChange={onOpenChange} service={radarr as never} />,
    )
    fireEvent.change(await screen.findByLabelText('URL'), {
      target: { value: 'http://radarr:7878/radarr' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    const elevation = await screen.findByRole('dialog', { name: "Confirm it's you" })
    fireEvent.change(within(elevation).getByLabelText('Admin password'), {
      target: { value: 'correct horse battery staple' },
    })
    fireEvent.click(within(elevation).getByRole('button', { name: 'Confirm' }))
    await waitFor(() => expect(api.PATCH).toHaveBeenCalledTimes(2))
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false))
  })
})

describe('Changing the address of a working service', () => {
  const radarr = {
    id: 3,
    adapterType: 'radarr',
    name: 'Radarr',
    baseUrl: 'http://radarr:7878',
    publicUrl: null,
    writes: { kind: 'source', state: 'live', automatic: false },
    detectedVersion: '6.4.4',
    capabilities: ['requests'],
    lastCheckAt: '2026-11-03T10:00:00Z',
    lastError: null,
    notices: [],
    createdAt: '2026-11-03T10:00:00Z',
    updatedAt: '2026-11-03T10:00:00Z',
  } as unknown as Service
  const types = [
    {
      typeId: 'radarr',
      displayName: 'Radarr',
      capabilities: ['requests'],
      categories: ['movies'],
      minVersion: '5.0.0.0',
      needsCredential: true,
      credential: 'api_key',
      defaultBaseUrl: null,
    },
  ] satisfies ServiceType[]
  const typo = 'http://radarr:7878/radar'
  const waiting = {
    ...radarr,
    candidate: { baseUrl: typo, credential: false, error: null, since: '2026-12-06T10:00:00Z' },
  }

  /** The API after saving: the check job finished and the service reads as `after`. */
  function serve(after: Service, outcome = after.candidate ? 'failed' : 'succeeded') {
    api.GET.mockImplementation((path: string) => {
      if (path === '/api/v1/service-types') return Promise.resolve(ok(types))
      if (path === '/api/v1/runs')
        return Promise.resolve(ok({ runs: [{ id: 41, state: 'succeeded', error: null }] }))
      if (path === '/api/v1/runs/{id}')
        return Promise.resolve(
          ok({
            id: 41,
            state: 'succeeded',
            report: { items: [{ outcome, detail: 'not applied: 404' }] },
          }),
        )
      if (path === '/api/v1/services/{id}') return Promise.resolve(ok(after))
      return Promise.resolve(ok([]))
    })
    api.PATCH.mockResolvedValue(ok({ service: waiting, jobId: 9 }))
  }

  async function saveTypo(onOpenChange = vi.fn()) {
    renderWithProviders(
      <ServiceFormDialog open onOpenChange={onOpenChange} service={radarr as never} />,
    )
    fireEvent.change(await screen.findByLabelText('URL'), { target: { value: typo } })
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    return onOpenChange
  }

  beforeEach(() => {
    api.GET.mockReset()
    api.PATCH.mockReset()
    api.DELETE.mockReset()
  })

  it('says a failed change was not applied and discards it', async () => {
    serve({ ...waiting, candidate: { ...waiting.candidate, error: 'not_found' } } as Service)
    api.DELETE.mockResolvedValue(ok({ ...radarr }))
    const onOpenChange = await saveTypo()
    expect(
      await screen.findByText('Not applied: Nothing answered at this URL. Check the URL base.'),
    ).toBeTruthy()
    expect(screen.getByText('The previous settings stay in use.')).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Done' })).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Discard change' }))
    await waitFor(() =>
      expect(api.DELETE).toHaveBeenCalledWith('/api/v1/services/{id}/candidate', {
        params: { path: { id: 3 } },
      }),
    )
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false))
  })

  it('goes back to the form with the change kept for editing', async () => {
    serve({ ...waiting, candidate: { ...waiting.candidate, error: 'not_found' } } as Service)
    await saveTypo()
    fireEvent.click(await screen.findByRole('button', { name: 'Edit' }))
    const url = (await screen.findByLabelText('URL')) as HTMLInputElement
    expect(url.value).toBe(typo)
    expect(api.DELETE).not.toHaveBeenCalled()
  })

  it('reports a change that passed its check as applied', async () => {
    serve({ ...radarr, baseUrl: typo, candidate: null } as Service)
    await saveTypo()
    expect(await screen.findByText('Change applied. Connected to Radarr 6.4.4.')).toBeTruthy()
    expect(screen.getByRole('button', { name: 'Done' })).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Discard change' })).toBeNull()
  })

  it('does not claim a change dropped meanwhile was applied', async () => {
    serve({ ...radarr, candidate: null } as Service, 'skipped')
    await saveTypo()
    expect(await screen.findByText(/discarded before its check finished/)).toBeTruthy()
    expect(screen.queryByText(/Change applied/)).toBeNull()
  })

  it('edits on a change that waits for its check', async () => {
    serve(radarr)
    renderWithProviders(
      <ServiceFormDialog
        open
        onOpenChange={vi.fn()}
        service={{ ...waiting, candidate: { ...waiting.candidate, error: 'not_found' } } as never}
      />,
    )
    const url = (await screen.findByLabelText('URL')) as HTMLInputElement
    expect(url.value).toBe(typo)
  })
})

describe('Adding Navidrome', () => {
  beforeEach(() => {
    api.GET.mockReset()
    api.POST.mockReset()
    api.GET.mockResolvedValue(ok(TYPES))
    api.POST.mockResolvedValue(
      ok({
        service: {
          id: 5,
          adapterType: 'navidrome',
          name: 'Navidrome',
          baseUrl: 'http://navidrome:4533',
          publicUrl: 'https://music.example.com',
          writes: { kind: 'accounts', state: 'planOnly', automatic: false },
          capabilities: ['libraries'],
          notices: [],
          createdAt: '2026-11-03T10:00:00Z',
          updatedAt: '2026-11-03T10:00:00Z',
        },
        jobId: null,
      }),
    )
  })

  it('takes the admin login instead of an API key', async () => {
    renderWithProviders(<ServiceFormDialog open onOpenChange={() => {}} />)
    const username = await screen.findByLabelText('Admin username')
    expect(screen.queryByLabelText(/API key/)).toBeNull()
    fireEvent.change(screen.getByLabelText('Name'), { target: { value: 'Navidrome' } })
    fireEvent.change(screen.getByLabelText('URL'), { target: { value: 'http://navidrome:4533' } })
    fireEvent.change(screen.getByLabelText('Public URL (optional)'), {
      target: { value: 'https://music.example.com' },
    })

    // Both halves of the login are needed.
    fireEvent.click(screen.getByRole('button', { name: 'Add and check' }))
    await waitFor(() => expect(username.getAttribute('aria-invalid')).toBe('true'))
    expect(api.POST).not.toHaveBeenCalled()

    fireEvent.change(username, { target: { value: 'starr' } })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: ' secret ' } })
    fireEvent.click(screen.getByRole('button', { name: 'Add and check' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/services', {
        body: {
          adapterType: 'navidrome',
          name: 'Navidrome',
          baseUrl: 'http://navidrome:4533',
          username: 'starr',
          password: ' secret ',
          publicUrl: 'https://music.example.com',
        },
      }),
    )
  })
})

describe('Adding a service', () => {
  const sonarr = {
    typeId: 'sonarr',
    displayName: 'Sonarr',
    capabilities: ['requests'],
    categories: ['series'],
    minVersion: '4.0.0.0',
    needsCredential: true,
    credential: 'api_key',
    defaultBaseUrl: null,
  } satisfies ServiceType

  beforeEach(() => {
    api.GET.mockReset()
    api.POST.mockReset()
    api.GET.mockResolvedValue(ok([sonarr, ...TYPES]))
  })

  it('prefills name and example address per type and reports all missing fields at once', async () => {
    renderWithProviders(<ServiceFormDialog open onOpenChange={() => {}} />)
    const name = (await screen.findByLabelText('Name')) as HTMLInputElement
    expect(name.value).toBe('Sonarr')
    expect(screen.getByLabelText('URL').getAttribute('placeholder')).toBe('http://sonarr:8989')
    fireEvent.change(screen.getByLabelText('Service'), { target: { value: 'navidrome' } })
    expect(name.value).toBe('Navidrome')
    expect(screen.getByLabelText('URL').getAttribute('placeholder')).toBe('http://navidrome:4533')

    fireEvent.click(screen.getByRole('button', { name: 'Add and check' }))
    // URL, username and password together, not one after the other.
    await waitFor(() => expect(screen.getAllByText('This field is required.')).toHaveLength(2))
    expect(screen.getByLabelText('URL').getAttribute('aria-invalid')).toBe('true')
    expect(api.POST).not.toHaveBeenCalled()
  })
})

describe('Adding Deezer', () => {
  const deezer = {
    typeId: 'deezer',
    displayName: 'Deezer',
    capabilities: ['metadata'],
    categories: ['music'],
    minVersion: '1.0.0.0',
    needsCredential: false,
    credential: 'none',
    defaultBaseUrl: 'https://api.deezer.com',
    termsUrl: 'https://developers.deezer.com/termsofuse',
  } satisfies ServiceType

  beforeEach(() => {
    api.GET.mockReset()
    api.POST.mockReset()
    api.GET.mockResolvedValue(ok([deezer]))
    api.POST.mockResolvedValue(
      ok({
        service: {
          id: 6,
          adapterType: 'deezer',
          name: 'Deezer',
          baseUrl: 'https://api.deezer.com',
          publicUrl: null,
          writes: { kind: 'none', automatic: false },
          capabilities: ['metadata'],
          notices: [],
          createdAt: '2026-12-12T10:00:00Z',
          updatedAt: '2026-12-12T10:00:00Z',
        },
        jobId: null,
      }),
    )
  })

  it('sums up and links its terms and adds it only once they are accepted', async () => {
    renderWithProviders(<ServiceFormDialog open onOpenChange={() => {}} />)
    const accept = await screen.findByRole('checkbox', { name: /accept Deezer's terms/ })
    expect(screen.queryByLabelText(/API key/)).toBeNull()
    expect(screen.getByText(/private, non-commercial use only/)).toBeTruthy()
    expect(
      screen.getByRole('link', { name: "Read Deezer's terms of use" }).getAttribute('href'),
    ).toBe('https://developers.deezer.com/termsofuse')

    fireEvent.click(screen.getByRole('button', { name: 'Add and check' }))
    await screen.findByText("Accept Deezer's terms to add it.")
    expect(accept.getAttribute('aria-invalid')).toBe('true')
    expect(api.POST).not.toHaveBeenCalled()

    fireEvent.click(accept)
    fireEvent.click(screen.getByRole('button', { name: 'Add and check' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/services', {
        body: {
          adapterType: 'deezer',
          name: 'Deezer',
          baseUrl: 'https://api.deezer.com',
          termsAccepted: true,
        },
      }),
    )
  })
  it('can remove the service it just added, by the id the server gave it', async () => {
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(ok(path === '/api/v1/categories' ? [] : [deezer])),
    )
    api.DELETE.mockReset()
    api.DELETE.mockResolvedValue(ok(undefined, 204))
    const onOpenChange = vi.fn()
    renderWithProviders(<ServiceFormDialog open onOpenChange={onOpenChange} />)
    expect(screen.queryByRole('button', { name: 'Remove service' })).toBeNull()
    fireEvent.click(await screen.findByRole('checkbox', { name: /accept Deezer's terms/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Add and check' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Remove service' }))
    const confirm = await screen.findByRole('alertdialog', { name: 'Remove Deezer?' })
    fireEvent.click(within(confirm).getByRole('button', { name: 'Remove' }))
    await waitFor(() =>
      expect(api.DELETE).toHaveBeenCalledWith('/api/v1/services/{id}', {
        params: { path: { id: 6 } },
      }),
    )
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false))
  })
})

describe('Removing a service in use', () => {
  it('lists what it takes away and asks for the name', async () => {
    api.GET.mockResolvedValue(
      ok([
        {
          category: 'movies',
          catalogs: [],
          source: { id: 1, serviceId: 3, serviceName: 'Radarr' },
          consumers: [],
        },
      ]),
    )
    renderWithProviders(
      <DeleteServiceDialog
        service={{ id: 3, name: 'Radarr' } as Service}
        onOpenChange={() => {}}
      />,
    )
    expect(await screen.findByText(/Movies: the source requests go to/)).toBeTruthy()
    const remove = screen.getByRole('button', { name: 'Remove' })
    expect(remove).toHaveProperty('disabled', true)
    fireEvent.change(screen.getByLabelText(/Type Radarr/), { target: { value: 'Radarr' } })
    expect(remove).toHaveProperty('disabled', false)
  })

  it('says music needs MusicBrainz, even where it is no catalog of music', async () => {
    api.GET.mockResolvedValue(
      ok([
        {
          category: 'music',
          catalogs: [{ id: 2, serviceId: 9, serviceName: 'Deezer' }],
          source: null,
          consumers: [],
        },
      ]),
    )
    renderWithProviders(
      <DeleteServiceDialog
        service={{ id: 4, name: 'MusicBrainz', adapterType: 'musicbrainz' } as Service}
        onOpenChange={() => {}}
      />,
    )
    expect(
      await screen.findByText(/Music isn't ready until you add MusicBrainz again/),
    ).toBeTruthy()
    expect(screen.getByRole('button', { name: 'Remove' })).toHaveProperty('disabled', true)
  })

  it('says nothing of music for MusicBrainz while music has no catalog', async () => {
    api.GET.mockResolvedValue(
      ok([{ category: 'music', catalogs: [], source: null, consumers: [] }]),
    )
    renderWithProviders(
      <DeleteServiceDialog
        service={{ id: 4, name: 'MusicBrainz', adapterType: 'musicbrainz' } as Service}
        onOpenChange={() => {}}
      />,
    )
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Remove' })).toHaveProperty('disabled', false),
    )
    expect(screen.queryByText(/until you add MusicBrainz again/)).toBeNull()
  })
})

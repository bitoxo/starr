import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { Service, ServiceType } from '@/api/services'
import { fail, ok, renderWithProviders } from '@/test/render'

import { DeleteServiceDialog, ServiceFormDialog } from './ServiceDialogs'

const api = vi.hoisted(() => ({
  GET: vi.fn(),
  POST: vi.fn(),
  PATCH: vi.fn(),
  PUT: vi.fn(),
  DELETE: vi.fn(),
}))
vi.mock('@/api/client', () => ({ api }))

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

describe('Removing a service with open requests', () => {
  type Open = { category: string; requests: number; waiting: number; underWay: number }

  const heldTitle = { year: null, season: null, album: null, redacted: false }

  function serve(
    open: Open[] | 'fails',
    musicSource: string | null,
    stops: { stopTotal: number; stops: object[] } = { stopTotal: 0, stops: [] },
  ) {
    api.GET.mockImplementation((path: string) => {
      if (path === '/api/v1/services/{id}/removal') {
        return Promise.resolve(open === 'fails' ? fail('internal', 500) : ok({ open, ...stops }))
      }
      return Promise.resolve(
        ok([
          {
            category: 'music',
            catalogs: [],
            source: musicSource && {
              id: 1,
              serviceId: musicSource === 'wishlist' ? 99 : 3,
              serviceName: musicSource,
              adapterType: musicSource,
            },
            consumers: [],
          },
        ]),
      )
    })
  }

  const removing = (name: string) => {
    const onOpenChange = vi.fn()
    renderWithProviders(
      <DeleteServiceDialog service={{ id: 3, name } as Service} onOpenChange={onOpenChange} />,
    )
    return onOpenChange
  }
  const remove = () => screen.getByRole('button', { name: 'Remove' })

  it('leads to the open albums first and asks for the name, though Lidarr is no source any more', async () => {
    serve([{ category: 'music', requests: 3, waiting: 2, underWay: 1 }], 'wishlist')
    const onOpenChange = removing('Lidarr')
    expect(await screen.findByText(/Music: 3 requests are still open at Lidarr/)).toBeTruthy()
    expect(screen.getByText(/For 1 of them, something is loading there/)).toBeTruthy()
    expect(screen.getByText(/open requests fail. The members who made them see that/)).toBeTruthy()
    expect(remove()).toHaveProperty('disabled', true)
    fireEvent.change(screen.getByLabelText(/Type Lidarr/), { target: { value: 'Lidarr' } })
    expect(remove()).toHaveProperty('disabled', false)

    const link = await screen.findByRole('link', { name: 'Go to the open albums' })
    expect(link.getAttribute('href')).toBe('/admin/media/categories/music#open-albums')
    fireEvent.click(link)
    expect(onOpenChange).toHaveBeenCalledWith(false)
  })

  it('says to choose Starr before while Lidarr is still the source', async () => {
    serve([{ category: 'music', requests: 1, waiting: 1, underWay: 0 }], 'lidarr')
    removing('Lidarr')
    expect(
      await screen.findByText(/choose “Starr” as the source, then move the open albums/),
    ).toBeTruthy()
    // Its block “Open albums” could still offer the way back to Lidarr.
    expect(
      screen.getByRole('link', { name: 'Go to the Music category' }).getAttribute('href'),
    ).toBe('/admin/media/categories/music')
    expect(screen.queryByText(/wait until it is done/)).toBeNull()
  })

  it('only says to wait when nothing can move', async () => {
    serve([{ category: 'music', requests: 1, waiting: 0, underWay: 1 }], 'wishlist')
    removing('Lidarr')
    expect(await screen.findByText(/wait until it is done/)).toBeTruthy()
    expect(screen.queryByRole('link')).toBeNull()
  })

  it('says for other sources that failed requests can be submitted again', async () => {
    serve([{ category: 'adult', requests: 2, waiting: 2, underWay: 0 }], null)
    removing('Whisparr')
    expect(await screen.findByText(/Private: 2 requests are still open at Whisparr/)).toBeTruthy()
    expect(screen.getByText(/submit failed requests again/)).toBeTruthy()
    expect(screen.queryByText(/take over/)).toBeNull()
    expect(remove()).toHaveProperty('disabled', true)
  })

  it('names what Starr has not switched off there yet, never a private title', async () => {
    serve([], null, {
      stopTotal: 3,
      stops: [
        { ...heldTitle, title: 'Dark', season: 2 },
        { ...heldTitle, title: '', redacted: true },
      ],
    })
    removing('Sonarr')
    expect(await screen.findByText(/3 titles are no longer wanted/)).toBeTruthy()
    expect(screen.getAllByRole('listitem').map((li) => li.textContent)).toEqual([
      'Dark S02',
      'A title in a private category',
      '+ 1 more',
    ])
    expect(screen.getByText(/it keeps looking for them/)).toBeTruthy()
    expect(screen.queryByText('Open requests')).toBeNull()
    expect(remove()).toHaveProperty('disabled', true)
  })

  it('asks for the name when it cannot tell what is open', async () => {
    serve('fails', null)
    removing('Radarr')
    expect(await screen.findByText(/could not check whether requests are still open/)).toBeTruthy()
    expect(remove()).toHaveProperty('disabled', true)
  })

  it('needs no name without open requests and without a role', async () => {
    serve([], null)
    removing('Radarr')
    await waitFor(() => expect(remove().getAttribute('aria-busy')).toBeNull())
    expect(remove()).toHaveProperty('disabled', false)
    expect(screen.queryByText('Open requests')).toBeNull()
    expect(screen.queryByText('Not switched off yet')).toBeNull()
  })
})

describe('Scans on a music server', () => {
  const navidrome = {
    id: 7,
    adapterType: 'navidrome',
    name: 'Navidrome',
    baseUrl: 'http://navidrome:4533',
    publicUrl: null,
    writes: { kind: 'accounts', state: 'plan_only', automatic: false },
    capabilities: ['libraries', 'scan'],
    notices: [],
    createdAt: '2026-11-03T10:00:00Z',
    updatedAt: '2026-11-03T10:00:00Z',
  }
  let scans: object | null

  beforeEach(() => {
    api.GET.mockReset()
    api.PUT.mockReset()
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(
        ok(
          path === '/api/v1/categories'
            ? [{ category: 'music', catalogs: [], consumers: [{ serviceId: 7, scans }] }]
            : [{ typeId: 'navidrome', displayName: 'Navidrome', capabilities: [], categories: [] }],
        ),
      ),
    )
  })
  const open = () =>
    renderWithProviders(
      <ServiceFormDialog open onOpenChange={vi.fn()} service={navidrome as never} />,
    )

  it('are switched off at once', async () => {
    scans = { on: true, paused: false, stage: 'idle' }
    api.PUT.mockImplementation(() => {
      scans = { ...scans, on: false }
      return Promise.resolve(ok(undefined))
    })
    open()
    const toggle = await screen.findByRole('switch', { name: 'Scan for new albums' })
    expect(toggle.getAttribute('aria-checked')).toBe('true')
    fireEvent.click(toggle)
    await waitFor(() => expect(toggle.getAttribute('aria-checked')).toBe('false'))
    expect(api.PUT).toHaveBeenCalledWith('/api/v1/services/{id}/library-scans', {
      params: { path: { id: 7 } },
      body: { on: false },
    })
  })

  it('are only offered where Starr has the server scan', async () => {
    scans = null
    open()
    await screen.findByLabelText('URL')
    expect(screen.queryByRole('switch')).toBeNull()
  })
})

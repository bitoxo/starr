import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { HeldAcquisitions, Service, ServiceType } from '@/api/services'
import { docsLinks } from '@/test/docs'
import { fail, ok, renderWithProviders } from '@/test/render'
import { setWidth } from '@/test/width'

import ServicesPage from './ServicesPage'

const api = vi.hoisted(() => ({ GET: vi.fn(), PUT: vi.fn(), POST: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))
const toast = vi.hoisted(() => Object.assign(vi.fn(), { error: vi.fn() }))
vi.mock('sonner', () => ({ toast }))

const SONARR: Service = {
  id: 2,
  adapterType: 'sonarr',
  name: 'Sonarr',
  baseUrl: 'http://sonarr:8989',
  publicUrl: null,
  detectedVersion: '4.0.20',
  capabilities: ['requests'],
  lastCheckAt: new Date().toISOString(),
  lastError: null,
  notices: [],
  writes: {
    kind: 'source',
    state: 'paused',
    pausedAt: '2026-11-02T09:00:00Z',
    pausedBy: 'root',
    automatic: false,
  },
  createdAt: '2026-11-01T10:00:00Z',
  updatedAt: '2026-11-02T09:00:00Z',
}

const LIVE: Service['writes'] = { kind: 'source', state: 'live', automatic: false }

const TYPES = [
  {
    typeId: 'sonarr',
    displayName: 'Sonarr',
    capabilities: ['requests'],
    categories: ['series'],
  },
] as unknown as ServiceType[]

function serve(held: HeldAcquisitions) {
  api.GET.mockImplementation((path: string) => {
    if (path === '/api/v1/services') return Promise.resolve(ok([SONARR]))
    if (path === '/api/v1/service-types') return Promise.resolve(ok(TYPES))
    if (path === '/api/v1/services/{id}/held') return Promise.resolve(ok(held))
    return Promise.resolve(ok([]))
  })
}

const resumeSwitch = () => screen.findByRole('switch', { name: 'Writes to Sonarr' })

describe('Services: resuming writes', () => {
  beforeEach(() => {
    api.GET.mockReset()
    api.PUT.mockReset()
    toast.error.mockReset()
    api.PUT.mockResolvedValue(ok({ ...SONARR, writes: LIVE }))
  })

  it('resumes at once when nothing is held', async () => {
    serve({ total: 0, preview: [], stopTotal: 0, stops: [] })
    renderWithProviders(<ServicesPage />)
    fireEvent.click(await resumeSwitch())
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/services/{id}/writes-paused', {
        params: { path: { id: 2 } },
        body: { paused: false },
      }),
    )
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('names what goes out and resumes only after confirming', async () => {
    serve({
      total: 7,
      preview: [
        { title: 'Severance', year: 2022, season: 3, redacted: false },
        { title: 'Dark', year: 2017, season: 1, redacted: false },
        { title: 'Andor', year: 2022, season: 2, redacted: false },
        { title: 'Shogun', year: 2024, season: 1, redacted: false },
        { title: 'Slow Horses', year: 2022, season: 5, redacted: false },
      ],
      stopTotal: 0,
      stops: [],
    })
    renderWithProviders(<ServicesPage />)
    fireEvent.click(await resumeSwitch())
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('7 approved titles will go to Sonarr now:')).toBeTruthy()
    expect(within(dialog).getByText('Severance S03')).toBeTruthy()
    expect(within(dialog).getByText('Slow Horses S05')).toBeTruthy()
    expect(within(dialog).getByText('+ 2 more')).toBeTruthy()
    expect(
      within(dialog)
        .getAllByRole('button')
        .map((b) => b.textContent),
    ).toEqual(expect.arrayContaining(['Cancel', 'Resume and send']))
    expect(api.PUT).not.toHaveBeenCalled()

    fireEvent.click(within(dialog).getByRole('button', { name: 'Resume and send' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/services/{id}/writes-paused', {
        params: { path: { id: 2 } },
        body: { paused: false },
      }),
    )
  })

  it('lists held stops as "stop monitoring" lines', async () => {
    serve({
      total: 0,
      preview: [],
      stopTotal: 1,
      stops: [{ title: 'Dark', year: 2017, season: 2, redacted: false }],
    })
    renderWithProviders(<ServicesPage />)
    fireEvent.click(await resumeSwitch())
    const dialog = await screen.findByRole('dialog')
    expect(
      within(dialog).getByText('Starr only turns off monitoring it switched on in Sonarr.'),
    ).toBeTruthy()
    expect(within(dialog).getByText('Stop monitoring')).toBeTruthy()
    expect(within(dialog).getByText('Dark S02')).toBeTruthy()
    expect(api.PUT).not.toHaveBeenCalled()
  })

  it('cancelling keeps the writes paused', async () => {
    serve({
      total: 1,
      preview: [{ title: 'The Matrix', year: 1999, season: null, redacted: false }],
      stopTotal: 0,
      stops: [],
    })
    renderWithProviders(<ServicesPage />)
    fireEvent.click(await resumeSwitch())
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('1 approved title will go to Sonarr now:')).toBeTruthy()
    expect(within(dialog).getByText('The Matrix')).toBeTruthy()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(api.PUT).not.toHaveBeenCalled()
  })

  it('stays paused and says so when the held titles cannot be read', async () => {
    serve({ total: 0, preview: [], stopTotal: 0, stops: [] })
    const served = api.GET.getMockImplementation() as (path: string) => Promise<unknown>
    api.GET.mockImplementation((path: string) =>
      path === '/api/v1/services/{id}/held' ? Promise.resolve(fail('internal', 500)) : served(path),
    )
    renderWithProviders(<ServicesPage />)
    const toggle = await resumeSwitch()
    fireEvent.click(toggle)
    await waitFor(() => expect(toast.error).toHaveBeenCalled())
    expect(api.PUT).not.toHaveBeenCalled()
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(toggle.getAttribute('aria-checked')).toBe('false')
  })
})

describe('Services: a change that was not applied', () => {
  const failed: Service = {
    ...SONARR,
    writes: LIVE,
    candidate: {
      baseUrl: 'http://sonarr.lan:8989',
      credential: true,
      error: 'transient',
      since: '2026-12-06T10:00:00Z',
    },
  }

  beforeEach(() => {
    api.GET.mockReset()
    api.DELETE.mockReset()
    toast.mockReset()
  })

  it('shows on the row with the reason and is discarded from there', async () => {
    api.GET.mockImplementation((path: string) => {
      if (path === '/api/v1/services') return Promise.resolve(ok([failed]))
      if (path === '/api/v1/service-types') return Promise.resolve(ok(TYPES))
      return Promise.resolve(ok([]))
    })
    api.DELETE.mockResolvedValue(ok({ ...failed, candidate: null }))
    renderWithProviders(<ServicesPage />)
    expect(await screen.findByText('Change not applied')).toBeTruthy()
    expect(screen.getByText('New URL: http://sonarr.lan:8989')).toBeTruthy()
    expect(screen.getByText(/Starr could not reach the service/)).toBeTruthy()
    // The working connection still shows as connected.
    expect(screen.getByText('Connected')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Discard the change to Sonarr' }))
    await waitFor(() =>
      expect(api.DELETE).toHaveBeenCalledWith('/api/v1/services/{id}/candidate', {
        params: { path: { id: 2 } },
      }),
    )
    await waitFor(() =>
      expect(toast).toHaveBeenCalledWith(
        'Change to Sonarr discarded. The previous settings stay in use.',
      ),
    )
    // Focus does not fall to the page: it moves to the row's name.
    expect(document.activeElement?.textContent).toBe('Sonarr')
  })

  it('shows a change still being checked and lets it be discarded', async () => {
    api.GET.mockImplementation((path: string) => {
      if (path === '/api/v1/services')
        return Promise.resolve(ok([{ ...failed, candidate: { ...failed.candidate, error: null } }]))
      if (path === '/api/v1/service-types') return Promise.resolve(ok(TYPES))
      return Promise.resolve(ok([]))
    })
    renderWithProviders(<ServicesPage />)
    expect(await screen.findByText('Checking a change…')).toBeTruthy()
    expect(screen.queryByText('Change not applied')).toBeNull()
    expect(screen.getByRole('button', { name: 'Discard the change to Sonarr' })).toBeTruthy()
  })
})

describe('Services: one writes model', () => {
  it('shows every kind of service in the same words, without a probe mode', async () => {
    const jellyfin: Service = {
      ...SONARR,
      id: 3,
      adapterType: 'jellyfin',
      name: 'Jellyfin',
      capabilities: ['accounts'],
      writes: { kind: 'accounts', state: 'planOnly', automatic: false },
    }
    const tmdb: Service = {
      ...SONARR,
      id: 4,
      adapterType: 'tmdb',
      name: 'TMDB',
      capabilities: ['metadata'],
      writes: { kind: 'none', automatic: false },
    }
    const sonarr: Service = {
      ...SONARR,
      writes: { ...SONARR.writes, waiting: { count: 7, reason: 'held' } },
    }
    api.GET.mockImplementation((path: string) => {
      if (path === '/api/v1/services') return Promise.resolve(ok([sonarr, jellyfin, tmdb]))
      if (path === '/api/v1/service-types') return Promise.resolve(ok(TYPES))
      return Promise.resolve(ok([]))
    })
    renderWithProviders(<ServicesPage />)
    expect(await screen.findByText('Paused')).toBeTruthy()
    expect(screen.getByRole('link', { name: /Waits for you \(7\)/ })).toBeTruthy()
    expect(screen.getByText('Plan only')).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Open the plan for Jellyfin' })).toBeTruthy()
    expect(screen.getByText('Read only')).toBeTruthy()
    expect(screen.queryByText('Probe only')).toBeNull()
  })
})

describe('Services: Audiobookshelf', () => {
  it('names a key that cannot see everything and an update with access fixes', async () => {
    const abs: Service = {
      ...SONARR,
      id: 5,
      adapterType: 'audiobookshelf',
      name: 'Audiobookshelf',
      detectedVersion: '2.37.2.0',
      capabilities: [],
      lastError: 'key_rights_missing',
      notices: ['audiobookshelf_access_fixes'],
      writes: { kind: 'none' } as unknown as Service['writes'],
    }
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(ok(path === '/api/v1/services' ? [abs] : [])),
    )
    renderWithProviders(<ServicesPage />)
    expect(await screen.findByText(/cannot see everything/)).toBeTruthy()
    expect(
      screen.getByText('Update to 2.38.0 or newer: it fixes access-control bugs.'),
    ).toBeTruthy()
    // The listing still works, only incomplete: attention, not failure.
    expect(screen.getByText('Needs attention')).toBeTruthy()
    expect(docsLinks()).toEqual(['/services/#audiobookshelf'])
  })
})

describe('Services: removing from the edit dialog', () => {
  beforeEach(() => {
    api.GET.mockReset()
    api.DELETE.mockReset()
    toast.mockReset()
    api.GET.mockImplementation((path: string) => {
      if (path === '/api/v1/services') return Promise.resolve(ok([{ ...SONARR, writes: LIVE }]))
      if (path === '/api/v1/service-types') return Promise.resolve(ok(TYPES))
      if (path === '/api/v1/services/{id}/removal') {
        return Promise.resolve(ok({ open: [], stopTotal: 0, stops: [] }))
      }
      return Promise.resolve(ok([]))
    })
  })

  it('offers Remove in the dialog, confirms, and closes both dialogs once removed', async () => {
    api.DELETE.mockResolvedValue(ok(undefined, 204))
    renderWithProviders(<ServicesPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Edit: Sonarr' }))
    const edit = await screen.findByRole('dialog', { name: 'Edit Sonarr' })
    fireEvent.click(within(edit).getByRole('button', { name: 'Remove service' }))
    const confirm = await screen.findByRole('alertdialog', { name: 'Remove Sonarr?' })
    const remove = within(confirm).getByRole('button', { name: 'Remove' })
    // It works once Starr knows what is open there.
    await waitFor(() => expect(remove.getAttribute('aria-busy')).not.toBe('true'))
    fireEvent.click(remove)
    await waitFor(() =>
      expect(api.DELETE).toHaveBeenCalledWith('/api/v1/services/{id}', {
        params: { path: { id: 2 } },
      }),
    )
    await waitFor(() => expect(toast).toHaveBeenCalledWith('Sonarr removed.'))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('keeps both dialogs open and says why when the removal fails', async () => {
    api.DELETE.mockResolvedValue(fail('services.not_found', 404))
    renderWithProviders(<ServicesPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Edit: Sonarr' }))
    const edit = await screen.findByRole('dialog', { name: 'Edit Sonarr' })
    fireEvent.click(within(edit).getByRole('button', { name: 'Remove service' }))
    const confirm = await screen.findByRole('alertdialog', { name: 'Remove Sonarr?' })
    const remove = within(confirm).getByRole('button', { name: 'Remove' })
    // It works once Starr knows what is open there.
    await waitFor(() => expect(remove.getAttribute('aria-busy')).not.toBe('true'))
    fireEvent.click(remove)
    await waitFor(() => expect(within(confirm).getByRole('alert')).toBeTruthy())
    // Still open underneath (hidden from the accessibility tree while the confirmation is up).
    expect(screen.getByText('Edit Sonarr')).toBeTruthy()
    expect(toast).not.toHaveBeenCalled()
  })

  it('cancelling the confirmation keeps the edit dialog open', async () => {
    renderWithProviders(<ServicesPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Edit: Sonarr' }))
    const edit = await screen.findByRole('dialog', { name: 'Edit Sonarr' })
    fireEvent.click(within(edit).getByRole('button', { name: 'Remove service' }))
    const confirm = await screen.findByRole('alertdialog', { name: 'Remove Sonarr?' })
    fireEvent.click(within(confirm).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(screen.getByRole('dialog', { name: 'Edit Sonarr' })).toBeTruthy()
    expect(api.DELETE).not.toHaveBeenCalled()
  })

  it('has no Remove while adding a service', async () => {
    renderWithProviders(<ServicesPage />)
    await screen.findByRole('button', { name: 'Edit: Sonarr' })
    fireEvent.click(screen.getByRole('button', { name: 'Add service' }))
    await screen.findByRole('dialog')
    expect(screen.queryByRole('button', { name: 'Remove service' })).toBeNull()
  })
})

describe('Services: what is known about each', () => {
  const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString()
  const show = async (facts: Partial<Service>) => {
    api.GET.mockReset()
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(ok(path === '/api/v1/services' ? [{ ...SONARR, ...facts }] : [])),
    )
    renderWithProviders(<ServicesPage />)
    await screen.findByRole('button', { name: 'Sonarr' })
  }

  it('says connected with the time of the check', async () => {
    await show({ lastCheckAt: ago(5) })
    expect(screen.getByText('Connected')).toBeTruthy()
    expect(screen.getByText('Checked 5 minutes ago')).toBeTruthy()
    expect(screen.queryByText(/^Since/)).toBeNull()
    expect(docsLinks()).toEqual([])
  })

  it('says since when a service is not reachable, and why', async () => {
    await show({ lastCheckAt: ago(2), lastError: 'transient', failingSince: ago(125) })
    expect(screen.getByText('Not reachable')).toBeTruthy()
    expect(screen.getByText(/^Since /)).toBeTruthy()
    expect(screen.getByText(/could not reach the service/)).toBeTruthy()
    expect(screen.getByText('Checked 2 minutes ago')).toBeTruthy()
  })

  it('leads to help once, however many services have the same trouble', async () => {
    const lastErrors = [
      'transient',
      'credentials_invalid',
      'version_unsupported',
      'throttled',
      'key_not_admin',
    ]
    api.GET.mockReset()
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(
        ok(
          path === '/api/v1/services'
            ? lastErrors.map((lastError, i) => ({ ...SONARR, id: i + 1, lastError }))
            : [],
        ),
      ),
    )
    renderWithProviders(<ServicesPage />)
    await screen.findAllByRole('button', { name: 'Sonarr' })
    expect(docsLinks()).toEqual([
      '/troubleshooting/#connecting-services',
      '/services/#older-versions',
      '/services/#audiobookshelf',
    ])
  })

  it.each([null, 'transient'])(
    'claims nothing when the last check is old (error: %s)',
    async (lastError) => {
      await show({ lastCheckAt: '2026-11-10T09:00:00Z', lastError })
      expect(screen.getByText('Not checked')).toBeTruthy()
      expect(screen.getByText(/^Since Nov 10, 2026/)).toBeTruthy()
      expect(screen.getByText(/worker is busy or not running/)).toBeTruthy()
      expect(screen.queryByText('Connected')).toBeNull()
      expect(screen.queryByText('Not reachable')).toBeNull()
      expect(docsLinks()).toEqual([])
    },
  )

  it('stops saying connected on a page that stays open while nothing is checked', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    try {
      await show({ lastCheckAt: ago(59) })
      expect(screen.getByText('Connected')).toBeTruthy()
      await act(() => vi.advanceTimersByTimeAsync(2 * 60_000))
      expect(screen.getByText('Not checked')).toBeTruthy()
    } finally {
      vi.useRealTimers()
    }
  })
})

it('keeps what the library check says while the connection is checked', async () => {
  const server = { ...SONARR, id: 7, adapterType: 'navidrome', name: 'Navidrome' }
  const consumer = { id: 1, serviceId: 7, serviceName: 'Navidrome', libraries: [] }
  api.GET.mockImplementation((path: string) => {
    if (path === '/api/v1/services') return Promise.resolve(ok([server]))
    if (path === '/api/v1/admin/attention')
      return Promise.resolve(ok({ wishlist: true, items: [] }))
    if (path === '/api/v1/categories') {
      return Promise.resolve(ok([{ category: 'music', consumers: [consumer] }]))
    }
    if (path === '/api/v1/runs') {
      const failed = { id: 1, state: 'failed', finishedAt: '2026-11-05T12:00:00Z' }
      return Promise.resolve(ok({ runs: [failed, { id: 2, state: 'running' }] }))
    }
    if (path === '/api/v1/runs/{id}') return Promise.resolve(ok({ report: { items: [] } }))
    return Promise.resolve(ok([]))
  })
  let job = 0
  api.POST.mockImplementation(() => Promise.resolve(ok({ jobId: ++job })))
  renderWithProviders(<ServicesPage />)
  fireEvent.click(await screen.findByRole('button', { name: 'Check library: Navidrome' }))
  const said = "Navidrome couldn't be read completely."
  expect(await screen.findByText(said)).toBeTruthy()
  fireEvent.click(screen.getByRole('button', { name: /^Check now.*Navidrome/ }))
  await waitFor(() => expect(api.POST).toHaveBeenCalledTimes(2))
  expect(await screen.findByText('Checking')).toBeTruthy()
  expect(screen.getByText(said)).toBeTruthy()
})

describe('Services: the table on narrow windows', () => {
  const headers = () => screen.getAllByRole('columnheader').map((h) => h.textContent)
  const nameCell = () => screen.getByRole('button', { name: 'Sonarr' }).closest('td')?.textContent

  beforeEach(() => {
    api.GET.mockReset()
    serve({ total: 0, preview: [], stopTotal: 0, stops: [] })
  })

  it.each([768, 1024, 1280, 1359])(
    'has address and version below the name at %i px',
    async (width) => {
      setWidth(width)
      renderWithProviders(<ServicesPage />)
      await resumeSwitch()
      expect(headers()).toEqual(['Name', 'Status', 'Writes', 'Actions'])
      expect(nameCell()).toBe('SonarrSonarr · 4.0.20http://sonarr:8989')
    },
  )

  it.each([390, 1360, 1440])('has them in columns of their own at %i px', async (width) => {
    setWidth(width)
    renderWithProviders(<ServicesPage />)
    await resumeSwitch()
    expect(headers()).toEqual(['Name', 'URL', 'Version', 'Status', 'Writes', 'Actions'])
    expect(nameCell()).toBe('SonarrSonarr')
  })
})

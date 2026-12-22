import { fireEvent, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { Service } from '@/api/services'
import type { ServiceWrites } from '@/lib/writes'
import { ok, renderWithProviders } from '@/test/render'

import { WritesControl } from './WritesControl'

const api = vi.hoisted(() => ({ GET: vi.fn(), PUT: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))
const toast = vi.hoisted(() => Object.assign(vi.fn(), { error: vi.fn() }))
vi.mock('sonner', () => ({ toast }))

const NONE: ServiceWrites = {
  kind: 'none',
  state: null,
  waiting: null,
  pausedAt: null,
  pausedBy: null,
  automatic: false,
}

function service(id: number, name: string, writes: Partial<ServiceWrites>) {
  return { id, name, writes: { ...NONE, ...writes } } as Pick<Service, 'id' | 'name' | 'writes'>
}

const radarrOn = service(1, 'Radarr', { kind: 'source', state: 'live' })
const radarrPaused = service(1, 'Radarr', {
  kind: 'source',
  state: 'paused',
  pausedAt: '2026-12-06T09:00:00Z',
  pausedBy: 'root',
  waiting: { count: 3, reason: 'held' },
})

describe('WritesControl', () => {
  beforeEach(() => {
    api.GET.mockReset()
    api.PUT.mockReset()
    toast.mockReset()
    toast.error.mockReset()
  })

  it('says read only for services Starr never writes to', () => {
    renderWithProviders(<WritesControl service={service(5, 'TMDB', {})} />)
    expect(screen.getByText('Read only')).toBeTruthy()
    expect(screen.queryByRole('switch')).toBeNull()
  })

  it('shows a source that is on with a switch to pause it', async () => {
    api.PUT.mockResolvedValue(ok(radarrPaused))
    renderWithProviders(<WritesControl service={radarrOn} />)
    expect(screen.getByText('On')).toBeTruthy()
    const toggle = screen.getByRole('switch', { name: 'Writes to Radarr' })
    expect(toggle.getAttribute('aria-checked')).toBe('true')
    fireEvent.click(toggle)
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/services/{id}/writes-paused', {
        params: { path: { id: 1 } },
        body: { paused: true },
      }),
    )
  })

  it('shows a paused source, who paused it and what waits, leading to the Inbox', () => {
    renderWithProviders(<WritesControl service={radarrPaused} />)
    expect(screen.getByText('Paused')).toBeTruthy()
    expect(screen.getByText(/Paused by root/)).toBeTruthy()
    const waits = screen.getByRole('link', { name: /Waits for you \(3\)/ })
    expect(waits.getAttribute('href')).toBe('/admin/inbox?open=held%3A1')
    expect(
      screen.getByRole('switch', { name: 'Writes to Radarr' }).getAttribute('aria-checked'),
    ).toBe('false')
  })

  it('shows account writes as plan only, on or paused, with the way to the plan', () => {
    const { unmount } = renderWithProviders(
      <WritesControl service={service(7, 'Jellyfin', { kind: 'accounts', state: 'planOnly' })} />,
    )
    expect(screen.getByText('Plan only')).toBeTruthy()
    // Account writes are confirmed with the plan in view, never switched here.
    expect(screen.queryByRole('switch')).toBeNull()
    expect(
      screen.getByRole('link', { name: 'Open the plan for Jellyfin' }).getAttribute('href'),
    ).toBe('/admin/media/accounts?service=7')
    unmount()
    renderWithProviders(
      <WritesControl
        service={service(7, 'Jellyfin', {
          kind: 'accounts',
          state: 'live',
          waiting: { count: 2, reason: 'planHeld' },
        })}
      />,
    )
    expect(screen.getByText('On')).toBeTruthy()
    expect(screen.getByRole('link', { name: /Waits for you \(2\)/ }).getAttribute('href')).toBe(
      '/admin/inbox?open=plan%3A7',
    )
  })

  const navidrome = (writes: Partial<ServiceWrites>) =>
    service(4, 'Navidrome', { kind: 'accounts', state: 'planOnly', ...writes })

  it.each([false, true])('switches the playlists of mixes, paused: %s', async (paused) => {
    const before = navidrome({
      playlists: { paused, waiting: paused ? 2 : 0 },
      pausedAt: paused ? '2026-12-06T09:00:00Z' : null,
      pausedBy: paused ? 'root' : null,
    })
    api.PUT.mockResolvedValue(ok(before))
    renderWithProviders(<WritesControl service={before} />)
    expect(screen.getByText('Plan only')).toBeTruthy()
    expect(screen.getByText(paused ? 'Paused' : 'On')).toBeTruthy()
    expect(screen.queryByText('2 playlists wait') != null).toBe(paused)
    expect(screen.queryByText(/Paused by root/) != null).toBe(paused)
    const toggle = screen.getByRole('switch', { name: 'Playlists of mixes on Navidrome' })
    expect(toggle.getAttribute('aria-checked')).toBe(String(!paused))
    fireEvent.click(toggle)
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/services/{id}/writes-paused', {
        params: { path: { id: 4 } },
        body: { paused: !paused },
      }),
    )
    const said = paused
      ? /resumed\. What waited is written shortly/
      : /None is written or deleted until/
    await waitFor(() => expect(toast).toHaveBeenCalledWith(expect.stringMatching(said)))
  })

  it('has no switch for playlists that are held with the account writes, or that nobody has', () => {
    const { unmount } = renderWithProviders(
      <WritesControl
        service={navidrome({
          state: 'paused',
          playlists: { paused: true, waiting: 1 },
          pausedAt: '2026-12-06T09:00:00Z',
          pausedBy: 'root',
        })}
      />,
    )
    expect(screen.getByText('1 playlist waits')).toBeTruthy()
    expect(screen.queryByRole('switch')).toBeNull()
    unmount()
    renderWithProviders(<WritesControl service={navidrome({})} />)
    expect(screen.queryByText(/[Pp]laylist/)).toBeNull()
    expect(screen.queryByRole('switch')).toBeNull()
  })

  const shelf = (writes: Partial<ServiceWrites>) =>
    service(6, 'Shelf', { kind: 'accounts', state: 'planOnly', ...writes })

  it('pauses the podcasts of Audiobookshelf while its account writes are plan only', async () => {
    const on = shelf({ podcasts: { paused: false } })
    api.PUT.mockResolvedValue(ok(on))
    renderWithProviders(<WritesControl service={on} />)
    expect(screen.getByText('Plan only')).toBeTruthy()
    expect(screen.getByText('Podcasts')).toBeTruthy()
    const toggle = screen.getByRole('switch', { name: 'Podcasts on Shelf' })
    expect(toggle.getAttribute('aria-checked')).toBe('true')
    fireEvent.click(toggle)
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/services/{id}/writes-paused', {
        params: { path: { id: 6 } },
        body: { paused: true },
      }),
    )
    await waitFor(() =>
      expect(toast).toHaveBeenCalledWith(expect.stringMatching(/wait until you resume/)),
    )
  })

  it('resumes paused podcasts after naming what goes out', async () => {
    const paused = shelf({
      podcasts: { paused: true },
      waiting: { count: 1, reason: 'held' },
      pausedAt: '2026-12-06T09:00:00Z',
      pausedBy: 'root',
    })
    api.GET.mockResolvedValue(
      ok({
        total: 1,
        preview: [{ title: 'Sample Show', year: null, season: null, album: null }],
        stopTotal: 0,
        stops: [],
      }),
    )
    api.PUT.mockResolvedValue(ok(paused))
    renderWithProviders(<WritesControl service={paused} />)
    expect(screen.getByText(/Paused by root/)).toBeTruthy()
    const toggle = screen.getByRole('switch', { name: 'Podcasts on Shelf' })
    expect(toggle.getAttribute('aria-checked')).toBe('false')
    fireEvent.click(toggle)
    expect(await screen.findByText('Sample Show')).toBeTruthy()
    expect(api.PUT).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: /Resume/ }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/services/{id}/writes-paused', {
        params: { path: { id: 6 } },
        body: { paused: false },
      }),
    )
    await waitFor(() =>
      expect(toast).toHaveBeenCalledWith(expect.stringMatching(/Held podcasts go out now/)),
    )
  })

  it('has no podcasts line once account writes went live', () => {
    renderWithProviders(
      <WritesControl service={shelf({ state: 'live', podcasts: { paused: false } })} />,
    )
    expect(screen.queryByText('Podcasts')).toBeNull()
    expect(screen.queryByRole('switch')).toBeNull()
  })

  it('names an automatic pause without an admin', () => {
    renderWithProviders(
      <WritesControl
        service={service(7, 'Jellyfin', {
          kind: 'accounts',
          state: 'paused',
          pausedAt: '2026-12-06T09:00:00Z',
          automatic: true,
        })}
      />,
    )
    expect(screen.getByText('Paused')).toBeTruthy()
    expect(screen.getByText(/Paused automatically/)).toBeTruthy()
  })

  it('shows only the state where the page brings its own action', () => {
    renderWithProviders(<WritesControl service={radarrPaused} action={false} waitingLink={false} />)
    expect(screen.getByText('Paused')).toBeTruthy()
    expect(screen.getByText('Waits for you (3)')).toBeTruthy()
    expect(screen.queryByRole('switch')).toBeNull()
    expect(screen.queryByRole('link')).toBeNull()
  })

  it('says so when pausing fails and keeps the writes on', async () => {
    api.PUT.mockResolvedValue({
      data: undefined,
      error: { code: 'internal' },
      response: new Response(null, { status: 500 }),
    })
    renderWithProviders(<WritesControl service={radarrOn} />)
    fireEvent.click(screen.getByRole('switch', { name: 'Writes to Radarr' }))
    await waitFor(() => expect(toast.error).toHaveBeenCalled())
    expect(toast).not.toHaveBeenCalled()
  })

  it('names failed writes beside a held plan', () => {
    renderWithProviders(
      <WritesControl
        service={service(7, 'Jellyfin', {
          kind: 'accounts',
          state: 'live',
          waiting: { count: 3, reason: 'planHeld' },
        })}
      />,
    )
    expect(
      screen.getByRole('link', {
        name: 'Waits for you (3): A plan waits for your approval, and account writes failed',
      }),
    ).toBeTruthy()
  })
})

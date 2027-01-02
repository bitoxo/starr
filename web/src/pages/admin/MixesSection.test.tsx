import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { CategorySettings } from '@/api/categories'
import type { Service } from '@/api/services'
import { fail, nothingAt, ok, renderWithProviders } from '@/test/render'

import CategoriesPage from './CategoriesPage'

const api = vi.hoisted(() => ({ GET: vi.fn(), PUT: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))
const toast = vi.hoisted(() => Object.assign(vi.fn(), { error: vi.fn() }))
vi.mock('sonner', () => ({ toast }))

const TYPES = [
  { typeId: 'navidrome', displayName: 'Navidrome', capabilities: ['audio', 'playlists'] },
  { typeId: 'jellyfin', displayName: 'Jellyfin', capabilities: ['libraries'] },
].map((type) => ({ ...type, categories: ['music'] }))
const OFF = {
  on: false,
  start: '01:00',
  end: '06:00',
  timeZone: null,
  state: 'off',
  opensAt: null,
  closesAt: null,
  problem: null,
  tracks: { total: 0, measured: 0, waiting: 0, unreadable: 0, tooLong: 0 },
  nightsLeft: null,
}
type Writes = Partial<Service['writes']>
const server = (writes: Writes = {}, more: Partial<Service> = {}) => ({
  id: 2,
  name: 'Music at home',
  adapterType: 'navidrome',
  capabilities: [],
  lastCheckAt: new Date().toISOString(),
  updatedAt: new Date().toISOString(),
  lastError: null,
  writes: { kind: 'accounts', state: 'planOnly', automatic: false, ...writes },
  ...more,
})

function show(
  services: ReturnType<typeof server>[],
  { chosen = true, path = 'music?section=mixes', enabled = true } = {},
) {
  const music = {
    category: 'music',
    enabled,
    requestFlow: true,
    catalogFlow: true,
    sourceFlow: true,
    catalogs: [],
    source: null,
    consumers: chosen ? services.map((s) => ({ id: s.id, serviceId: s.id, libraries: [] })) : [],
  } as unknown as CategorySettings
  const answers: Record<string, unknown> = {
    '/api/v1/categories': [music, { ...music, category: 'movies' }],
    '/api/v1/services': services,
    '/api/v1/service-types': TYPES,
    '/api/v1/audio-analysis': OFF,
  }
  api.GET.mockImplementation((path: string) =>
    Promise.resolve(ok(answers[path] ?? nothingAt(path))),
  )
  renderWithProviders(
    <Routes>
      <Route path="/admin/media/categories/:category" element={<CategoriesPage />} />
    </Routes>,
    { path: `/admin/media/categories/${path}` },
  )
}
const playlists = () => screen.findByRole('region', { name: 'Playlists of mixes' })

describe('Settings, Music, Mixes', () => {
  beforeEach(() => {
    for (const mock of [api.GET, api.PUT, api.DELETE, toast, toast.error]) mock.mockReset()
  })

  it('is a section of music alone, with the sound analysis', async () => {
    show([server()])
    const row = await screen.findByRole('button', { name: /^Mixes/ })
    expect(row.getAttribute('aria-expanded')).toBe('true')
    expect(await screen.findByRole('switch', { name: 'Sound analysis' })).toBeTruthy()
    expect(screen.queryByText(/It needs a music server/)).toBeNull()
  })

  it('does not exist for movies', async () => {
    show([server()], { path: 'movies?section=mixes' })
    await screen.findByRole('tablist', { name: 'Movies settings' })
    expect(screen.queryByText('Mixes')).toBeNull()
    expect(screen.queryByRole('heading', { name: 'Sound analysis' })).toBeNull()
  })

  it('is there without a music server and while music is off, and says what to connect', async () => {
    show([server({}, { adapterType: 'jellyfin' })], { enabled: false })
    expect(await screen.findByText(/Connect Navidrome first/)).toBeTruthy()
    expect(screen.queryByRole('heading', { name: 'Playlists of mixes' })).toBeNull()
  })

  it('leads to the choice of a server that is not chosen, and keeps the focus', async () => {
    show([server()], { chosen: false })
    fireEvent.click(await screen.findByRole('link', { name: 'Choose the server' }))
    const row = await screen.findByRole('button', { name: /^Catalogs and music servers/ })
    await waitFor(() => expect(row.getAttribute('aria-expanded')).toBe('true'))
    expect(document.activeElement).toBe(row)
  })

  it.each([
    ['transient', "Music at home isn't reachable"],
    ['credentials_invalid', 'Music at home refuses Starr'],
  ])('names a server that does not work (%s)', async (lastError, text) => {
    show([server({}, { lastError })])
    expect(await screen.findByText(new RegExp(text))).toBeTruthy()
  })

  it('names every server that does not work, and says that the others go on', async () => {
    const down = server({}, { id: 3, name: 'Attic', lastError: 'transient' })
    show([server(), down])
    expect(
      await screen.findByText(
        /^Attic isn't reachable\. Until that is solved, the tracks there wait\. The others are measured\./,
      ),
    ).toBeTruthy()
  })

  it('says that nothing is measured once none works', async () => {
    const refuses = server({}, { id: 3, name: 'Attic', lastError: 'credentials_invalid' })
    show([server({}, { lastError: 'transient' }), refuses])
    expect(
      await screen.findByText(
        /^Music at home and Attic refuse Starr or don't answer as expected\. Until that is solved, nothing/,
      ),
    ).toBeTruthy()
  })

  it('claims nothing about a server whose last check is old', async () => {
    show([server({}, { lastError: 'transient', lastCheckAt: '2026-11-10T09:00:00Z' })])
    await playlists()
    expect(screen.queryByText(/isn't reachable/)).toBeNull()
  })

  it('pauses and resumes the playlists of a server', async () => {
    show([server({ playlists: { paused: false, waiting: 0 } })])
    const row = within(await playlists())
    expect(row.getByText('Being written')).toBeTruthy()
    api.PUT.mockResolvedValue(ok({}))
    fireEvent.click(row.getByRole('button', { name: 'Pause playlists: Music at home' }))
    await waitFor(() => expect(toast).toHaveBeenCalled())
    expect(api.PUT.mock.calls[0]).toEqual([
      '/api/v1/services/{id}/writes-paused',
      { params: { path: { id: 2 } }, body: { paused: true } },
    ])
  })

  it('keeps the button usable to the focus while it pauses, but pauses once', async () => {
    show([server({ playlists: { paused: false, waiting: 0 } })])
    const button = await screen.findByRole('button', { name: 'Pause playlists: Music at home' })
    api.PUT.mockReturnValue(new Promise(() => {}))
    fireEvent.click(button)
    await waitFor(() => expect(button.getAttribute('aria-disabled')).toBe('true'))
    // A browser takes the focus from a disabled button.
    expect((button as HTMLButtonElement).disabled).toBe(false)
    fireEvent.click(button)
    expect(api.PUT).toHaveBeenCalledTimes(1)
  })

  it('says how many wait and who paused them', async () => {
    show([
      server({
        playlists: { paused: true, waiting: 4 },
        pausedAt: '2026-11-10T09:00:00Z',
        pausedBy: 'root',
      }),
    ])
    const row = within(await playlists())
    expect(row.getByText('Paused')).toBeTruthy()
    expect(row.getByText('4 playlists wait')).toBeTruthy()
    expect(row.getByText(/^Paused by root/)).toBeTruthy()
    expect(row.getByRole('button', { name: 'Resume playlists: Music at home' })).toBeTruthy()
  })

  it.each<[Service['writes']['state'], boolean, RegExp]>([
    ['live', false, /Pausing those pauses the playlists too/],
    ['paused', true, /Resuming those resumes the playlists too/],
  ])('leads to the account writes the playlists follow (%s)', async (state, paused, text) => {
    show([server({ state, playlists: { paused, waiting: 0 } })])
    const row = within(await playlists())
    expect(row.getByText(text)).toBeTruthy()
    expect(row.queryByRole('button')).toBeNull()
    expect(row.getByRole('link', { name: 'Open account writes' }).getAttribute('href')).toBe(
      '/admin/media/accounts?service=2',
    )
  })

  it('offers no switch where nobody has mixes yet', async () => {
    show([server()])
    const row = within(await playlists())
    expect(row.getByText('No mixes yet')).toBeTruthy()
    expect(row.queryByRole('button')).toBeNull()
  })

  describe('the hint at the sound analysis', () => {
    const hint = () => screen.queryByRole('note', { name: 'Good to know: the sound analysis' })
    const offer = (offered: boolean) => {
      show([server()])
      const others = api.GET.getMockImplementation()!
      api.GET.mockImplementation((path: string) =>
        path === '/api/v1/admin/attention'
          ? Promise.resolve(ok({ total: 0, items: [], soundAnalysisHint: offered }))
          : others(path),
      )
    }

    it('stands above it, and marks the folded row', async () => {
      offer(true)
      await waitFor(() => expect(hint()).toBeTruthy())
      const row = screen.getByRole('button', { name: /^Mixes/ })
      fireEvent.click(row)
      await waitFor(() => expect(hint()).toBeNull())
      expect(within(row).getByText('New')).toBeTruthy()
    })

    it('is gone once dismissed, and the focus goes to what it was about', async () => {
      offer(true)
      const button = await screen.findByRole('button', { name: "Don't show again" })
      // As slow as a server: the hint is gone by the time its own callbacks would run.
      api.DELETE.mockImplementation(() => {
        const others = api.GET.getMockImplementation()!
        api.GET.mockImplementation((path: string) =>
          path === '/api/v1/admin/attention'
            ? Promise.resolve(ok({ total: 0, items: [], soundAnalysisHint: false }))
            : others(path),
        )
        return new Promise((resolve) => setTimeout(() => resolve(ok(undefined, 204)), 50))
      })
      button.focus()
      fireEvent.click(button)
      // Not disabled: a browser would take the focus from it.
      await waitFor(() => expect(button.getAttribute('aria-disabled')).toBe('true'))
      expect((button as HTMLButtonElement).disabled).toBe(false)
      await waitFor(() => expect(hint()).toBeNull())
      expect(api.DELETE).toHaveBeenCalledWith('/api/v1/audio-analysis/hint')
      expect(document.activeElement).toBe(screen.getByRole('heading', { name: 'Sound analysis' }))
    })

    it('stays when dismissing fails', async () => {
      offer(true)
      api.DELETE.mockResolvedValue(fail('unavailable', 500))
      fireEvent.click(await screen.findByRole('button', { name: "Don't show again" }))
      await waitFor(() => expect(toast.error).toHaveBeenCalled())
      expect(hint()).toBeTruthy()
    })

    it('is not there when it is not offered', async () => {
      offer(false)
      await screen.findByRole('switch', { name: 'Sound analysis' })
      expect(hint()).toBeNull()
    })
  })
})

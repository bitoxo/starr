import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { Route, Routes, useLocation } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { CategorySettings, SourceMove } from '@/api/categories'
import type { LeavingLidarrState } from '@/api/leavingLidarr'
import { docsLinks } from '@/test/docs'
import { fail, nothingAt, ok, renderWithProviders } from '@/test/render'

import CategoriesPage from './CategoriesPage'

const api = vi.hoisted(() => ({
  GET: vi.fn(),
  POST: vi.fn(),
  PUT: vi.fn(),
  PATCH: vi.fn(),
  DELETE: vi.fn(),
}))
vi.mock('@/api/client', () => ({ api }))

/** The page at /admin/media/categories/:category, the category part of the path. */
function renderCategories(category: string) {
  return renderWithProviders(
    <Routes>
      <Route path="/admin/media/categories/:category" element={<CategoriesPage />} />
    </Routes>,
    { path: `/admin/media/categories/${category}` },
  )
}

const DEFAULTS = {
  originalLanguages: [],
  providerRegion: null,
  providers: [],
  releaseRegion: null,
  excludedGenres: [],
}

function category(name: CategorySettings['category'], requestFlow: boolean): CategorySettings {
  return {
    category: name,
    enabled: !requestFlow,
    requestFlow,
    catalogFlow: requestFlow || name === 'music',
    // Music (Lidarr) and adult (Whisparr) take a source before requests.
    sourceFlow: true,
    discoverReady: false,
    requestsReady: false,
    musicbrainzNeeded: false,
    catalogs: [],
    source: null,
    consumers: requestFlow
      ? []
      : [{ id: 4, serviceId: 2, serviceName: 'Emby', adapterType: 'emby', libraries: [] }],
    defaultRelevance: DEFAULTS,
  }
}

/** A category without catalog or source: consume roles only. */
function podcasts(name: CategorySettings['category']): CategorySettings {
  return {
    ...category(name, false),
    enabled: false,
    catalogFlow: false,
    sourceFlow: false,
    consumers: [],
  }
}

describe('CategoriesPage', () => {
  beforeEach(() => {
    api.GET.mockImplementation((path: string) => {
      if (path === '/api/v1/categories') {
        return Promise.resolve(
          ok([
            category('movies', true),
            category('series', true),
            category('music', false),
            category('adult', false),
          ]),
        )
      }
      if (path === '/api/v1/services' || path === '/api/v1/service-types') {
        return Promise.resolve(ok([]))
      }
      if (path === '/api/v1/catalog/content-language') {
        return Promise.resolve(
          ok({
            language: 'de-DE',
            options: [
              { code: 'en-US', name: 'English' },
              { code: 'de-DE', name: 'Deutsch' },
            ],
          }),
        )
      }
      if (path === '/api/v1/catalog/trailer-player') return Promise.resolve(ok({ on: true }))
      throw new Error(`unexpected GET ${path}`)
    })
  })

  it('sets the language of movie and series data under Discover of both, not of music', async () => {
    renderCategories('series')
    const tabs = await screen.findByRole('tablist', { name: 'Series settings' })
    fireEvent.click(within(tabs).getByRole('tab', { name: 'Discover' }))
    expect(
      await screen.findByRole('heading', { name: 'Language of movie and series data' }),
    ).toBeTruthy()
    expect(((await screen.findByLabelText('Language')) as HTMLSelectElement).value).toBe('de-DE')
    // Whether trailers play here is set beside it.
    const trailers = await screen.findByRole('switch', { name: 'Play trailers in the detail view' })
    expect(trailers.getAttribute('aria-checked')).toBe('true')
  })

  it('leads to why Discover and requests are closed, only while they are', async () => {
    let movies = { ...category('movies', true), enabled: true }
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(ok(path === '/api/v1/categories' ? [movies] : [])),
    )
    const pages = async (change: Partial<CategorySettings>) => {
      movies = { ...movies, ...change }
      const view = renderCategories('movies')
      await screen.findByRole('switch', { name: 'Offer Movies to members' })
      const found = docsLinks()
      view.unmount()
      return found
    }
    const discover = '/categories/#discover-stays-closed'
    const requests = '/categories/#requests-stay-closed'
    expect(await pages({})).toEqual([discover, requests])
    expect(await pages({ discoverReady: true })).toEqual([requests])
    expect(await pages({ requestsReady: true })).toEqual([])
    // The switch beside it is the answer.
    expect(await pages({ enabled: false, discoverReady: false, requestsReady: false })).toEqual([])
  })

  it('leaves the language of movie and series data out of music', async () => {
    renderCategories('music')
    fireEvent.click(await screen.findByRole('button', { name: /^Discover/ }))
    expect(
      screen.queryAllByRole('heading', { name: 'Language of movie and series data' }),
    ).toHaveLength(0)
    expect(screen.queryAllByRole('heading', { name: 'Trailers' })).toHaveLength(0)
  })

  it('says why music on Deezer alone is not ready, and where to add MusicBrainz', async () => {
    api.GET.mockImplementation((path: string) => {
      if (path === '/api/v1/categories') {
        return Promise.resolve(
          ok([
            {
              ...category('music', true),
              enabled: true,
              musicbrainzNeeded: true,
              catalogs: [
                {
                  id: 7,
                  serviceId: 3,
                  serviceName: 'Deezer',
                  adapterType: 'deezer',
                  isDefault: true,
                  relevance: DEFAULTS,
                  followCapPerWeek: null,
                },
              ],
            },
          ]),
        )
      }
      if (path === '/api/v1/services' || path === '/api/v1/service-types') {
        return Promise.resolve(ok([]))
      }
      throw new Error(`unexpected GET ${path}`)
    })
    renderCategories('music')
    expect(await screen.findByText('Needs MusicBrainz')).toBeTruthy()
    expect(screen.getByText(/Starr needs a MusicBrainz service/)).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Go to Services' }).getAttribute('href')).toBe(
      '/admin/media/services',
    )
  })

  it('does not blame a complete source when only MusicBrainz is missing', async () => {
    api.GET.mockImplementation((path: string) => {
      if (path === '/api/v1/categories') {
        return Promise.resolve(
          ok([
            {
              ...category('music', true),
              enabled: true,
              musicbrainzNeeded: true,
              source: {
                id: 8,
                serviceId: 5,
                serviceName: 'Lidarr',
                adapterType: 'lidarr',
                settings: { qualityProfileId: 2, metadataProfileId: 1, rootFolderPath: '/music' },
              },
            },
          ]),
        )
      }
      if (path === '/api/v1/services/{id}/source-lists') {
        return Promise.resolve(
          ok({ qualityProfiles: [], rootFolders: [], metadataProfiles: [], attemptedAt: null }),
        )
      }
      if (path === '/api/v1/services' || path === '/api/v1/service-types') {
        return Promise.resolve(ok([]))
      }
      throw new Error(`unexpected GET ${path}`)
    })
    api.POST.mockResolvedValue(ok({}))
    renderCategories('music')
    expect(await screen.findByText('Requests closed')).toBeTruthy()
    expect(screen.queryByText(/Requests stay closed until/)).toBeNull()
  })

  it('offers adult with consume roles and a source, without roadmap text', async () => {
    renderCategories('adult')
    expect(await screen.findByText(/enable it for them one by one/)).toBeTruthy()
    expect(screen.queryByText(/phase \d|later step|requests later/)).toBeNull()
    expect(screen.getByText('Emby')).toBeTruthy()
    expect(screen.queryByText('Catalog')).toBeNull()
    // Whisparr can be set up already.
    expect(screen.getByRole('heading', { name: 'Source' })).toBeTruthy()
    expect(screen.getByRole('switch')).toHaveProperty('disabled', false)
  })

  it('asks before switching a category off', async () => {
    api.PATCH.mockResolvedValue(ok(category('adult', false)))
    api.PUT.mockResolvedValue(ok(category('adult', false)))
    renderCategories('adult')
    fireEvent.click(await screen.findByRole('switch'))
    const dialog = await screen.findByRole('alertdialog', { name: 'Switch Private off?' })
    expect(dialog.textContent).toMatch(/operator statement is cleared/)
    expect(api.PATCH).not.toHaveBeenCalled()
    expect(api.PUT).not.toHaveBeenCalled()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(api.PATCH).not.toHaveBeenCalled()
    expect(api.PUT).not.toHaveBeenCalled()
  })

  it('does not say "none connected" under a role that has a service', async () => {
    renderCategories('adult')
    expect(await screen.findByText('Emby')).toBeTruthy()
    expect(screen.queryByText(/No Jellyfin or Emby connected/)).toBeNull()
  })

  it('maps libraries per server and shows those of other categories as taken', async () => {
    const base = api.GET.getMockImplementation()
    api.GET.mockImplementation((path: string, init: unknown) => {
      if (path === '/api/v1/services/{id}/libraries') {
        return Promise.resolve(
          ok({
            serviceId: 2,
            listedAt: '2026-11-02T10:00:00Z',
            complete: true,
            error: null,
            libraries: [
              { id: '12', name: 'Adult', content: 'movies', category: 'adult' },
              { id: '3', name: 'Movies', content: 'movies', category: null },
              { id: '5', name: 'Shows', content: 'series', category: null },
            ],
          }),
        )
      }
      return base?.(path, init)
    })
    api.PUT.mockResolvedValue(ok(category('music', false)))
    renderCategories('music')
    // Nothing mapped yet: say what that means.
    expect(await screen.findByText('No libraries chosen')).toBeTruthy()
    expect(screen.getByText(/members get no library here/)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Choose libraries' }))
    const dialog = await screen.findByRole('dialog')
    expect(await within(dialog).findByText('in Private')).toBeTruthy()
    const adult = within(dialog).getByRole('checkbox', { name: /^Adult/ })
    expect(adult).toHaveProperty('disabled', true)
    fireEvent.click(within(dialog).getByRole('checkbox', { name: /^Movies/ }))
    fireEvent.click(within(dialog).getByRole('button', { name: 'Save libraries' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/categories/{category}/roles/{id}/libraries', {
        params: { path: { category: 'music', id: 4 } },
        body: { libraryIds: ['3'] },
      }),
    )
  })

  it('offers only podcast libraries for podcasts and rescans with the library sync', async () => {
    const base = api.GET.getMockImplementation()
    api.GET.mockImplementation((path: string, init: unknown) => {
      if (path === '/api/v1/categories') {
        return Promise.resolve(
          ok([
            {
              ...podcasts('podcasts'),
              consumers: [
                {
                  id: 7,
                  serviceId: 5,
                  serviceName: 'Audiobookshelf',
                  adapterType: 'audiobookshelf',
                  libraries: [],
                },
              ],
            },
          ]),
        )
      }
      if (path === '/api/v1/service-types') {
        return Promise.resolve(
          ok([
            {
              typeId: 'audiobookshelf',
              displayName: 'Audiobookshelf',
              capabilities: ['libraries'],
              categories: ['podcasts', 'audiobooks'],
            },
          ]),
        )
      }
      if (path === '/api/v1/services/{id}/libraries') {
        return Promise.resolve(
          ok({
            serviceId: 5,
            listedAt: '2026-12-07T10:00:00Z',
            complete: true,
            error: null,
            libraries: [
              { id: 'b', name: 'Audiobooks', content: 'books', category: null },
              { id: 'p', name: 'Podcasts', content: 'podcasts', category: null },
            ],
          }),
        )
      }
      return base?.(path, init)
    })
    api.POST.mockResolvedValue(ok({ jobId: 3 }))
    renderCategories('podcasts')
    fireEvent.click(await screen.findByRole('button', { name: 'Choose libraries' }))
    const dialog = await screen.findByRole('dialog')
    expect(await within(dialog).findByRole('checkbox', { name: /^Podcasts/ })).toBeTruthy()
    expect(within(dialog).queryByRole('checkbox', { name: /^Audiobooks/ })).toBeNull()
    expect(
      within(dialog).getByText('1 library of another type is not shown: it cannot hold Podcasts.'),
    ).toBeTruthy()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Scan again' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/jobs/{kind}/trigger', {
        params: { path: { kind: 'inventory.sync' }, query: { instanceId: 5 } },
      }),
    )
  })

  it('switches adult on only with the operator statement', async () => {
    const base = api.GET.getMockImplementation()
    api.GET.mockImplementation((path: string, init: unknown) => {
      if (path === '/api/v1/categories') {
        return Promise.resolve(ok([{ ...category('adult', false), enabled: false }]))
      }
      return base?.(path, init)
    })
    api.PATCH.mockResolvedValue(
      ok({
        ...category('adult', false),
        operatorStatement: { at: '2026-11-03T10:00:00Z', by: 'root' },
      }),
    )
    renderCategories('adult')
    fireEvent.click(await screen.findByRole('switch'))
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText(/legal where I operate this server/)).toBeTruthy()
    const confirm = within(dialog).getByRole('button', { name: 'Switch on' })
    expect(confirm).toHaveProperty('disabled', true)
    expect(api.PATCH).not.toHaveBeenCalled()
    fireEvent.click(within(dialog).getByRole('checkbox', { name: 'I confirm all three' }))
    fireEvent.click(confirm)
    await waitFor(() =>
      expect(api.PATCH).toHaveBeenCalledWith('/api/v1/categories/{category}', {
        params: { path: { category: 'adult' } },
        body: { enabled: true, operatorStatement: true },
      }),
    )
  })

  it('asks for the statement when adult was switched on without one', async () => {
    renderCategories('adult')
    expect(await screen.findByText('Statement missing')).toBeTruthy()
    expect(docsLinks()).toEqual(['/private-category/'])
    fireEvent.click(screen.getByRole('button', { name: 'Confirm statement' }))
    expect(await screen.findByRole('dialog')).toBeTruthy()
  })

  it('removes a source only after naming what happens, and keeps its settings', async () => {
    const base = api.GET.getMockImplementation()
    const movies: CategorySettings = {
      ...category('movies', true),
      enabled: true,
      requestsReady: true,
      source: {
        id: 9,
        serviceId: 3,
        serviceName: 'Radarr',
        adapterType: 'radarr',
        settings: { qualityProfileId: 4, rootFolderPath: '/movies/' },
      },
    }
    api.GET.mockImplementation((path: string, init: unknown) =>
      path === '/api/v1/categories' ? Promise.resolve(ok([movies])) : base?.(path, init),
    )
    api.DELETE.mockImplementation((_path: string, init: { params: { query?: unknown } }) =>
      Promise.resolve(
        init.params.query
          ? ok({ ...movies, source: null, requestsReady: false })
          : {
              data: undefined,
              error: {
                code: 'categories.confirm_required',
                effects: [
                  { kind: 'requestsClose', category: 'movies' },
                  { kind: 'settingsKept', category: 'movies' },
                ],
              },
              response: new Response(null, { status: 409 }),
            },
      ),
    )
    renderCategories('movies')
    const trash = await screen.findByRole('button', { name: 'Remove Radarr from this category' })
    trash.focus()
    fireEvent.click(trash)
    // Cancel keeps everything and gives focus back to the trash button.
    fireEvent.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Cancel' }),
    )
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    await waitFor(() => expect(document.activeElement).toBe(trash))
    fireEvent.click(trash)
    const dialog = await screen.findByRole('alertdialog')
    expect(within(dialog).getByText('Remove Radarr as the source of Movies?')).toBeTruthy()
    expect(within(dialog).getByText(/Movies stops taking requests/)).toBeTruthy()
    expect(within(dialog).getByText(/come back when you set Radarr as the source/)).toBeTruthy()
    // Cancel is the safe default.
    expect(document.activeElement?.textContent).toBe('Cancel')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Remove source' }))
    await waitFor(() =>
      expect(api.DELETE).toHaveBeenLastCalledWith('/api/v1/categories/{category}/roles/{id}', {
        params: { path: { category: 'movies', id: 9 }, query: { confirm: true } },
      }),
    )
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
  })

  it('asks before removing a catalog or a server to watch in, naming what is lost', async () => {
    const base = api.GET.getMockImplementation()
    const movies: CategorySettings = {
      ...category('movies', true),
      enabled: true,
      catalogs: [
        {
          id: 7,
          serviceId: 1,
          serviceName: 'TMDB',
          adapterType: 'tmdb',
          isDefault: true,
          relevance: null,
        },
      ],
      consumers: [
        { id: 4, serviceId: 2, serviceName: 'Jellyfin', adapterType: 'jellyfin', libraries: [] },
      ],
    } as CategorySettings
    api.GET.mockImplementation((path: string, init: unknown) =>
      path === '/api/v1/categories' ? Promise.resolve(ok([movies])) : base?.(path, init),
    )
    api.DELETE.mockResolvedValue(ok(movies))
    renderCategories('movies')

    fireEvent.click(await screen.findByRole('button', { name: 'Remove TMDB from this category' }))
    let dialog = await screen.findByRole('alertdialog')
    expect(within(dialog).getByText('Remove TMDB as a catalog of Movies?')).toBeTruthy()
    expect(within(dialog).getByText(/relevance settings are deleted/)).toBeTruthy()
    expect(within(dialog).getByText(/Movies has no catalog then/)).toBeTruthy()
    expect(api.DELETE).not.toHaveBeenCalled()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(api.DELETE).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'Remove Jellyfin from this category' }))
    dialog = await screen.findByRole('alertdialog')
    expect(within(dialog).getByText('Remove Jellyfin from Movies?')).toBeTruthy()
    expect(within(dialog).getByText(/libraries chosen for Movies/)).toBeTruthy()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Remove' }))
    await waitFor(() =>
      expect(api.DELETE).toHaveBeenCalledWith('/api/v1/categories/{category}/roles/{id}', {
        params: { path: { category: 'movies', id: 4 } },
      }),
    )
  })

  it("lists music's catalogs by priority and swaps them", async () => {
    const base = api.GET.getMockImplementation()
    const music: CategorySettings = {
      ...category('music', false),
      catalogs: [
        {
          id: 1,
          serviceId: 1,
          serviceName: 'MusicBrainz',
          adapterType: 'musicbrainz',
          isDefault: false,
          relevance: null,
        },
        {
          id: 2,
          serviceId: 2,
          serviceName: 'Deezer',
          adapterType: 'deezer',
          isDefault: true,
          relevance: null,
        },
      ],
    } as CategorySettings
    api.GET.mockImplementation((path: string, init: unknown) =>
      path === '/api/v1/categories' ? Promise.resolve(ok([music])) : base?.(path, init),
    )
    api.POST.mockResolvedValue(ok(music))
    renderCategories('music?section=services')

    const first = await screen.findByText('Priority 1')
    const second = screen.getByText('Priority 2')
    // Deezer is priority 1, listed first.
    expect(
      first.compareDocumentPosition(screen.getByText('MusicBrainz')) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy()
    expect(second).toBeTruthy()
    expect(screen.getByText(/Search and album and artist pages ask priority 1 first/)).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Make default' })).toBeNull()
    const swap = screen.getAllByRole('button', { name: 'Make priority 1' })
    expect(swap).toHaveLength(1)
    fireEvent.click(swap[0])
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/categories/{category}/roles/{id}/default', {
        params: { path: { category: 'music', id: 1 } },
      }),
    )
  })

  it('splits the settings into sections kept in the URL', async () => {
    renderCategories('movies')
    const tabs = await screen.findByRole('tablist', { name: 'Movies settings' })
    expect(
      within(tabs)
        .getAllByRole('tab')
        .map((tab) => tab.textContent),
    ).toEqual(['Services', 'Discover', 'Source', 'Quota'])
    fireEvent.click(within(tabs).getByRole('tab', { name: 'Source' }))
    expect(await screen.findByText('Set a source under Services first.')).toBeTruthy()
    expect(screen.queryByRole('heading', { name: 'Catalog' })).toBeNull()
  })

  it('sets the default request quota of a category with requests', async () => {
    api.PUT.mockResolvedValue(ok({ ...category('movies', true), quota: { limit: 3, days: 30 } }))
    renderCategories('movies')
    const tabs = await screen.findByRole('tablist', { name: 'Movies settings' })
    fireEvent.click(within(tabs).getByRole('tab', { name: 'Quota' }))
    const form = await screen.findByRole('form', { name: 'Request quota' })
    const save = within(form).getByRole('button', { name: 'Save' })
    expect(save).toHaveProperty('disabled', true)
    const mode = within(form).getByRole('combobox', { name: 'Movies request quota' })
    expect((mode as HTMLSelectElement).value).toBe('unlimited')
    // No category default to inherit here.
    expect(within(mode).queryByRole('option', { name: /default/ })).toBeNull()

    fireEvent.change(mode, { target: { value: 'limited' } })
    const limit = within(form).getByRole('spinbutton', { name: 'Movies request quota: requests' })
    fireEvent.change(limit, { target: { value: '0' } })
    expect(within(form).getByText('Between 1 and 999 requests per 1 to 365 days.')).toBeTruthy()
    expect(save).toHaveProperty('disabled', true)
    fireEvent.change(limit, { target: { value: '3' } })
    fireEvent.change(within(form).getByRole('combobox', { name: 'Movies request quota: period' }), {
      target: { value: '30' },
    })
    fireEvent.click(save)
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/categories/{category}/quota', {
        params: { path: { category: 'movies' } },
        body: { quota: { limit: 3, days: 30 } },
      }),
    )
  })

  it('offers a custom window and back to unlimited', async () => {
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(
        path === '/api/v1/categories'
          ? ok([{ ...category('movies', true), quota: { limit: 5, days: 7 } }])
          : ok([]),
      ),
    )
    api.PUT.mockResolvedValue(ok(category('movies', true)))
    renderCategories('movies')
    const tabs = await screen.findByRole('tablist', { name: 'Movies settings' })
    fireEvent.click(within(tabs).getByRole('tab', { name: 'Quota' }))
    const form = await screen.findByRole('form', { name: 'Request quota' })
    const period = within(form).getByRole('combobox', { name: 'Movies request quota: period' })
    expect((period as HTMLSelectElement).value).toBe('7')
    fireEvent.change(period, { target: { value: 'custom' } })
    const days = within(form).getByRole('spinbutton', { name: 'Movies request quota: days' })
    fireEvent.change(days, { target: { value: '14' } })
    fireEvent.click(within(form).getByRole('button', { name: 'Save' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenLastCalledWith('/api/v1/categories/{category}/quota', {
        params: { path: { category: 'movies' } },
        body: { quota: { limit: 5, days: 14 } },
      }),
    )
  })

  it('offers podcasts and audiobooks with nothing to attach yet', async () => {
    const base = api.GET.getMockImplementation()
    api.GET.mockImplementation((path: string, init: unknown) => {
      if (path === '/api/v1/categories') {
        return Promise.resolve(
          ok([category('movies', true), podcasts('podcasts'), podcasts('audiobooks')]),
        )
      }
      if (path === '/api/v1/services') {
        return Promise.resolve(
          ok([{ id: 2, name: 'Jellyfin', adapterType: 'jellyfin', publicUrl: null }]),
        )
      }
      if (path === '/api/v1/service-types') {
        return Promise.resolve(
          ok([
            {
              typeId: 'jellyfin',
              displayName: 'Jellyfin',
              capabilities: ['libraries'],
              categories: ['movies', 'series', 'music', 'adult'],
            },
          ]),
        )
      }
      return base?.(path, init)
    })
    renderCategories('podcasts')
    expect(await screen.findByRole('heading', { level: 1, name: 'Podcasts' })).toBeTruthy()
    // Off, no catalog, source or request sections, and Jellyfin does not fit.
    expect(screen.getByRole('switch')).toHaveProperty('disabled', false)
    expect(screen.getByRole('switch').getAttribute('aria-checked')).toBe('false')
    // Podcasts have a Discover (the directory) but no source: Services and Discover only.
    const sections = screen.getByRole('tablist', { name: 'Podcasts settings' })
    expect(
      within(sections)
        .getAllByRole('tab')
        .map((tab) => tab.textContent),
    ).toEqual(['Services', 'Discover'])
    expect(screen.queryByText('Catalog')).toBeNull()
    expect(screen.queryByRole('heading', { name: 'Source' })).toBeNull()
    expect(screen.queryByText('Requests closed')).toBeNull()
    expect(await screen.findByText(/No service can serve Podcasts yet/)).toBeTruthy()
    expect(screen.queryByRole('combobox')).toBeNull()
  })

  it('names Audiobookshelf as what serves podcasts and audiobooks', async () => {
    const base = api.GET.getMockImplementation()
    api.GET.mockImplementation((path: string, init: unknown) => {
      if (path === '/api/v1/categories') {
        return Promise.resolve(ok([podcasts('podcasts'), podcasts('audiobooks')]))
      }
      if (path === '/api/v1/services') return Promise.resolve(ok([]))
      if (path === '/api/v1/service-types') {
        return Promise.resolve(
          ok([
            {
              typeId: 'audiobookshelf',
              displayName: 'Audiobookshelf',
              capabilities: ['libraries'],
              categories: ['podcasts', 'audiobooks'],
            },
          ]),
        )
      }
      return base?.(path, init)
    })
    renderCategories('audiobooks')
    expect(await screen.findByText(/No Audiobookshelf connected/)).toBeTruthy()
    expect(screen.queryByText(/No service can serve/)).toBeNull()
  })

  it('offers a podcast source before podcasts take requests', async () => {
    const base = api.GET.getMockImplementation()
    api.GET.mockImplementation((path: string, init: unknown) => {
      if (path === '/api/v1/categories') {
        return Promise.resolve(
          ok([{ ...podcasts('podcasts'), catalogFlow: true, sourceFlow: true }]),
        )
      }
      if (path === '/api/v1/services') {
        return Promise.resolve(
          ok([{ id: 6, name: 'Audiobookshelf', adapterType: 'audiobookshelf', publicUrl: null }]),
        )
      }
      if (path === '/api/v1/service-types') {
        return Promise.resolve(
          ok([
            {
              typeId: 'audiobookshelf',
              displayName: 'Audiobookshelf',
              capabilities: ['libraries', 'accounts', 'requests'],
              categories: ['podcasts', 'audiobooks'],
            },
          ]),
        )
      }
      return base?.(path, init)
    })
    renderCategories('podcasts')
    const sections = await screen.findByRole('tablist', { name: 'Podcasts settings' })
    expect(
      within(sections)
        .getAllByRole('tab')
        .map((tab) => tab.textContent),
    ).toEqual(['Services', 'Discover', 'Source'])
    expect(screen.getByRole('heading', { name: 'Source' })).toBeTruthy()
    expect(screen.getByText(/will go here once this category takes requests/)).toBeTruthy()
    expect(screen.queryByText(/Approved requests go here/)).toBeNull()
    expect(screen.queryByText('Requests closed')).toBeNull()
  })

  it('keeps catalog and source for movies', async () => {
    renderCategories('movies')
    expect(await screen.findByText('Catalog')).toBeTruthy()
    expect(screen.getByRole('heading', { name: 'Source' })).toBeTruthy()
    expect(screen.queryByText(/Requests come with phase/)).toBeNull()
  })

  it('shows the writes of the source and of servers with accounts in one control', async () => {
    const base = api.GET.getMockImplementation()
    const adult = {
      ...category('adult', false),
      source: { id: 9, serviceId: 5, serviceName: 'Whisparr', adapterType: 'whisparr' },
    }
    api.GET.mockImplementation((path: string, init: unknown) => {
      if (path === '/api/v1/categories') return Promise.resolve(ok([adult]))
      if (path === '/api/v1/services') {
        return Promise.resolve(
          ok([
            {
              id: 5,
              name: 'Whisparr',
              adapterType: 'whisparr',
              writes: {
                kind: 'source',
                state: 'paused',
                pausedAt: '2026-12-06T09:00:00Z',
                pausedBy: 'root',
                automatic: false,
              },
            },
            {
              id: 2,
              name: 'Emby',
              adapterType: 'emby',
              publicUrl: 'https://emby.example',
              writes: { kind: 'accounts', state: 'live', automatic: false },
            },
          ]),
        )
      }
      return base?.(path, init)
    })
    renderCategories('adult')
    // Paused and resumed right here, no detour to Services.
    const toggle = await screen.findByRole('switch', { name: 'Writes to Whisparr' })
    expect(toggle.getAttribute('aria-checked')).toBe('false')
    expect(screen.getByText('Paused')).toBeTruthy()
    expect(screen.getByText('On')).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Open the plan for Emby' })).toBeTruthy()
  })
})

describe('how music gets its albums', () => {
  const WISHLIST_SOURCE = {
    id: 21,
    serviceId: 20,
    serviceName: 'Starr wishlist',
    adapterType: 'wishlist',
    settings: {},
  }
  const LIDARR_SOURCE = {
    id: 22,
    serviceId: 5,
    serviceName: 'Lidarr',
    adapterType: 'lidarr',
    settings: { qualityProfileId: 2, metadataProfileId: 1, rootFolderPath: '/music' },
  }
  const NAVIDROME = {
    id: 4,
    serviceId: 2,
    serviceName: 'Navidrome',
    adapterType: 'navidrome',
    libraries: [],
  }
  const music = (over: Partial<CategorySettings>): CategorySettings => ({
    ...category('music', true),
    enabled: true,
    requestsReady: true,
    ...over,
  })
  const serve = (settings: CategorySettings) =>
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(ok(path === '/api/v1/categories' ? [settings] : nothingAt(path))),
    )
  const option = (name: string) => within(screen.getByRole('region', { name }))

  beforeEach(() => {
    api.PUT.mockReset()
  })

  it('offers Lidarr and Starr with what each means, and sets Starr', async () => {
    serve(music({ consumers: [NAVIDROME], requestsReady: false }))
    api.PUT.mockResolvedValue(ok(music({ consumers: [NAVIDROME], source: WISHLIST_SOURCE })))
    renderCategories('music')
    await screen.findByRole('region', { name: 'Starr' })
    expect(option('Lidarr').getByText(/searches for approved albums/)).toBeTruthy()
    expect(option('Lidarr').getByText(/first add Lidarr under Services/)).toBeTruthy()
    expect(option('Starr').getByText(/or you add the files yourself/)).toBeTruthy()
    expect(screen.getByText(/open requests stay with the source/)).toBeTruthy()
    fireEvent.click(option('Starr').getByRole('button', { name: 'Use Starr' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/categories/{category}/source/wishlist', {
        params: { path: { category: 'music' }, query: undefined },
      }),
    )
    expect(await option('Starr').findByText('In use')).toBeTruthy()
    expect(docsLinks(screen.getByRole('region', { name: 'Starr' }))).toEqual([
      '/music-without-lidarr/',
    ])
  })

  it('needs a music server and says so', async () => {
    serve(music({ consumers: [], requestsReady: false }))
    renderCategories('music')
    await screen.findByRole('region', { name: 'Starr' })
    const button = option('Starr').getByRole('button', { name: 'Use Starr' })
    expect(button).toHaveProperty('disabled', true)
    const reason = document.getElementById(button.getAttribute('aria-describedby') as string)
    expect(reason?.textContent).toMatch(/First choose the music server/)
  })

  it('asks for nothing Lidarr needs, and never shows the name of its row', async () => {
    serve(music({ consumers: [NAVIDROME], source: WISHLIST_SOURCE }))
    renderCategories('music')
    await screen.findByRole('region', { name: 'Starr' })
    const open = await option('Starr').findByRole('link', { name: 'Show open requests' })
    expect(open.getAttribute('href')).toBe('/admin/requests?music=open')
    expect(document.body.textContent).not.toMatch(
      /Starr wishlist|quality profile|root folder|Requests closed|Lidarr gets exactly/i,
    )
  })

  describe('as three questions', () => {
    const SERVICES = '/api/v1/admin/acquisition-services'
    const own = (name: string, state: string, role = 'adapter') => ({
      id: name.length,
      name,
      role,
      state,
      keyCreatedAt: '2026-12-01T10:00:00Z',
      orders: 0,
    })
    const connected = (id: number, name: string, patch: object = {}) => ({
      id,
      name,
      adapterType: name.toLowerCase(),
      capabilities: [],
      lastCheckAt: new Date().toISOString(),
      updatedAt: new Date().toISOString(),
      lastError: null,
      writes: { kind: 'source', state: 'live', automatic: false },
      ...patch,
    })
    const serve = (
      over: Partial<CategorySettings>,
      services: unknown[] = [],
      others: unknown[] = [connected(2, 'Navidrome')],
    ) =>
      api.GET.mockImplementation((path: string) =>
        Promise.resolve(
          ok(
            path === SERVICES
              ? services
              : path === `${SERVICES}/quality`
                ? { quality: 'best' }
                : path === '/api/v1/categories'
                  ? [music({ consumers: [NAVIDROME], catalogs: [MUSICBRAINZ], ...over })]
                  : path === '/api/v1/services'
                    ? others
                    : path === '/api/v1/services/{id}/source-lists'
                      ? {
                          qualityProfiles: [],
                          rootFolders: [],
                          metadataProfiles: [],
                          libraries: [],
                        }
                      : nothingAt(path),
          ),
        ),
      )
    const MUSICBRAINZ = {
      id: 9,
      serviceId: 8,
      serviceName: 'MusicBrainz',
      adapterType: 'musicbrainz',
      isDefault: true,
      followCapPerWeek: 10,
    } as unknown as CategorySettings['catalogs'][number]
    const runs = async () => (await screen.findByRole('group', { name: 'What runs' })).textContent

    it('asks who may, who brings and which quality, in this order', async () => {
      serve({ source: WISHLIST_SOURCE as never })
      renderCategories('music')
      await screen.findByRole('region', { name: 'Starr' })
      expect(screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent)).toEqual([
        'May members request music?',
        'Who brings the albums?',
        'Which quality?',
        'More settings',
      ])
      expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('Music')
    })

    it('tells the services in which quality music is wanted', async () => {
      serve({ source: WISHLIST_SOURCE as never }, [own('First', 'connected')])
      api.PUT.mockResolvedValue(ok(undefined))
      renderCategories('music')
      const quality = await screen.findByRole<HTMLSelectElement>('combobox', { name: 'Quality' })
      expect(quality.value).toBe('best')
      fireEvent.change(quality, { target: { value: 'lossless' } })
      await waitFor(() =>
        expect(api.PUT).toHaveBeenCalledWith(`${SERVICES}/quality`, {
          body: { quality: 'lossless' },
        }),
      )
    })

    it('says so when it cannot tell the quality', async () => {
      serve({ source: WISHLIST_SOURCE as never })
      const others = api.GET.getMockImplementation()!
      api.GET.mockImplementation((path: string) =>
        path === `${SERVICES}/quality` ? Promise.resolve(fail('internal', 500)) : others(path),
      )
      renderCategories('music')
      const question = within(await screen.findByRole('region', { name: 'Which quality?' }))
      expect(await question.findByRole('button', { name: 'Try again' })).toBeTruthy()
    })

    it.each(['#sorter', '#own-services'])(
      'leads an old link to %s on to Services',
      async (hash) => {
        serve({ source: WISHLIST_SOURCE as never })
        const Where = () => <p>{useLocation().pathname + useLocation().hash}</p>
        renderWithProviders(
          <Routes>
            <Route path="/admin/media/categories/:category" element={<CategoriesPage />} />
            <Route path="*" element={<Where />} />
          </Routes>,
          { path: `/admin/media/categories/music${hash}` },
        )
        expect(await screen.findByText(`/admin/media/services${hash}`)).toBeTruthy()
      },
    )

    it('opens the music servers for a link that leads there, with the focus', async () => {
      serve({ source: WISHLIST_SOURCE as never })
      renderCategories('music?section=services#open-in')
      await screen.findByText('Open in')
      expect(document.activeElement?.id).toBe('open-in')
    })

    it("has Lidarr's own quality and folder with Lidarr", async () => {
      serve({ source: LIDARR_SOURCE as never })
      renderCategories('music')
      expect(await screen.findByRole('combobox', { name: 'Quality profile' })).toBeTruthy()
      expect(screen.getByRole('combobox', { name: 'Root folder' })).toBeTruthy()
      expect(screen.queryByRole('combobox', { name: 'Quality' })).toBeNull()
    })

    it('asks for no quality before somebody brings the albums', async () => {
      serve({ source: null })
      renderCategories('music')
      expect(await screen.findByText(/First choose who brings the albums/)).toBeTruthy()
      expect(screen.queryByRole('group', { name: 'What runs' })).toBeNull()
    })

    it('says in one line what runs and what does not, and leads to the services', async () => {
      serve({ source: WISHLIST_SOURCE as never }, [
        own('First', 'connected'),
        own('Second', 'paused'),
        own('Another', 'silent'),
        own('Tagger', 'attention', 'sorter'),
      ])
      renderCategories('music')
      await waitFor(async () =>
        expect(await runs()).toContain(
          'Needs attention: Sorter · Paused: Second · No word from: Another · Running: First, Navidrome',
        ),
      )
      expect(screen.getByRole('link', { name: 'Open services' }).getAttribute('href')).toBe(
        '/admin/media/services#own-services',
      )
    })

    it('says who brings the files when no service does', async () => {
      serve({ source: WISHLIST_SOURCE as never })
      renderCategories('music')
      await waitFor(async () => expect(await runs()).toMatch(/you add the files yourself/))
    })

    it('names Lidarr in that line, also while its writes are paused', async () => {
      const lidarr = connected(5, 'Lidarr', {
        writes: { kind: 'source', state: 'paused', automatic: false },
      })
      serve({ source: LIDARR_SOURCE as never }, [], [connected(2, 'Navidrome'), lidarr])
      renderCategories('music')
      await waitFor(async () =>
        expect(await runs()).toContain('Paused: Lidarr · Running: Navidrome'),
      )
    })

    it('keeps the rest folded up, one at a time, in the address', async () => {
      serve({ source: WISHLIST_SOURCE as never })
      renderCategories('music')
      const services = await screen.findByRole('button', { name: /^Catalogs and music servers/ })
      const quota = screen.getByRole('button', { name: /^Request quota/ })
      expect(services.getAttribute('aria-expanded')).toBe('false')
      fireEvent.click(services)
      expect(await screen.findByText('Open in')).toBeTruthy()
      fireEvent.click(quota)
      expect(quota.getAttribute('aria-expanded')).toBe('true')
      expect(services.getAttribute('aria-expanded')).toBe('false')
      fireEvent.click(quota)
      expect(quota.getAttribute('aria-expanded')).toBe('false')
    })

    it('opens what is missing for whoever has no catalog or music server yet', async () => {
      serve({ source: null, catalogs: [] })
      renderCategories('music')
      const services = await screen.findByRole('button', { name: /^Catalogs and music servers/ })
      expect(services.getAttribute('aria-expanded')).toBe('true')
    })
  })

  describe('the way out of Lidarr', () => {
    type Steps = LeavingLidarrState['steps']
    const NAMES = [
      'music_server',
      'adapters',
      'sorter',
      'wishlist',
      'first_album',
      'open_albums',
      'watched_artists',
      'remove_lidarr',
    ] as const
    const steps = (...status: Steps[number]['status'][]): Steps =>
      NAMES.map((step, i) => ({ step, status: status[i]!, blockedBy: [] }))
    const artists = { total: 5, followed: 2, left: 3, unfollowable: 0 }
    const LIDARR = { id: 5, name: 'Lidarr', open: [], artists }
    const state = (over: Partial<LeavingLidarrState>): LeavingLidarrState => ({
      steps: [],
      musicServers: ['Navidrome'],
      libraryReadAt: '2026-12-01T10:00:00Z',
      adapters: [],
      openAlbums: [],
      lidarr: [LIDARR],
      ...over,
    })
    const serve = (source: unknown, leaving: LeavingLidarrState) =>
      api.GET.mockImplementation((path: string) =>
        Promise.resolve(
          ok(
            path === '/api/v1/admin/leaving-lidarr'
              ? leaving
              : path === '/api/v1/categories'
                ? [music({ consumers: [NAVIDROME], source } as Partial<CategorySettings>)]
                : nothingAt(path),
          ),
        ),
      )
    /** Only while both bring albums: what to turn off in Lidarr. */
    const BESIDE = /^Lidarr goes on loading what it monitors/
    const card = async () => within(await screen.findByRole('region', { name: 'Leave Lidarr' }))
    const all = async () => {
      fireEvent.click((await card()).getByRole('button', { name: 'All steps' }))
      return within((await card()).getByRole('list'))
    }
    const step = (list: Awaited<ReturnType<typeof all>>, name: string) =>
      within(list.getByText(name).closest('li')!)

    it('is not there while Lidarr is the source, nor without one', async () => {
      const first = steps(
        'done',
        'not_needed',
        'not_needed',
        'open',
        'blocked',
        'blocked',
        'open',
        'blocked',
      )
      for (const source of [LIDARR_SOURCE, null]) {
        serve(source, state({ source: 'Lidarr', steps: first }))
        const { unmount } = renderCategories('music')
        await screen.findByRole('region', { name: 'Starr' })
        await waitFor(() => expect(api.GET).toHaveBeenCalledWith('/api/v1/admin/leaving-lidarr'))
        await act(() => new Promise((done) => setTimeout(done, 20)))
        expect(screen.queryByText('Leave Lidarr')).toBeNull()
        unmount()
      }
    })

    it('shows the next step with its button and how many are left', async () => {
      serve(
        WISHLIST_SOURCE,
        state({
          steps: steps('done', 'not_needed', 'open', 'done', 'done', 'open', 'open', 'blocked'),
        }),
      )
      renderCategories('music')
      const block = await card()
      expect(block.getByText('4 steps left')).toBeTruthy()
      expect(block.getByRole('heading', { level: 3 }).textContent).toBe('Sorter')
      expect(block.getByRole('link', { name: 'Go to the sorter' }).getAttribute('href')).toBe(
        '/admin/media/services#sorter',
      )
      expect(block.queryByText('Move open albums')).toBeNull()
      // What is for later waits with the steps.
      expect(block.queryByText(BESIDE)).toBeNull()
      expect(block.queryByRole('link', { name: /^Leaving Lidarr step by step/ })).toBeNull()
      await all()
      expect(block.getByText(BESIDE)).toBeTruthy()
      expect(block.getByRole('link', { name: /^Leaving Lidarr step by step/ })).toBeTruthy()
    })

    it.each([
      ['not_needed', 'not_needed', true],
      ['done', 'not_needed', false],
      ['not_needed', 'open', false],
    ] as const)(
      'says before the first album that a service or the sorter can come first (%s, %s)',
      async (adapters, sorter, said) => {
        serve(
          WISHLIST_SOURCE,
          state({ steps: steps('done', adapters, sorter, 'done', 'open', 'open', 'open', 'open') }),
        )
        renderCategories('music')
        const block = await card()
        expect(block.queryByText(/^If you like, first connect a service/) !== null).toBe(said)
        const link = block.queryByRole('link', { name: 'Open services' })
        expect(link?.getAttribute('href')).toBe(
          said ? '/admin/media/services#own-services' : undefined,
        )
        // No step of its own.
        if (said) expect(block.getByText('4 steps left')).toBeTruthy()
      },
    )

    it('has the open requests once: in the card while they are next, else at the source', async () => {
      const open = () => screen.queryAllByRole('link', { name: 'Show open requests' })
      serve(
        WISHLIST_SOURCE,
        state({ steps: steps('done', 'done', 'done', 'done', 'open', 'open', 'open', 'blocked') }),
      )
      const { unmount } = renderCategories('music')
      const block = await card()
      await screen.findByRole('region', { name: 'Starr' })
      expect(open()).toEqual([block.getByRole('link', { name: 'Show open requests' })])
      unmount()
      serve(
        WISHLIST_SOURCE,
        state({ steps: steps('done', 'done', 'done', 'done', 'done', 'done', 'open', 'blocked') }),
      )
      renderCategories('music')
      await card()
      await waitFor(() => expect(open()).toHaveLength(1))
      expect(option('Starr').getByRole('link', { name: 'Show open requests' })).toBeTruthy()
    })

    it('says what to turn off in Lidarr when removing it is next, once', async () => {
      serve(
        WISHLIST_SOURCE,
        state({ steps: steps('done', 'done', 'done', 'done', 'done', 'done', 'done', 'open') }),
      )
      renderCategories('music')
      const block = await card()
      expect(block.getByText(BESIDE)).toBeTruthy()
      expect(block.getByRole('link', { name: /^Leaving Lidarr step by step/ })).toBeTruthy()
      await all()
      expect(block.getAllByText(BESIDE)).toHaveLength(1)
    })

    it.each(['', '#open-albums'])(
      'has the open albums in their step only while another is next (%s)',
      async (hash) => {
        serve(
          WISHLIST_SOURCE,
          state({
            steps: steps('done', 'done', 'done', 'done', 'open', 'open', 'open', 'blocked'),
            openAlbums: [
              { artist: 'B', title: 'Two', service: 'Lidarr', state: 'can_move', complete: false },
            ],
          }),
        )
        const others = api.GET.getMockImplementation()!
        const offer = { to: 'wishlist', service: 'Lidarr', albums: 1, staying: 0, moving: 0 }
        api.GET.mockImplementation((path: string) =>
          path === '/api/v1/categories/{category}/source/move'
            ? Promise.resolve(ok({ ...offer, ready: true, notMoved: [] }))
            : others(path),
        )
        renderCategories(`music${hash}`)
        expect((await card()).getByRole('heading', { level: 3 }).textContent).toBe(
          'Try it with one album',
        )
        // A link to the block opens the steps.
        if (!hash) {
          await act(() => new Promise((done) => setTimeout(done, 20)))
          expect(screen.queryByRole('button', { name: 'Move 1 album' })).toBeNull()
          await all()
        }
        const list = within((await card()).getByRole('list'))
        const button = await step(list, 'Move open albums').findByRole('button', {
          name: 'Move 1 album',
        })
        expect(screen.getAllByRole('button', { name: 'Move 1 album' })).toEqual([button])
        if (hash) await waitFor(() => expect(document.activeElement?.id).toBe('open-albums'))
      },
    )

    it('has all steps on demand, each with where it is done', async () => {
      const list = steps('done', 'open', 'open', 'done', 'done', 'open', 'open', 'blocked')
      list[7]!.blockedBy = ['open_albums', 'watched_artists']
      serve(
        WISHLIST_SOURCE,
        state({
          steps: list,
          firstAlbum: { artist: 'A', title: 'One', at: '2026-12-01T10:00:00Z' },
          openAlbums: [
            { artist: 'B', title: 'Two', service: 'Lidarr', state: 'loading', complete: false },
          ],
        }),
      )
      renderCategories('music')
      const found = await all()
      const href = (name: string) => step(found, name).getByRole('link').getAttribute('href')
      expect(step(found, 'Try it with one album').getByText(/^A – One arrived/)).toBeTruthy()
      expect(href('Service that brings albums')).toBe('/admin/media/services#own-services')
      expect(step(found, 'Move open albums').queryByRole('link')).toBeNull()
      expect(step(found, 'Take over the artists').getByText(/^3 artists/)).toBeTruthy()
      const last = step(found, 'Remove Lidarr')
      expect(last.getByText('Later')).toBeTruthy()
      expect(last.getByText('First: Move open albums, Take over the artists.')).toBeTruthy()
      expect(last.queryByRole('link')).toBeNull()
    })

    it('moves the open albums right there, not in two places', async () => {
      serve(
        WISHLIST_SOURCE,
        state({
          steps: steps('done', 'done', 'done', 'done', 'done', 'open', 'done', 'blocked'),
          openAlbums: [
            { artist: 'B', title: 'Two', service: 'Lidarr', state: 'can_move', complete: false },
          ],
        }),
      )
      const others = api.GET.getMockImplementation()!
      api.GET.mockImplementation((path: string) =>
        path === '/api/v1/categories/{category}/source/move' || path.endsWith('/source/move')
          ? Promise.resolve(
              ok({
                to: 'wishlist',
                service: 'Lidarr',
                albums: 1,
                staying: 0,
                moving: 0,
                notMoved: [],
                ready: true,
              }),
            )
          : others(path),
      )
      renderCategories('music')
      const button = await (await card()).findByRole('button', { name: 'Move 1 album' })
      expect(screen.getAllByRole('button', { name: 'Move 1 album' })).toEqual([button])
      expect(document.getElementById('open-albums')).not.toBeNull()
    })

    it('stays with the open albums while they move', async () => {
      serve(
        WISHLIST_SOURCE,
        state({
          steps: steps('done', 'done', 'done', 'done', 'done', 'open', 'open', 'blocked'),
          openAlbums: [
            { artist: 'B', title: 'Two', service: 'Lidarr', state: 'moving', complete: false },
          ],
        }),
      )
      renderCategories('music')
      expect((await card()).getByRole('heading', { level: 3 }).textContent).toBe('Move open albums')
    })

    it('leaves the focus alone when the open albums change their place', async () => {
      const album = (is: 'can_move' | 'loading') =>
        state({
          steps: steps('done', 'done', 'done', 'done', 'done', 'open', 'open', 'blocked'),
          openAlbums: [
            { artist: 'B', title: 'Two', service: 'Lidarr', state: is, complete: false },
          ],
        })
      const answer = (is: 'can_move' | 'loading') => {
        serve(WISHLIST_SOURCE, album(is))
        const others = api.GET.getMockImplementation()!
        const offer = { to: 'wishlist', service: 'Lidarr', albums: 0, staying: 1, moving: 0 }
        api.GET.mockImplementation((path: string) =>
          path === '/api/v1/categories/{category}/source/move'
            ? Promise.resolve(ok({ ...offer, ready: true, notMoved: [] }))
            : others(path),
        )
      }
      answer('can_move')
      const { client } = renderCategories('music#open-albums')
      await waitFor(() => expect(document.activeElement?.id).toBe('open-albums'))
      expect((await card()).getByRole('heading', { level: 3 }).textContent).toBe('Move open albums')
      const toggle = screen.getByRole('switch', { name: 'Offer Music to members' })
      toggle.focus()
      answer('loading')
      await act(() => client.invalidateQueries())
      await waitFor(() =>
        expect(screen.getByRole('heading', { name: 'Take over the artists' })).toBeTruthy(),
      )
      // Nor do the steps open by themselves; once they are, the block is there.
      const toggleSteps = (await card()).getByRole('button', { name: 'All steps' })
      expect(toggleSteps.getAttribute('aria-expanded')).toBe('false')
      await all()
      expect(await screen.findByRole('region', { name: 'Open albums' })).toBeTruthy()
      expect(document.activeElement).toBe(toggle)
      // The other way round they stay open.
      answer('can_move')
      await act(() => client.invalidateQueries())
      await waitFor(async () =>
        expect((await card()).getByRole('heading', { level: 3 }).textContent).toBe(
          'Move open albums',
        ),
      )
      expect(document.activeElement).toBe(toggle)
    })

    it('keeps the steps open that a link opened when the next step changes', async () => {
      const at = (first: 'open' | 'done') =>
        serve(
          WISHLIST_SOURCE,
          state({
            steps: steps('done', 'done', 'done', 'done', first, 'open', 'open', 'blocked'),
            openAlbums: [
              { artist: 'B', title: 'Two', service: 'Lidarr', state: 'can_move', complete: false },
            ],
          }),
        )
      at('open')
      const { client } = renderCategories('music#open-albums')
      const toggle = (await card()).getByRole('button', { name: 'All steps' })
      expect(toggle.getAttribute('aria-expanded')).toBe('true')
      at('done')
      await act(() => client.invalidateQueries())
      await waitFor(async () =>
        expect((await card()).getByRole('heading', { level: 3 }).textContent).toBe(
          'Move open albums',
        ),
      )
      expect(toggle.getAttribute('aria-expanded')).toBe('true')
    })

    it('goes on with the artists while the open albums are still loading', async () => {
      serve(
        WISHLIST_SOURCE,
        state({
          steps: steps('done', 'done', 'done', 'done', 'done', 'open', 'open', 'blocked'),
          openAlbums: [
            { artist: 'B', title: 'Two', service: 'Lidarr', state: 'loading', complete: false },
          ],
        }),
      )
      renderCategories('music')
      expect((await card()).getByRole('heading', { level: 3 }).textContent).toBe(
        'Take over the artists',
      )
    })

    it('moves on once the artists are dealt with, and leaves their window open', async () => {
      const at = '2026-12-01T10:00:00Z'
      const end = (...last: Steps[number]['status'][]) =>
        steps('done', 'not_needed', 'not_needed', 'done', 'done', 'done', ...last)
      let leaving = state({ steps: end('open', 'blocked') })
      let list: object = {
        artists: [{ name: 'Ada', mbid: 'ada', followers: 0 }],
        fetchedAt: at,
        attemptedAt: at,
      }
      serve(WISHLIST_SOURCE, leaving)
      const others = api.GET.getMockImplementation()!
      api.GET.mockImplementation((path: string) =>
        path === '/api/v1/admin/leaving-lidarr'
          ? Promise.resolve(ok(leaving))
          : path === '/api/v1/services/{id}/watched-artists'
            ? Promise.resolve(ok(list))
            : others(path),
      )
      api.PUT.mockImplementation(() => {
        list = { ...list, settledAt: at, settledBy: 'admin' }
        leaving = state({ steps: end('done', 'open') })
        return Promise.resolve(ok(list))
      })
      renderCategories('music')
      fireEvent.click((await card()).getByRole('button', { name: 'Choose artists' }))
      fireEvent.click(await screen.findByRole('button', { name: 'Leave the rest' }))
      fireEvent.click(await screen.findByRole('button', { name: 'Leave them' }))
      // The next step has come, and the window about the last one is still there.
      await waitFor(() => expect(screen.getByText('Remove Lidarr')).toBeTruthy())
      await screen.findByRole('button', { name: 'Take back' })
      fireEvent.click(screen.getByRole('button', { name: 'Close' }))
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
      const block = await card()
      expect(block.getByText('1 step left')).toBeTruthy()
      expect(block.getByRole('link', { name: 'Open services' })).toBeTruthy()
      // The button that opened it is gone with its step.
      expect(document.activeElement).toBe(block.getByRole('heading', { level: 3 }))
    })

    it('does not call open what nobody has looked at', async () => {
      serve(
        WISHLIST_SOURCE,
        state({
          libraryReadAt: null,
          steps: steps(
            'open',
            'not_needed',
            'not_needed',
            'done',
            'open',
            'done',
            'open',
            'blocked',
          ),
          lidarr: [{ ...LIDARR, artists: { total: 0, followed: 0, left: 0, unfollowable: 0 } }],
        }),
      )
      renderCategories('music')
      const list = await all()
      expect(step(list, 'Music server').getByText('Not known')).toBeTruthy()
      expect(step(list, 'Take over the artists').getByText('Not known')).toBeTruthy()
      expect(step(list, 'Try it with one album').getByText('Open')).toBeTruthy()
    })

    it('stays while albums are left of a Lidarr that is gone, with nothing to turn off', async () => {
      serve(
        WISHLIST_SOURCE,
        state({
          lidarr: [],
          openAlbums: [{ artist: 'B', title: 'Two', state: 'can_move', complete: false }],
          steps: steps('done', 'done', 'not_needed', 'done', 'done', 'open', 'not_needed', 'done'),
        }),
      )
      renderCategories('music')
      const list = await all()
      expect((await card()).queryByText(BESIDE)).toBeNull()
      const taken = step(list, 'Take over the artists')
      expect(taken.getByText('No Lidarr is connected any more.')).toBeTruthy()
      expect(taken.queryByRole('button')).toBeNull()
      expect(step(list, 'Remove Lidarr').getByText('Done')).toBeTruthy()
    })

    it('is not there for whoever has no Lidarr', async () => {
      serve(WISHLIST_SOURCE, state({ lidarr: [], steps: steps('done', 'done', 'done', 'done') }))
      renderCategories('music')
      await screen.findByRole('region', { name: 'Starr' })
      await waitFor(() => expect(api.GET).toHaveBeenCalledWith('/api/v1/admin/leaving-lidarr'))
      expect(screen.queryByText('Leave Lidarr')).toBeNull()
    })
  })

  it('names what happens to open requests before it replaces Lidarr', async () => {
    serve(music({ consumers: [NAVIDROME], source: LIDARR_SOURCE }))
    api.PUT.mockResolvedValueOnce({
      data: undefined,
      error: {
        code: 'categories.confirm_required',
        effects: [{ kind: 'openRequestsFinish', count: 2 }],
      },
      response: new Response(null, { status: 409 }),
    })
    api.PUT.mockResolvedValueOnce(ok(music({ consumers: [NAVIDROME], source: WISHLIST_SOURCE })))
    renderCategories('music')
    await screen.findByRole('region', { name: 'Starr' })
    fireEvent.click(option('Starr').getByRole('button', { name: 'Use Starr' }))
    const dialog = within(await screen.findByRole('alertdialog'))
    expect(dialog.getByText('2 requests already sent to Lidarr keep finishing there.')).toBeTruthy()
    fireEvent.click(dialog.getByRole('button', { name: 'Use Starr' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenLastCalledWith('/api/v1/categories/{category}/source/wishlist', {
        params: { path: { category: 'music' }, query: { confirm: true } },
      }),
    )
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
  })

  const serveMove = (settings: CategorySettings, offer: Partial<SourceMove>) => {
    const full = {
      to: 'wishlist',
      service: 'Lidarr',
      albums: 0,
      staying: 0,
      moving: 0,
      ready: true,
      notMoved: [],
      ...offer,
    }
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(
        ok(
          path === '/api/v1/categories'
            ? [settings]
            : path === '/api/v1/categories/{category}/source/move'
              ? full
              : nothingAt(path),
        ),
      ),
    )
    return full
  }

  it('has Starr take the open albums over once the admin agreed', async () => {
    const settings = music({ consumers: [NAVIDROME], source: WISHLIST_SOURCE })
    const offer = serveMove(settings, { albums: 3, staying: 1 })
    api.POST.mockResolvedValue(ok({ ...offer, albums: 0, moving: 3 }))
    renderCategories('music')
    const open = within(await screen.findByRole('region', { name: 'Open albums' }))
    expect(open.getByText('3 open albums still wait at Lidarr.')).toBeTruthy()
    expect(open.getByText(/1 more stays with Lidarr/)).toBeTruthy()
    fireEvent.click(open.getByRole('button', { name: 'Move 3 albums' }))
    const dialog = within(await screen.findByRole('alertdialog'))
    expect(dialog.getByText('Have Starr take over 3 open albums?')).toBeTruthy()
    expect(api.POST).not.toHaveBeenCalled()
    fireEvent.click(dialog.getByRole('button', { name: 'Move 3 albums' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/categories/{category}/source/move', {
        params: { path: { category: 'music' } },
      }),
    )
  })

  it('does not promise to switch anything off at a source that was removed', async () => {
    const settings = music({ consumers: [NAVIDROME], source: WISHLIST_SOURCE })
    const offer = serveMove(settings, { service: null, albums: 2 })
    api.POST.mockResolvedValue(ok({ ...offer, albums: 0, moving: 2 }))
    renderCategories('music')
    const open = within(await screen.findByRole('region', { name: 'Open albums' }))
    fireEvent.click(open.getByRole('button', { name: 'Move 2 albums' }))
    const dialog = within(await screen.findByRole('alertdialog'))
    expect(dialog.getByText(/can't turn off anything there any more/)).toBeTruthy()
    expect(dialog.queryByText(/Starr stops monitoring/)).toBeNull()
    fireEvent.click(dialog.getByRole('button', { name: 'Move 2 albums' }))
    expect(await open.findByText('Starr is taking over 2 albums.')).toBeTruthy()
  })

  it('names the albums that stayed and why', async () => {
    serveMove(music({ consumers: [NAVIDROME], source: WISHLIST_SOURCE }), {
      albums: 2,
      notMoved: [
        { artist: 'A', title: 'One', code: 'writes_paused', at: '2026-12-26T12:00:00Z' },
        {
          artist: 'B',
          title: 'Two',
          code: 'transient',
          detail: 'connection refused',
          at: '2026-12-26T12:00:00Z',
        },
      ],
    })
    renderCategories('music')
    const open = within(await screen.findByRole('region', { name: 'Open albums' }))
    expect(open.getByText(/paused/).parentElement?.textContent).toMatch(/A – One/)
    // A service that does not answer: Starr's own sentence, not the raw error.
    expect(open.getByText(/^Starr could not reach the service/).parentElement?.textContent).toMatch(
      /B – Two/,
    )
    expect(open.queryByText('connection refused')).toBeNull()
  })

  it('has a sentence for an error it does not know', async () => {
    serveMove(music({ consumers: [NAVIDROME], source: WISHLIST_SOURCE }), {
      albums: 1,
      notMoved: [
        { artist: 'A', title: 'One', code: 'new_code', detail: 'raw', at: '2026-12-26T12:00:00Z' },
      ],
    })
    renderCategories('music')
    const open = within(await screen.findByRole('region', { name: 'Open albums' }))
    expect(open.getByText(/^The service answered in an unexpected way/)).toBeTruthy()
  })

  it('says what is missing before albums can move to Lidarr', async () => {
    serveMove(music({ consumers: [NAVIDROME], source: LIDARR_SOURCE }), {
      to: 'service',
      albums: 1,
      ready: false,
    })
    renderCategories('music')
    const open = within(await screen.findByRole('region', { name: 'Open albums' }))
    expect(open.getByRole('button', { name: 'Move 1 album' })).toHaveProperty('disabled', true)
    expect(open.getByText(/First choose the quality profile/)).toBeTruthy()
  })

  it.each([
    ['wishlist', WISHLIST_SOURCE, '2 open albums are still with Lidarr'],
    ['service', LIDARR_SOURCE, '2 open albums stay with Starr'],
  ] as const)('says why albums stay when none can move (to the %s)', async (to, source, text) => {
    serveMove(music({ consumers: [NAVIDROME], source }), { to, staying: 2 })
    renderCategories('music')
    const open = within(await screen.findByRole('region', { name: 'Open albums' }))
    expect(open.getByRole('status').textContent).toContain(text)
    expect(open.queryByText(/more stay/)).toBeNull()
    expect(open.queryByRole('button')).toBeNull()
  })

  it('shows nothing while no album is open elsewhere', async () => {
    serveMove(music({ consumers: [NAVIDROME], source: WISHLIST_SOURCE }), {})
    renderCategories('music')
    await screen.findByRole('region', { name: 'Starr' })
    await waitFor(() =>
      expect(api.GET).toHaveBeenCalledWith(
        '/api/v1/categories/{category}/source/move',
        expect.anything(),
      ),
    )
    expect(screen.queryByRole('region', { name: 'Open albums' })).toBeNull()
  })

  it('scrolls to the block for a link that leads there', async () => {
    const scroll = vi.fn()
    HTMLElement.prototype.scrollIntoView = scroll
    try {
      serveMove(music({ consumers: [NAVIDROME], source: WISHLIST_SOURCE }), { albums: 1 })
      renderCategories('music#open-albums')
      const block = await screen.findByRole('region', { name: 'Open albums' })
      await waitFor(() => expect(scroll.mock.contexts).toContain(block))
    } finally {
      delete (HTMLElement.prototype as { scrollIntoView?: unknown }).scrollIntoView
    }
  })

  it.each([
    ['without a source', null, 'submitted', false],
    ['with Lidarr to move them to', LIDARR_SOURCE, 'submitted', true],
    ['with albums that are partly there', LIDARR_SOURCE, 'partially_available', false],
  ])('warns before the last music server goes, %s', async (_, source, state, movable) => {
    const settings = music({ consumers: [NAVIDROME], source })
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(
        ok(
          path === '/api/v1/categories'
            ? [settings]
            : path === '/api/v1/admin/wishlist'
              ? [{ id: 1, state, requests: [] }]
              : nothingAt(path),
        ),
      ),
    )
    renderCategories('music')
    fireEvent.click(await screen.findByRole('button', { name: /Remove Navidrome/ }))
    const dialog = within(await screen.findByRole('alertdialog'))
    expect(await dialog.findByText(/Music requests are still open/)).toBeTruthy()
    expect(dialog.queryByText(/You can move them to Lidarr first/) !== null).toBe(movable)
  })
})

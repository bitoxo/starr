import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { CategorySettings, SourceMove } from '@/api/categories'
import { docsLinks } from '@/test/docs'
import { ok, renderWithProviders } from '@/test/render'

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
    const musicTabs = await screen.findByRole('tablist', { name: 'Music settings' })
    fireEvent.click(within(musicTabs).getByRole('tab', { name: 'Discover' }))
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
    const tabs = await screen.findByRole('tablist', { name: 'Music settings' })
    fireEvent.click(within(tabs).getByRole('tab', { name: 'Source' }))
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
    // Every category can be selected.
    for (const tab of screen.getAllByRole('tab')) expect(tab).toHaveProperty('disabled', false)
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
    renderCategories('music')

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
    const tabs = await screen.findByRole('tablist', { name: 'Category' })
    expect(
      within(tabs)
        .getAllByRole('tab')
        .map((tab) => tab.textContent),
    ).toEqual(['Movies', 'Podcasts', 'Audiobooks'])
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
      Promise.resolve(ok(path === '/api/v1/categories' ? [settings] : [])),
    )
  const option = (name: string) => within(screen.getByRole('region', { name }))

  beforeEach(() => {
    api.PUT.mockReset()
  })

  it('offers Lidarr and the wishlist with what each means, and sets the wishlist', async () => {
    serve(music({ consumers: [NAVIDROME], requestsReady: false }))
    api.PUT.mockResolvedValue(ok(music({ consumers: [NAVIDROME], source: WISHLIST_SOURCE })))
    renderCategories('music')
    await screen.findByRole('region', { name: 'Wishlist' })
    expect(option('Lidarr').getByText(/searches for approved albums/)).toBeTruthy()
    expect(option('Lidarr').getByText(/first add Lidarr under Services/)).toBeTruthy()
    expect(option('Wishlist').getByText(/You add your own files/)).toBeTruthy()
    expect(screen.getByText(/open requests stay with the source/)).toBeTruthy()
    fireEvent.click(option('Wishlist').getByRole('button', { name: 'Use the wishlist' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/categories/{category}/source/wishlist', {
        params: { path: { category: 'music' }, query: undefined },
      }),
    )
    expect(await option('Wishlist').findByText('In use')).toBeTruthy()
    expect(docsLinks(screen.getByRole('region', { name: 'Wishlist' }))).toEqual([
      '/music-without-lidarr/',
      '/own-service/',
    ])
  })

  it('needs a music server and says so', async () => {
    serve(music({ consumers: [], requestsReady: false }))
    renderCategories('music')
    await screen.findByRole('region', { name: 'Wishlist' })
    const button = option('Wishlist').getByRole('button', { name: 'Use the wishlist' })
    expect(button).toHaveProperty('disabled', true)
    const reason = document.getElementById(button.getAttribute('aria-describedby') as string)
    expect(reason?.textContent).toMatch(/First add the music server/)
  })

  it('asks for nothing Lidarr needs, and never shows the name of its row', async () => {
    serve(music({ consumers: [NAVIDROME], source: WISHLIST_SOURCE }))
    renderCategories('music')
    await screen.findByRole('region', { name: 'Wishlist' })
    expect(
      option('Wishlist').getByRole('link', { name: 'Open wishlist' }).getAttribute('href'),
    ).toBe('/admin/wishlist')
    const tabs = within(screen.getByRole('tablist', { name: 'Music settings' }))
    expect(tabs.queryByRole('tab', { name: 'Source' })).toBeNull()
    expect(document.body.textContent).not.toMatch(
      /Starr wishlist|quality profile|root folder|Requests closed|Lidarr gets exactly/i,
    )
  })

  describe('the services the admin runs', () => {
    const SERVICES = '/api/v1/admin/acquisition-services'
    const service = (id: number, name: string, patch: object = {}) => ({
      id,
      name,
      role: 'adapter',
      state: 'connected',
      keyCreatedAt: '2026-12-01T10:00:00Z',
      lastUsedAt: '2026-12-02T10:00:00Z',
      orders: 0,
      ...patch,
    })
    const serve = (source: unknown, services: unknown[] | null) =>
      api.GET.mockImplementation((path: string) =>
        Promise.resolve(
          path === SERVICES && !services
            ? { data: undefined, error: { code: 'internal' }, response: { status: 500 } }
            : ok(
                path === SERVICES
                  ? services
                  : path === `${SERVICES}/quality`
                    ? { quality: 'best' }
                    : path === '/api/v1/categories'
                      ? [music({ consumers: [NAVIDROME], source } as Partial<CategorySettings>)]
                      : [],
              ),
        ),
      )
    const section = async () =>
      within(await screen.findByRole('region', { name: 'Services you run' }))
    const row = async (name: string) => within((await section()).getByRole('listitem', { name }))
    const choose = async (name: string, action: string) => {
      const more = (await row(name)).getByRole('button', { name: `More for ${name}` })
      fireEvent.keyDown(more, { key: 'Enter' })
      fireEvent.click(await screen.findByRole('menuitem', { name: action }))
    }

    it('adds one by name and shows its key once', async () => {
      serve(WISHLIST_SOURCE, [])
      api.POST.mockResolvedValue(ok({ id: 1, key: 'one-time-key' }))
      renderCategories('music')
      expect((await section()).queryByText(/acquisition\/wanted/)).toBeNull()
      fireEvent.click((await section()).getByRole('button', { name: 'Add a service' }))
      const ask = within(await screen.findByRole('dialog'))
      fireEvent.click(ask.getByRole('button', { name: 'Create key' }))
      expect(api.POST).not.toHaveBeenCalled()
      fireEvent.change(ask.getByRole('textbox', { name: /Name/ }), { target: { value: ' First ' } })
      fireEvent.click(ask.getByRole('button', { name: 'Create key' }))
      expect(await screen.findByText('one-time-key')).toBeTruthy()
      expect(api.POST).toHaveBeenCalledWith(SERVICES, { body: { name: 'First', role: 'adapter' } })
      expect(screen.getByText(/\/api\/v1\/acquisition\/wanted$/)).toBeTruthy()
      fireEvent.click(screen.getByRole('button', { name: 'Done' }))
      await waitFor(() => expect(document.body.textContent).not.toContain('one-time-key'))
    })

    it('shows how each one is, and the address at any time', async () => {
      serve(WISHLIST_SOURCE, [
        service(1, 'First', { orders: 2, version: '1.4' }),
        service(2, 'Second', { state: 'attention', message: '<b>login</b> expired' }),
        service(3, 'Sorter', { role: 'sorter', state: 'new', lastUsedAt: null }),
      ])
      renderCategories('music')
      const first = await row('First')
      expect(first.getByText('Connected')).toBeTruthy()
      expect(first.getByText(/Last call .* · 2 albums · Version 1\.4/)).toBeTruthy()
      const second = await row('Second')
      expect(second.getByText('Needs attention')).toBeTruthy()
      expect(second.getByText('<b>login</b> expired')).toBeTruthy()
      const sorter = await row('Sorter')
      expect(sorter.getByText(/Tags and sorts/)).toBeTruthy()
      expect(sorter.queryByRole('button', { name: /Move/ })).toBeNull()
      expect((await section()).getByText(/\/api\/v1\/acquisition\/wanted$/)).toBeTruthy()
    })

    it('puts them in another order', async () => {
      serve(WISHLIST_SOURCE, [service(1, 'First'), service(2, 'Second'), service(3, 'Third')])
      api.PUT.mockResolvedValue(ok(undefined))
      renderCategories('music')
      const up = (await row('First')).getByRole<HTMLButtonElement>('button', {
        name: 'Move First up',
      })
      expect(up.disabled).toBe(true)
      fireEvent.click((await row('Third')).getByRole('button', { name: 'Move Third up' }))
      await waitFor(() =>
        expect(api.PUT).toHaveBeenCalledWith(`${SERVICES}/order`, { body: { ids: [1, 3, 2] } }),
      )
    })

    it('pauses at once and asks before it removes', async () => {
      serve(WISHLIST_SOURCE, [service(1, 'First')])
      api.PATCH.mockResolvedValue(ok(undefined))
      api.DELETE.mockResolvedValue(ok(undefined))
      renderCategories('music')
      const params = { path: { id: 1 } }
      await choose('First', 'Pause')
      await waitFor(() =>
        expect(api.PATCH).toHaveBeenCalledWith(`${SERVICES}/{id}`, {
          params,
          body: { paused: true },
        }),
      )
      await choose('First', 'Remove')
      const confirm = within(await screen.findByRole('alertdialog'))
      expect(api.DELETE).not.toHaveBeenCalled()
      fireEvent.click(confirm.getByRole('button', { name: 'Remove' }))
      await waitFor(() => expect(api.DELETE).toHaveBeenCalledWith(`${SERVICES}/{id}`, { params }))
    })

    it('tells them in which quality music is wanted', async () => {
      serve(WISHLIST_SOURCE, [service(1, 'First')])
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

    it('says so when it cannot tell which there are', async () => {
      serve(WISHLIST_SOURCE, null)
      renderCategories('music')
      expect(await screen.findByText(/can't say right now/)).toBeTruthy()
      serve(WISHLIST_SOURCE, [service(1, 'First')])
      fireEvent.click(option('Wishlist').getByRole('button', { name: 'Try again' }))
      expect((await row('First')).getByText('Connected')).toBeTruthy()
    })

    it('is offered with the wishlist only, but one that is left stays removable', async () => {
      serve(LIDARR_SOURCE, [])
      const first = renderCategories('music')
      await screen.findByRole('region', { name: 'Wishlist' })
      await waitFor(() => expect(api.GET).toHaveBeenCalledWith(SERVICES))
      expect(screen.queryByRole('region', { name: 'Services you run' })).toBeNull()
      first.unmount()

      serve(LIDARR_SOURCE, [service(1, 'First')])
      renderCategories('music')
      expect((await section()).getByText(/still get the albums that are left/)).toBeTruthy()
      expect(docsLinks().filter((page) => page === '/own-service/')).toHaveLength(1)
      expect((await row('First')).getByRole('button', { name: 'More for First' })).toBeTruthy()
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
    await screen.findByRole('region', { name: 'Wishlist' })
    fireEvent.click(option('Wishlist').getByRole('button', { name: 'Use the wishlist' }))
    const dialog = within(await screen.findByRole('alertdialog'))
    expect(dialog.getByText('2 requests already sent to Lidarr keep finishing there.')).toBeTruthy()
    fireEvent.click(dialog.getByRole('button', { name: 'Use the wishlist' }))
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
              : [],
        ),
      ),
    )
    return full
  }

  it('moves the open albums to the wishlist once the admin agreed', async () => {
    const settings = music({ consumers: [NAVIDROME], source: WISHLIST_SOURCE })
    const offer = serveMove(settings, { albums: 3, staying: 1 })
    api.POST.mockResolvedValue(ok({ ...offer, albums: 0, moving: 3 }))
    renderCategories('music')
    const open = within(await screen.findByRole('region', { name: 'Open albums' }))
    expect(open.getByText('3 open albums still wait at Lidarr.')).toBeTruthy()
    expect(open.getByText(/1 more stays with Lidarr/)).toBeTruthy()
    fireEvent.click(open.getByRole('button', { name: 'Move 3 albums' }))
    const dialog = within(await screen.findByRole('alertdialog'))
    expect(dialog.getByText('Move 3 open albums to the wishlist?')).toBeTruthy()
    expect(api.POST).not.toHaveBeenCalled()
    fireEvent.click(dialog.getByRole('button', { name: 'Move 3 albums' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/categories/{category}/source/move', {
        params: { path: { category: 'music' } },
      }),
    )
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
    ['service', LIDARR_SOURCE, '2 open albums stay on the list'],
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
    await screen.findByRole('region', { name: 'Wishlist' })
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
              : [],
        ),
      ),
    )
    renderCategories('music')
    fireEvent.click(await screen.findByRole('button', { name: /Remove Navidrome/ }))
    const dialog = within(await screen.findByRole('alertdialog'))
    expect(await dialog.findByText(/Albums are still on the wishlist/)).toBeTruthy()
    expect(dialog.queryByText(/You can move them to Lidarr first/) !== null).toBe(movable)
  })
})

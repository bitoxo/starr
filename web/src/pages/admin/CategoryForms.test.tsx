import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { toast } from 'sonner'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { type CategorySettings, useCategories } from '@/api/categories'
import { fail, ok, renderWithProviders } from '@/test/render'

import {
  ContentLanguageForm,
  TrailerPlayerSwitch,
  MusicRelevanceEditor,
  PodcastRelevanceEditor,
  RelevanceEditor,
  SourceSettingsForm,
} from './CategoryForms'

const api = vi.hoisted(() => ({
  GET: vi.fn(),
  POST: vi.fn(),
  PUT: vi.fn(),
  PATCH: vi.fn(),
  DELETE: vi.fn(),
}))
vi.mock('@/api/client', () => ({ api }))

const REFERENCE = {
  languages: [
    { code: 'en', name: 'English' },
    { code: 'ko', name: 'Korean' },
  ],
  countries: [
    { code: 'CH', name: 'Switzerland' },
    { code: 'DE', name: 'Germany' },
  ],
  providerRegions: [{ code: 'CH', name: 'Switzerland' }],
  genres: [
    { kind: 'series', id: 10767, name: 'Talk' },
    { kind: 'series', id: 18, name: 'Drama' },
    { kind: 'movie', id: 27, name: 'Horror' },
  ],
}

const CATALOG: CategorySettings['catalogs'][number] = {
  id: 7,
  serviceId: 3,
  serviceName: 'TMDB',
  adapterType: 'tmdb',
  isDefault: true,
  relevance: null,
}

const SERIES_DEFAULTS = {
  originalLanguages: [],
  providerRegion: null,
  providers: [],
  releaseRegion: null,
  excludedGenres: [10767],
}

function settingsWith(relevance: unknown): CategorySettings {
  return {
    category: 'series',
    enabled: true,
    requestFlow: true,
    catalogFlow: true,
    sourceFlow: true,
    discoverReady: relevance !== null,
    requestsReady: false,
    musicbrainzNeeded: false,
    catalogs: [
      { ...CATALOG, relevance: relevance as CategorySettings['catalogs'][0]['relevance'] },
    ],
    source: null,
    consumers: [],
    defaultRelevance: SERIES_DEFAULTS,
  }
}

/** The button named `name`, once it can be used. */
async function enabledButton(name: string) {
  const button = await screen.findByRole('button', { name })
  await waitFor(() => expect((button as HTMLButtonElement).disabled).toBe(false))
  return button
}

function routeGet(path: string) {
  if (path === '/api/v1/services/{id}/catalog/reference') return Promise.resolve(ok(REFERENCE))
  if (path === '/api/v1/services/{id}/catalog/providers') {
    return Promise.resolve(ok([{ id: 8, name: 'Netflix', logo: 'netflix.png' }]))
  }
  throw new Error(`unexpected GET ${path}`)
}

describe('relevance editor', () => {
  beforeEach(() => {
    api.GET.mockReset().mockImplementation(routeGet)
    api.POST.mockReset().mockResolvedValue(
      ok([
        { id: '496243', title: 'Parasite', year: 2019, originalLanguage: 'ko', poster: 'p.jpg' },
      ]),
    )
    api.PUT.mockReset()
  })

  it('starts from the series defaults and saves the edited relevance', async () => {
    // The server answers with what it stored: the relevance as sent.
    api.PUT.mockImplementationOnce((_path: string, init: { body: unknown }) =>
      Promise.resolve(ok(settingsWith(init.body))),
    )
    renderWithProviders(
      <RelevanceEditor
        category="series"
        kind="series"
        catalog={CATALOG}
        defaults={SERIES_DEFAULTS}
      />,
    )
    // Talk is hidden by default for series.
    const talk = await screen.findByRole('button', { name: 'Talk' })
    expect(talk.getAttribute('aria-pressed')).toBe('true')
    fireEvent.click(screen.getByRole('button', { name: 'Drama' }))

    fireEvent.click(await enabledButton('Original languages'))
    fireEvent.click(await screen.findByRole('option', { name: /Korean/ }))
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' })
    fireEvent.change(screen.getByLabelText('Release region'), { target: { value: 'CH' } })
    fireEvent.change(screen.getByLabelText('Streaming region'), { target: { value: 'CH' } })
    fireEvent.click(await enabledButton('Streaming services'))
    fireEvent.click(await screen.findByRole('option', { name: /Netflix/ }))

    fireEvent.click(await enabledButton('Save and turn on Discover'))
    await waitFor(() => expect(api.PUT).toHaveBeenCalled())
    expect(api.PUT).toHaveBeenCalledWith('/api/v1/categories/{category}/roles/{id}/relevance', {
      params: { path: { category: 'series', id: 7 } },
      body: {
        originalLanguages: ['ko'],
        providerRegion: 'CH',
        providers: [8],
        releaseRegion: 'CH',
        excludedGenres: [10767, 18],
      },
    })
    // Provider logos come through Starr's image proxy, never from TMDB.
    const logo = document.querySelector('img[src*="netflix.png"]')
    expect(logo?.getAttribute('src')).toBe('/api/v1/images/tmdb/w45/netflix.png')
  })

  it('shows why the server refused the relevance', async () => {
    api.PUT.mockResolvedValueOnce(fail('validation.relevance_language', 422))
    renderWithProviders(
      <RelevanceEditor
        category="series"
        kind="series"
        catalog={{ ...CATALOG, relevance: SERIES_DEFAULTS }}
        defaults={SERIES_DEFAULTS}
      />,
    )
    fireEvent.click(await enabledButton('Save relevance'))
    expect((await screen.findByRole('alert')).textContent).toContain("isn't in TMDB's list")
  })

  it('previews the Trending lane with the relevance being edited', async () => {
    renderWithProviders(
      <RelevanceEditor
        category="series"
        kind="series"
        catalog={CATALOG}
        defaults={SERIES_DEFAULTS}
      />,
    )
    const lane = await screen.findByRole('list', { name: 'Trending preview' })
    await within(lane).findByText('Parasite')
    expect(lane.querySelector('img')?.getAttribute('src')).toBe('/api/v1/images/tmdb/w342/p.jpg')
    fireEvent.click(await enabledButton('Original languages'))
    fireEvent.click(await screen.findByRole('option', { name: /Korean/ }))
    await waitFor(
      () =>
        expect(api.POST).toHaveBeenLastCalledWith('/api/v1/services/{id}/catalog/preview', {
          params: { path: { id: 3 } },
          body: {
            kind: 'series',
            relevance: { ...SERIES_DEFAULTS, originalLanguages: ['ko'] },
          },
        }),
      { timeout: 2_000 },
    )
  })
})

describe('music relevance', () => {
  const MUSICBRAINZ: CategorySettings['catalogs'][number] = {
    ...CATALOG,
    serviceName: 'MusicBrainz',
    adapterType: 'musicbrainz',
  }
  const MUSIC_DEFAULTS = {
    ...SERIES_DEFAULTS,
    excludedGenres: [],
    releaseTypes: ['album' as const, 'ep' as const],
    excludedSecondaryTypes: ['live' as const],
  }
  /** Music's settings as the server answers them, with `catalog`. */
  const musicSettings = (catalog: CategorySettings['catalogs'][number]): CategorySettings => ({
    ...settingsWith(null),
    category: 'music',
    discoverReady: true,
    catalogs: [catalog],
    defaultRelevance: MUSIC_DEFAULTS,
  })

  beforeEach(() => {
    api.GET.mockReset()
    api.POST.mockReset().mockResolvedValue(
      ok([{ kind: 'album', id: 'deezer:9010', title: 'Placeholder Chart Album', year: null }]),
    )
    api.PUT.mockReset()
  })

  /** The editor as the page renders it: from the categories the server last answered. */
  function MusicPage() {
    const { data } = useCategories()
    const catalog = data?.find((c) => c.category === 'music')?.catalogs[0]
    return catalog ? (
      <MusicRelevanceEditor category="music" catalog={catalog} defaults={MUSIC_DEFAULTS} />
    ) : null
  }

  it('is saved, not dirty, after adding Singles (the server keeps its own order)', async () => {
    const saved = { ...MUSICBRAINZ, relevance: MUSIC_DEFAULTS }
    api.GET.mockResolvedValue(ok([musicSettings(saved)]))
    // The server sorts the types: album, single, ep.
    const answer = {
      ...MUSIC_DEFAULTS,
      releaseTypes: ['album' as const, 'single' as const, 'ep' as const],
    }
    api.PUT.mockResolvedValueOnce(ok(musicSettings({ ...saved, relevance: answer })))
    renderWithProviders(<MusicPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Singles' }))
    expect(screen.getByRole('button', { name: 'Discard changes' })).toBeTruthy()
    fireEvent.click(await enabledButton('Save relevance'))
    await waitFor(() => expect(api.PUT).toHaveBeenCalled())
    expect(api.PUT.mock.calls[0][1].body.releaseTypes).toEqual(['album', 'ep', 'single'])
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: 'Discard changes' })).toBeNull(),
    )
    expect(screen.getByRole('button', { name: 'Singles' }).getAttribute('aria-pressed')).toBe(
      'true',
    )
  })

  it('keeps an edit made while saving', async () => {
    const saved = { ...MUSICBRAINZ, relevance: MUSIC_DEFAULTS }
    api.GET.mockResolvedValue(ok([musicSettings(saved)]))
    let answer: (value: unknown) => void = () => {}
    api.PUT.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)))
    renderWithProviders(<MusicPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Singles' }))
    fireEvent.click(await enabledButton('Save relevance'))
    await waitFor(() => expect(api.PUT).toHaveBeenCalled())
    // Live is shown again while the save is on its way.
    fireEvent.click(screen.getByRole('button', { name: 'Live' }))
    answer(
      ok(
        musicSettings({
          ...saved,
          relevance: { ...MUSIC_DEFAULTS, releaseTypes: ['album', 'single', 'ep'] },
        }),
      ),
    )
    await waitFor(() => expect(api.PUT).toHaveBeenCalledTimes(1))
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Save relevance' }).hasAttribute('disabled')).toBe(
        false,
      ),
    )
    expect(screen.getByRole('button', { name: 'Live' }).getAttribute('aria-pressed')).toBe('false')
    expect(screen.getByRole('button', { name: 'Discard changes' })).toBeTruthy()
  })

  it('is not dirty when a type is taken out and put back in another order', async () => {
    const saved = {
      ...MUSICBRAINZ,
      relevance: {
        ...MUSIC_DEFAULTS,
        releaseTypes: ['album' as const, 'single' as const, 'ep' as const],
      },
    }
    renderWithProviders(
      <MusicRelevanceEditor category="music" catalog={saved} defaults={MUSIC_DEFAULTS} />,
    )
    const singles = await screen.findByRole('button', { name: 'Singles' })
    fireEvent.click(singles)
    fireEvent.click(singles)
    expect(screen.queryByRole('button', { name: 'Discard changes' })).toBeNull()
  })

  it("previews Deezer's charts for a Deezer catalog, filtered by the types", async () => {
    const deezer = {
      ...CATALOG,
      serviceId: 11,
      serviceName: 'Deezer',
      adapterType: 'deezer',
      relevance: MUSIC_DEFAULTS,
    }
    renderWithProviders(
      <MusicRelevanceEditor category="music" catalog={deezer} defaults={MUSIC_DEFAULTS} />,
    )
    const lane = await screen.findByRole('list', { name: 'Charts preview' })
    await within(lane).findAllByText('Placeholder Chart Album')
    expect(screen.getByText(/Kids count as audio dramas/)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Singles' }))
    // The charts follow the types being edited, as Discover follows the saved ones.
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/services/{id}/catalog/preview', {
        params: { path: { id: 11 } },
        body: {
          kind: 'album',
          relevance: {
            releaseTypes: [...(MUSIC_DEFAULTS.releaseTypes ?? []), 'single'],
            excludedSecondaryTypes: MUSIC_DEFAULTS.excludedSecondaryTypes,
          },
        },
      }),
    )
  })
})

const LISTS = {
  qualityProfiles: [
    { id: 1, name: 'Any' },
    { id: 4, name: 'HD-1080p' },
  ],
  rootFolders: [
    { path: '/movies/', accessible: true, freeSpaceBytes: 1_200_000_000_000 },
    { path: '/offline/', accessible: false, freeSpaceBytes: null },
  ],
  metadataProfiles: [],
  libraries: [],
  fetchedAt: '2026-11-01T12:00:00Z',
  error: null,
  attemptedAt: '2026-11-01T12:00:00Z',
}

const SOURCE = {
  id: 9,
  serviceId: 5,
  serviceName: 'Radarr',
  adapterType: 'radarr',
  settings: { qualityProfileId: null, rootFolderPath: null, minimumAvailability: null },
}

describe('podcast relevance (the directory country)', () => {
  const DIRECTORY: CategorySettings['catalogs'][number] = {
    ...CATALOG,
    serviceName: 'Apple Podcasts',
    adapterType: 'itunes',
  }
  const DEFAULTS = { ...SERIES_DEFAULTS, excludedGenres: [], country: 'US' }

  beforeEach(() => {
    api.GET.mockReset().mockImplementation((path: string) =>
      path === '/api/v1/services/{id}/catalog/reference'
        ? Promise.resolve(
            ok({
              languages: [],
              countries: [
                { code: 'GB', name: 'United Kingdom' },
                { code: 'US', name: 'United States' },
              ],
              providerRegions: [],
              genres: [],
            }),
          )
        : Promise.reject(new Error(`unexpected GET ${path}`)),
    )
    api.POST.mockReset()
    api.PUT.mockReset()
  })

  it('starts at the United States and saves the chosen country only', async () => {
    api.PUT.mockResolvedValueOnce(ok(settingsWith(DEFAULTS)))
    renderWithProviders(
      <PodcastRelevanceEditor category="podcasts" catalog={DIRECTORY} defaults={DEFAULTS} />,
    )
    const country = await screen.findByLabelText('Country')
    await waitFor(() => expect((country as HTMLSelectElement).value).toBe('US'))
    fireEvent.change(country, { target: { value: 'GB' } })
    fireEvent.click(await enabledButton('Save and turn on Discover'))
    await waitFor(() => expect(api.PUT).toHaveBeenCalled())
    expect(api.PUT).toHaveBeenCalledWith('/api/v1/categories/{category}/roles/{id}/relevance', {
      params: { path: { category: 'podcasts', id: 7 } },
      body: { ...SERIES_DEFAULTS, excludedGenres: [], country: 'GB' },
    })
    // No preview: the chart is not asked for while editing.
    expect(api.POST).not.toHaveBeenCalled()
  })

  it('shows why the server refused the country', async () => {
    api.PUT.mockResolvedValueOnce(fail('validation.relevance_country', 422))
    renderWithProviders(
      <PodcastRelevanceEditor
        category="podcasts"
        catalog={{ ...DIRECTORY, relevance: DEFAULTS }}
        defaults={DEFAULTS}
      />,
    )
    fireEvent.click(await enabledButton('Save relevance'))
    expect((await screen.findByRole('alert')).textContent).toContain('Pick a country')
  })
})

describe('source settings', () => {
  beforeEach(() => {
    api.GET.mockReset().mockResolvedValue(ok(LISTS))
    api.POST.mockReset().mockResolvedValue(ok({ jobId: 1 }, 202))
    api.PUT.mockReset()
  })

  it('reads the lists fresh and saves profile, folder and minimum availability', async () => {
    api.PUT.mockResolvedValueOnce(ok({}))
    renderWithProviders(
      <SourceSettingsForm category="movies" source={SOURCE} requestsReady={false} />,
    )
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/services/{id}/source-lists/refresh', {
        params: { path: { id: 5 } },
      }),
    )
    const profile = await screen.findByLabelText('Quality profile')
    await within(profile).findByRole('option', { name: 'HD-1080p' })
    fireEvent.change(profile, { target: { value: '4' } })
    const folder = screen.getByLabelText('Root folder')
    // An unreachable folder can't be picked.
    const offline = within(folder).getByRole('option', { name: /offline/ }) as HTMLOptionElement
    expect(offline.disabled).toBe(true)
    fireEvent.change(folder, { target: { value: '/movies/' } })
    fireEvent.change(screen.getByLabelText('Minimum availability'), {
      target: { value: 'inCinemas' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Save source settings' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/categories/{category}/source/settings', {
        params: { path: { category: 'movies' } },
        body: { qualityProfileId: 4, rootFolderPath: '/movies/', minimumAvailability: 'inCinemas' },
      }),
    )
  })

  it('has no minimum availability for series', async () => {
    api.PUT.mockResolvedValueOnce(ok({}))
    renderWithProviders(
      <SourceSettingsForm
        category="series"
        source={{ ...SOURCE, adapterType: 'sonarr' }}
        requestsReady={false}
      />,
    )
    const profile = await screen.findByLabelText('Quality profile')
    await within(profile).findByRole('option', { name: 'HD-1080p' })
    expect(screen.queryByLabelText('Minimum availability')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Save source settings' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/categories/{category}/source/settings', {
        params: { path: { category: 'series' } },
        body: { qualityProfileId: null, rootFolderPath: null, minimumAvailability: null },
      }),
    )
  })

  it('preselects the only profile and the only reachable root folder of the fresh read', async () => {
    // The stored lists offer two profiles; the fresh read only one.
    api.GET.mockReset()
      .mockResolvedValueOnce(ok(LISTS))
      .mockResolvedValue(
        ok({
          ...LISTS,
          qualityProfiles: [{ id: 6, name: 'HD-720p' }],
          attemptedAt: '2026-11-02T12:00:00Z',
        }),
      )
    renderWithProviders(
      <SourceSettingsForm category="series" source={SOURCE} requestsReady={false} />,
    )
    const profile = (await screen.findByLabelText('Quality profile')) as HTMLSelectElement
    // The fresh read arrives with the next poll.
    await waitFor(() => expect(profile.value).toBe('6'), { timeout: 3_000 })
    expect((screen.getByLabelText('Root folder') as HTMLSelectElement).value).toBe('/movies/')
  })

  it('never replaces a saved choice', async () => {
    const single = {
      ...LISTS,
      qualityProfiles: [{ id: 6, name: 'HD-720p' }],
      rootFolders: [{ path: '/tv/', accessible: true, freeSpaceBytes: null }],
    }
    api.GET.mockReset()
      .mockResolvedValueOnce(ok(single))
      .mockResolvedValue(ok({ ...single, attemptedAt: '2026-11-02T12:00:00Z' }))
    renderWithProviders(
      <SourceSettingsForm
        category="series"
        source={{
          ...SOURCE,
          settings: { qualityProfileId: 4, rootFolderPath: '/old/', minimumAvailability: null },
        }}
        requestsReady
      />,
    )
    const profile = (await screen.findByLabelText('Quality profile')) as HTMLSelectElement
    await within(profile).findByRole('option', { name: 'HD-720p' })
    // Also after the fresh read came back.
    await waitFor(() => expect(api.GET.mock.calls.length).toBeGreaterThan(1), { timeout: 3_000 })
    expect(profile.value).not.toBe('6')
    expect((screen.getByLabelText('Root folder') as HTMLSelectElement).value).not.toBe('/tv/')
  })

  it('warns that requests stay closed until profile and folder are saved', async () => {
    const { unmount } = renderWithProviders(
      <SourceSettingsForm category="movies" source={SOURCE} requestsReady={false} />,
    )
    expect((await screen.findByRole('note')).textContent).toContain(
      'Requests stay closed until a quality profile and root folder are saved',
    )
    unmount()
    renderWithProviders(
      <SourceSettingsForm
        category="movies"
        source={{
          ...SOURCE,
          settings: { qualityProfileId: 4, rootFolderPath: '/movies/', minimumAvailability: null },
        }}
        requestsReady
      />,
    )
    await screen.findByLabelText('Quality profile')
    expect(screen.queryByRole('note')).toBeNull()
  })
})

const MUSIC_LISTS = {
  ...LISTS,
  qualityProfiles: [{ id: 2, name: 'Lossless' }],
  rootFolders: [{ path: '/music/', accessible: true, freeSpaceBytes: null }],
  metadataProfiles: [
    {
      id: 1,
      name: 'Standard',
      primaryTypes: ['Album', 'EP'],
      secondaryTypes: ['Studio'],
      admitsAlbumsAndEps: true,
    },
    { id: 2, name: 'None', primaryTypes: [], secondaryTypes: [], admitsAlbumsAndEps: false },
  ],
}

const LIDARR = {
  ...SOURCE,
  serviceName: 'Lidarr',
  adapterType: 'lidarr',
}

describe('music source settings (Lidarr)', () => {
  beforeEach(() => {
    api.GET.mockReset().mockResolvedValue(ok(MUSIC_LISTS))
    api.POST.mockReset().mockResolvedValue(ok({ jobId: 1 }, 202))
    api.PUT.mockReset()
  })

  it('picks a metadata profile and warns when it drops albums or EPs', async () => {
    api.PUT.mockResolvedValueOnce(ok({}))
    renderWithProviders(
      <SourceSettingsForm
        category="music"
        source={LIDARR}
        requestFlow={false}
        requestsReady={false}
      />,
    )
    const metadata = await screen.findByLabelText('Metadata profile')
    await within(metadata).findByRole('option', { name: 'Standard' })
    expect(
      within(metadata).getByRole('option', { name: /None · drops albums or EPs/ }),
    ).toBeTruthy()
    // No minimum availability for music, and no roadmap text.
    expect(screen.queryByLabelText('Minimum availability')).toBeNull()
    expect(screen.queryByText(/later step/)).toBeNull()

    fireEvent.change(metadata, { target: { value: '2' } })
    expect((await screen.findByRole('alert')).textContent).toContain('may remove a requested album')
    fireEvent.change(metadata, { target: { value: '1' } })
    await waitFor(() => expect(screen.queryByRole('alert')).toBeNull())

    fireEvent.change(screen.getByLabelText('Quality profile'), { target: { value: '2' } })
    fireEvent.change(screen.getByLabelText('Root folder'), { target: { value: '/music/' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save source settings' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/categories/{category}/source/settings', {
        params: { path: { category: 'music' } },
        body: {
          qualityProfileId: 2,
          rootFolderPath: '/music/',
          minimumAvailability: null,
          metadataProfileId: 1,
        },
      }),
    )
  })

  it('shows a saved metadata profile', async () => {
    renderWithProviders(
      <SourceSettingsForm
        category="music"
        source={{
          ...LIDARR,
          settings: {
            qualityProfileId: 2,
            rootFolderPath: '/music/',
            minimumAvailability: null,
            metadataProfileId: 1,
          },
        }}
        requestFlow={false}
        requestsReady={false}
      />,
    )
    const metadata = (await screen.findByLabelText('Metadata profile')) as HTMLSelectElement
    await within(metadata).findByRole('option', { name: 'Standard' })
    expect(metadata.value).toBe('1')
  })
})

const ADULT_LISTS = {
  ...LISTS,
  qualityProfiles: [
    { id: 1, name: 'Any' },
    { id: 3, name: 'HD-1080p' },
  ],
  rootFolders: [
    { path: '/data/private', accessible: true, freeSpaceBytes: 800_000_000_000 },
    { path: '/offline', accessible: false, freeSpaceBytes: null },
  ],
}

const WHISPARR = {
  ...SOURCE,
  serviceName: 'Whisparr',
  adapterType: 'whisparr',
}

describe('adult source settings (Whisparr)', () => {
  beforeEach(() => {
    api.GET.mockReset().mockResolvedValue(ok(ADULT_LISTS))
    api.POST.mockReset().mockResolvedValue(ok({ jobId: 1 }, 202))
    api.PUT.mockReset()
  })

  it('saves profile and folder only, without roadmap text', async () => {
    api.PUT.mockResolvedValueOnce(ok({}))
    renderWithProviders(
      <SourceSettingsForm
        category="adult"
        source={WHISPARR}
        requestFlow={false}
        requestsReady={false}
      />,
    )
    const profile = await screen.findByLabelText('Quality profile')
    await within(profile).findByRole('option', { name: 'HD-1080p' })
    // Neither Radarr's minimum availability nor Lidarr's metadata profile.
    expect(screen.queryByLabelText('Minimum availability')).toBeNull()
    expect(screen.queryByLabelText('Metadata profile')).toBeNull()
    expect(screen.queryByText(/later step of phase/)).toBeNull()

    fireEvent.change(profile, { target: { value: '3' } })
    fireEvent.change(screen.getByLabelText('Root folder'), { target: { value: '/data/private' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save source settings' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/categories/{category}/source/settings', {
        params: { path: { category: 'adult' } },
        body: { qualityProfileId: 3, rootFolderPath: '/data/private', minimumAvailability: null },
      }),
    )
  })
})

const PODCAST_LISTS = {
  ...LISTS,
  qualityProfiles: [],
  rootFolders: [],
  libraries: [
    {
      id: 'lib-podcasts',
      name: 'Podcasts',
      folders: [
        { id: 'folder-main', path: '/podcasts' },
        { id: 'folder-two', path: '/podcasts-two' },
      ],
    },
    { id: 'lib-shows', name: 'Shows', folders: [{ id: 'folder-shows', path: '/shows' }] },
  ],
}

const ABS = {
  ...SOURCE,
  serviceName: 'Audiobookshelf',
  adapterType: 'audiobookshelf',
}

describe('podcast source settings (Audiobookshelf)', () => {
  beforeEach(() => {
    api.GET.mockReset().mockResolvedValue(ok(PODCAST_LISTS))
    api.POST.mockReset().mockResolvedValue(ok({ jobId: 1 }, 202))
    api.PUT.mockReset()
  })

  it('picks a podcast library and one of its folders, and says requests follow later', async () => {
    api.PUT.mockResolvedValueOnce(ok({}))
    renderWithProviders(
      <SourceSettingsForm
        category="podcasts"
        source={ABS}
        requestFlow={false}
        requestsReady={false}
      />,
    )
    const library = await screen.findByLabelText('Podcast library')
    await within(library).findByRole('option', { name: 'Podcasts' })
    // No quality profiles or root folders: Audiobookshelf has neither.
    expect(screen.queryByLabelText('Quality profile')).toBeNull()
    expect(screen.queryByLabelText('Root folder')).toBeNull()
    expect((await screen.findByRole('note')).textContent).toContain('Podcast requests follow')
    const folder = screen.getByLabelText('Folder') as HTMLSelectElement
    // No library, no folder to pick.
    expect(folder.disabled).toBe(true)
    fireEvent.change(library, { target: { value: 'lib-shows' } })
    fireEvent.change(folder, { target: { value: 'folder-shows' } })
    // Another library: its folders only, and the earlier folder is gone.
    fireEvent.change(library, { target: { value: 'lib-podcasts' } })
    expect(within(folder).queryByRole('option', { name: '/shows' })).toBeNull()
    expect(folder.value).toBe('')
    fireEvent.change(folder, { target: { value: 'folder-two' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save source settings' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/categories/{category}/source/settings', {
        params: { path: { category: 'podcasts' } },
        body: { libraryId: 'lib-podcasts', folderId: 'folder-two' },
      }),
    )
  })

  it('preselects the only library and its only folder of the fresh read', async () => {
    const single = {
      ...PODCAST_LISTS,
      libraries: [
        {
          id: 'lib-podcasts',
          name: 'Podcasts',
          folders: [{ id: 'folder-main', path: '/podcasts' }],
        },
      ],
    }
    api.GET.mockReset()
      .mockResolvedValueOnce(ok(single))
      .mockResolvedValue(ok({ ...single, attemptedAt: '2026-11-02T12:00:00Z' }))
    renderWithProviders(
      <SourceSettingsForm
        category="podcasts"
        source={ABS}
        requestFlow={false}
        requestsReady={false}
      />,
    )
    const library = (await screen.findByLabelText('Podcast library')) as HTMLSelectElement
    await waitFor(() => expect(library.value).toBe('lib-podcasts'), { timeout: 3_000 })
    expect((screen.getByLabelText('Folder') as HTMLSelectElement).value).toBe('folder-main')
  })

  it('names a saved library that is gone and fills in the only folder of a saved one', async () => {
    const { unmount } = renderWithProviders(
      <SourceSettingsForm
        category="podcasts"
        source={{ ...ABS, settings: { ...ABS.settings, libraryId: 'gone', folderId: null } }}
        requestFlow={false}
        requestsReady={false}
      />,
    )
    expect((await screen.findByRole('alert')).textContent).toContain('saved library is gone')
    unmount()
    api.GET.mockReset()
      .mockResolvedValueOnce(ok(PODCAST_LISTS))
      .mockResolvedValue(ok({ ...PODCAST_LISTS, attemptedAt: '2026-11-02T12:00:00Z' }))
    renderWithProviders(
      <SourceSettingsForm
        category="podcasts"
        source={{ ...ABS, settings: { ...ABS.settings, libraryId: 'lib-shows', folderId: null } }}
        requestFlow={false}
        requestsReady={false}
      />,
    )
    const folder = (await screen.findByLabelText('Folder')) as HTMLSelectElement
    await waitFor(() => expect(folder.value).toBe('folder-shows'), { timeout: 3_000 })
  })

  it('says when the source offers no podcast library', async () => {
    api.GET.mockReset().mockResolvedValue(ok({ ...PODCAST_LISTS, libraries: [] }))
    renderWithProviders(
      <SourceSettingsForm
        category="podcasts"
        source={{ ...ABS, settings: { ...ABS.settings, libraryId: 'gone', folderId: null } }}
        requestFlow={false}
        requestsReady={false}
      />,
    )
    expect(await screen.findByText(/no podcast library/i)).toBeTruthy()
  })
})

describe('ContentLanguageForm', () => {
  const SETTINGS = {
    language: 'en-US',
    options: [
      { code: 'en-US', name: 'English' },
      { code: 'de-DE', name: 'Deutsch' },
    ],
  }

  beforeEach(() => {
    api.PUT.mockReset()
  })

  it('offers the languages by their own names and saves the choice', async () => {
    api.PUT.mockResolvedValueOnce(ok({ ...SETTINGS, language: 'de-DE' }))
    renderWithProviders(<ContentLanguageForm settings={SETTINGS} />)
    const select = screen.getByLabelText('Language') as HTMLSelectElement
    expect(select.value).toBe('en-US')
    expect(within(select).getByRole('option', { name: 'Deutsch' })).toBeTruthy()
    const save = screen.getByRole('button', { name: 'Save' }) as HTMLButtonElement
    expect(save.disabled).toBe(true)

    fireEvent.change(select, { target: { value: 'de-DE' } })
    fireEvent.click(await enabledButton('Save'))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/catalog/content-language', {
        body: { language: 'de-DE' },
      }),
    )
  })

  it('names a refused language', async () => {
    api.PUT.mockResolvedValueOnce(fail('validation.content_language', 422))
    renderWithProviders(<ContentLanguageForm settings={SETTINGS} />)
    fireEvent.change(screen.getByLabelText('Language'), { target: { value: 'de-DE' } })
    fireEvent.click(await enabledButton('Save'))
    expect(await screen.findByText('The language must be one of those offered.')).toBeTruthy()
  })
})

describe('TrailerPlayerSwitch', () => {
  beforeEach(() => {
    api.PUT.mockReset()
  })

  it('says what it means before it is turned on, and turns it on and off', async () => {
    api.PUT.mockImplementation((_: string, { body }: { body: { on: boolean } }) =>
      Promise.resolve(ok(body)),
    )
    const { unmount } = renderWithProviders(<TrailerPlayerSwitch on={false} />)
    const off = screen.getByRole('switch', { name: 'Play trailers in the detail view' })
    expect(off.getAttribute('aria-checked')).toBe('false')
    for (const text of [
      /browser contacts YouTube and Google, and YouTube learns the address of this Starr/,
      /Informing your members is up to you/,
      /users agree .* made for kids\. Starr does neither/,
    ]) {
      expect(screen.getByText(text)).toBeTruthy()
    }
    expect(
      screen.getByRole('link', { name: "YouTube's Terms of Service" }).getAttribute('href'),
    ).toBe('https://www.youtube.com/t/terms')
    expect(screen.getByRole('link', { name: "Google's Privacy Policy" }).getAttribute('href')).toBe(
      'https://policies.google.com/privacy',
    )
    fireEvent.click(off)
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/catalog/trailer-player', {
        body: { on: true },
      }),
    )
    unmount()

    renderWithProviders(<TrailerPlayerSwitch on />)
    fireEvent.click(screen.getByRole('switch', { checked: true }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenLastCalledWith('/api/v1/catalog/trailer-player', {
        body: { on: false },
      }),
    )
  })

  it('says why a change failed and stays as it was', async () => {
    const error = vi.spyOn(toast, 'error')
    api.PUT.mockResolvedValueOnce(fail('auth.forbidden', 403))
    renderWithProviders(<TrailerPlayerSwitch on={false} />)
    fireEvent.click(screen.getByRole('switch'))
    await waitFor(() => expect(error).toHaveBeenCalled())
    expect(screen.getByRole('switch').getAttribute('aria-checked')).toBe('false')
  })
})

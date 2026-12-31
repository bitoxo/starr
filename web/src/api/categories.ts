import {
  type Query,
  keepPreviousData,
  useMutation,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query'

import { ATTENTION_KEY } from '@/lib/attention'

import { api } from './client'
import { queryClient } from './queryClient'
import { unwrap } from './errors'
import { LEAVING_LIDARR } from './leavingLidarr'
import type { components } from './schema'

export type CategorySettings = components['schemas']['CategorySettings']
export type Consumer = components['schemas']['ConsumerRoleDto']
export type CategoryName = components['schemas']['Category']
export type RoleKind = components['schemas']['RoleKind']
export type Relevance = components['schemas']['Relevance']
export type SourceSettings = components['schemas']['SourceSettingsDto']
export type MinimumAvailability = components['schemas']['MinimumAvailability']
export type MediaKind = components['schemas']['MediaKind']
export type CatalogReference = components['schemas']['CatalogReference']
export type Provider = components['schemas']['ProviderDto']
export type PreviewItem = components['schemas']['PreviewItem']
export type SourceLists = components['schemas']['SourceListsDto']
export type SourceSwitchPreview = components['schemas']['SourceSwitchPreview']
export type SourceMove = components['schemas']['SourceMove']
export type Quota = components['schemas']['Quota']

const CATEGORIES = ['categories'] as const
const SOURCE_MOVE = ['source-move'] as const

/**
 * What the category settings read about one service, keyed `[name, serviceId, …]` outside
 * `['services', id]`: every admin change refreshes that, and these ask a catalog. They go with
 * their service instead (`useUpdateService`, `useDeleteService`).
 */
const ABOUT_SERVICE: readonly unknown[] = [
  'catalog-reference',
  'catalog-providers',
  'catalog-preview',
  'source-lists',
]

/** Filters for the queries the category settings hold about service `id`. */
export function aboutService(id: number) {
  return {
    predicate: (query: Query) =>
      ABOUT_SERVICE.includes(query.queryKey[0]) && query.queryKey[1] === id,
  }
}

/** The kind a category's catalog lists (music: albums), or null without a catalog. */
export function mediaKindOf(category: CategoryName): MediaKind | null {
  if (category === 'movies') return 'movie'
  if (category === 'series') return 'series'
  if (category === 'music') return 'album'
  if (category === 'podcasts') return 'podcast'
  return null
}

/** The category a media kind belongs to. */
export function categoryOfKind(kind: MediaKind): CategoryName {
  switch (kind) {
    case 'movie':
      return 'movies'
    case 'series':
      return 'series'
    case 'scene':
      return 'adult'
    case 'album':
    case 'artist':
    case 'label':
      return 'music'
    case 'podcast':
      return 'podcasts'
  }
}

/** Artists, albums and labels: square covers from the Cover Art Archive (labels have none). */
export function isMusic(kind: MediaKind): boolean {
  return kind === 'artist' || kind === 'album' || kind === 'label'
}

/** Square (1:1) covers: music and podcasts. */
export function isSquare(kind: MediaKind): boolean {
  return isMusic(kind) || kind === 'podcast'
}

/** URL of a square cover of `kind` through Starr's proxy: podcast artwork or an album cover. */
export function squareImage(kind: MediaKind, ref: string, size: CoverSize) {
  return kind === 'podcast' ? itunesImage(ref, size) : coverImage(ref, size)
}

/** `poll`: again every minute, for a page that shows when a library was read. */
export function useCategories({ poll = false }: { poll?: boolean | number } = {}) {
  return useQuery({
    queryKey: CATEGORIES,
    // `true`: every minute; a number: every so many milliseconds.
    refetchInterval: poll === true ? 60_000 : poll,
    queryFn: () => unwrap(api.GET('/api/v1/categories')),
  })
}

/**
 * The categories members can request in, as the server says (`requestFlow`); the others (podcasts
 * and audiobooks for now) can be granted, but have no request mode. Undefined while loading.
 * Admins only.
 */
export function useRequestableCategories(): ReadonlySet<CategoryName> | undefined {
  const data = useCategories().data
  return data && new Set(data.filter((c) => c.requestFlow).map((c) => c.category))
}

/** Every category mutation answers with the category; the list is refreshed. */
function useCategoryMutation<V>(call: (vars: V) => Promise<CategorySettings>) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: call,
    onSuccess: (updated) => {
      client.setQueryData<CategorySettings[]>(CATEGORIES, (list) =>
        list?.map((c) => (c.category === updated.category ? updated : c)),
      )
      void client.invalidateQueries({ queryKey: SOURCE_MOVE })
      void client.invalidateQueries({ queryKey: LEAVING_LIDARR })
      // Closed categories in the Inbox and the filters of Requests follow the settings.
      void client.invalidateQueries({ queryKey: ATTENTION_KEY })
    },
  })
}

/**
 * Switch a category on or off. Adult switches on only together with the operator statement; the
 * session, account menu and member lists follow the gate.
 */
export function useSetCategoryEnabled(category: CategoryName) {
  return useCategoryMutation(
    async ({
      enabled,
      operatorStatement = false,
    }: {
      enabled: boolean
      operatorStatement?: boolean
    }) => {
      const updated = await unwrap(
        api.PATCH('/api/v1/categories/{category}', {
          params: { path: { category } },
          body: { enabled, operatorStatement },
        }),
      )
      // Whether the private category may be unlocked changed with it.
      if (category === 'adult') await queryClient.invalidateQueries({ queryKey: ['auth', 'me'] })
      return updated
    },
  )
}

export function useAddRole(category: CategoryName) {
  return useCategoryMutation((body: { kind: RoleKind; serviceId: number }) =>
    unwrap(
      api.POST('/api/v1/categories/{category}/roles', { params: { path: { category } }, body }),
    ),
  )
}

/** Members watch or listen to `category` in a media server; Starr then reads its libraries. */
export function useAddConsumer() {
  return useCategoryMutation(
    ({ category, serviceId }: { category: CategoryName; serviceId: number }) =>
      unwrap(
        api.POST('/api/v1/categories/{category}/roles', {
          params: { path: { category } },
          body: { kind: 'consume', serviceId },
        }),
      ),
  )
}

/**
 * Remove a role. Removing a source with consequences answers `ConfirmRequired` with the `effects`;
 * send it again with `confirm` once the admin agreed.
 */
export function useRemoveRole(category: CategoryName) {
  return useCategoryMutation(({ id, confirm }: { id: number; confirm?: boolean }) =>
    unwrap(
      api.DELETE('/api/v1/categories/{category}/roles/{id}', {
        params: { path: { category, id }, query: confirm ? { confirm } : undefined },
      }),
    ),
  )
}

export function useSetDefaultCatalog(category: CategoryName) {
  return useCategoryMutation((id: number) =>
    unwrap(
      api.POST('/api/v1/categories/{category}/roles/{id}/default', {
        params: { path: { category, id } },
      }),
    ),
  )
}

export function useSetSource(category: CategoryName) {
  return useCategoryMutation((serviceId: number) =>
    unwrap(
      api.PUT('/api/v1/categories/{category}/source', {
        params: { path: { category } },
        body: { serviceId },
      }),
    ),
  )
}

/**
 * Have Starr take music over itself, without Lidarr (the wishlist). In place of another source it answers `ConfirmRequired`
 * with the `effects`; send it again with `confirm` once the admin agreed.
 */
export function useChooseWishlist() {
  return useCategoryMutation(({ confirm }: { confirm?: boolean }) =>
    unwrap(
      api.PUT('/api/v1/categories/{category}/source/wishlist', {
        params: {
          path: { category: 'music' },
          query: confirm ? { confirm } : undefined,
        },
      }),
    ),
  )
}

/** The open albums that could move to the current source of music, and how the last move went. */
export function useSourceMove({ enabled = true }: { enabled?: boolean } = {}) {
  return useQuery({
    queryKey: SOURCE_MOVE,
    enabled,
    queryFn: () =>
      unwrap(
        api.GET('/api/v1/categories/{category}/source/move', {
          params: { path: { category: 'music' } },
        }),
      ),
    // The worker moves them one artist after the other.
    refetchInterval: (query) => ((query.state.data?.moving ?? 0) > 0 ? 2_000 : 30_000),
  })
}

export function useMoveOpenAlbums() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () =>
      unwrap(
        api.POST('/api/v1/categories/{category}/source/move', {
          params: { path: { category: 'music' } },
        }),
      ),
    onSuccess: (offer) => client.setQueryData<SourceMove>(SOURCE_MOVE, offer),
    onSettled: () => {
      void client.invalidateQueries({ queryKey: LEAVING_LIDARR })
      void client.invalidateQueries({ queryKey: ['requests'] })
      void client.invalidateQueries({ queryKey: ATTENTION_KEY })
    },
  })
}

export function fetchSourceSwitchPreview(category: CategoryName, serviceId: number) {
  return unwrap(
    api.GET('/api/v1/categories/{category}/source-switch', {
      params: { path: { category }, query: { serviceId } },
    }),
  )
}

export function useSaveRelevance(category: CategoryName) {
  return useCategoryMutation(({ roleId, relevance }: { roleId: number; relevance: Relevance }) =>
    unwrap(
      api.PUT('/api/v1/categories/{category}/roles/{id}/relevance', {
        params: { path: { category, id: roleId } },
        body: relevance,
      }),
    ),
  )
}

/** The category's default request quota; `null` = unlimited. */
export function useSaveCategoryQuota(category: CategoryName) {
  return useCategoryMutation((quota: Quota | null) =>
    unwrap(
      api.PUT('/api/v1/categories/{category}/quota', {
        params: { path: { category } },
        body: { quota },
      }),
    ),
  )
}

/** The weekly cap of automatic requests per performer or studio follow. */
export function useSaveFollowCap(category: CategoryName) {
  return useCategoryMutation(({ roleId, perWeek }: { roleId: number; perWeek: number }) =>
    unwrap(
      api.PUT('/api/v1/categories/{category}/roles/{id}/follow-cap', {
        params: { path: { category, id: roleId } },
        body: { perWeek },
      }),
    ),
  )
}

export function useSaveSourceSettings(category: CategoryName) {
  return useCategoryMutation((body: SourceSettings) =>
    unwrap(
      api.PUT('/api/v1/categories/{category}/source/settings', {
        params: { path: { category } },
        body,
      }),
    ),
  )
}

/** Languages, regions and genres of a catalog. */
export function useCatalogReference(serviceId: number | undefined) {
  return useQuery({
    queryKey: ['catalog-reference', serviceId],
    enabled: serviceId !== undefined,
    staleTime: 60 * 60_000,
    queryFn: () =>
      unwrap(
        api.GET('/api/v1/services/{id}/catalog/reference', {
          params: { path: { id: serviceId ?? 0 } },
        }),
      ),
  })
}

/** Watch providers of a kind in a region (none without a region). */
export function useProviders(serviceId: number | undefined, kind: MediaKind, region: string) {
  return useQuery({
    queryKey: ['catalog-providers', serviceId, kind, region],
    enabled: serviceId !== undefined && region !== '',
    staleTime: 60 * 60_000,
    queryFn: () =>
      unwrap(
        api.GET('/api/v1/services/{id}/catalog/providers', {
          params: { path: { id: serviceId ?? 0 }, query: { kind, region } },
        }),
      ),
  })
}

/** The Trending lane with a relevance that is being edited. */
export function useTrendingPreview(
  serviceId: number | undefined,
  kind: MediaKind,
  relevance: Relevance,
) {
  return useQuery({
    queryKey: ['catalog-preview', serviceId, kind, relevance],
    enabled: serviceId !== undefined,
    placeholderData: keepPreviousData,
    staleTime: 5 * 60_000,
    queryFn: () =>
      unwrap(
        api.POST('/api/v1/services/{id}/catalog/preview', {
          params: { path: { id: serviceId ?? 0 } },
          body: { kind, relevance },
        }),
      ),
  })
}

/** Quality profiles and root folders as last read from a source. */
export function useSourceLists(serviceId: number, poll: boolean) {
  return useQuery({
    queryKey: ['source-lists', serviceId],
    queryFn: () =>
      unwrap(
        api.GET('/api/v1/services/{id}/source-lists', {
          params: { path: { id: serviceId } },
        }),
      ),
    refetchInterval: poll ? 1_000 : false,
  })
}

/** Ask the worker to read the source's lists again. */
export function useRefreshSourceLists() {
  return useMutation({
    mutationFn: (serviceId: number) =>
      unwrap(
        api.POST('/api/v1/services/{id}/source-lists/refresh', {
          params: { path: { id: serviceId } },
        }),
      ),
  })
}

export type ImageSize =
  'w45' | 'w92' | 'w154' | 'w185' | 'w300' | 'w342' | 'w500' | 'w780' | 'w1280'

/** URL of a TMDB image through Starr's proxy (no TMDB host in the browser). */
export function tmdbImage(file: string, size: ImageSize) {
  return `/api/v1/images/tmdb/${size}/${file}`
}

export type CoverSize = '250' | '500' | '1200'

/** Deezer's images come as `deezer:<ref>` and in 1000 px at most. */
const DEEZER_IMAGE = 'deezer:'
const DEEZER_SIZE: Record<CoverSize, string> = { '250': '250', '500': '500', '1200': '1000' }

/**
 * URL of an album cover (release-group MBID) through Starr's proxy; the browser never contacts
 * the Cover Art Archive. Albums without a cover answer 404. A `deezer:` reference (Deezer's
 * covers and artist pictures) goes to the `deezer` source instead, which forwards and never
 * stores them.
 */
export function coverImage(ref: string, size: CoverSize) {
  if (ref.startsWith(DEEZER_IMAGE)) {
    return `/api/v1/images/deezer/${DEEZER_SIZE[size]}/${ref.slice(DEEZER_IMAGE.length)}`
  }
  return `/api/v1/images/caa/${size}/${ref}`
}

/** Deezer's API terms, linked wherever its results show. */
export const DEEZER_TERMS = 'https://developers.deezer.com/termsofuse'

/** Whether a title id is one of Deezer's (`deezer:<id>`): shown read-only, never requested. */
export function isDeezerId(id: string): boolean {
  return /^deezer:[1-9][0-9]*$/.test(id)
}

/** The Deezer page of a Deezer title id (`deezer:<id>`), as MusicBrainz links it; `null` else. */
export function deezerPage(kind: 'album' | 'artist', id: string): string | null {
  return isDeezerId(id) ? `https://www.deezer.com/${kind}/${id.slice('deezer:'.length)}` : null
}

/**
 * URL of podcast artwork (Apple's artwork reference) through Starr's proxy; the browser never
 * contacts Apple.
 */
export function itunesImage(ref: string, size: CoverSize) {
  return `/api/v1/images/itunes/${size}/${ref}`
}

const TRAILER_PLAYER = ['trailer-player'] as const

/** Whether trailers play in the detail view. Admins only; members read it with a title. */
export function useTrailerPlayer() {
  return useQuery({
    queryKey: TRAILER_PLAYER,
    queryFn: () => unwrap(api.GET('/api/v1/catalog/trailer-player')),
  })
}

export function useSetTrailerPlayer() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (on: boolean) =>
      unwrap(api.PUT('/api/v1/catalog/trailer-player', { body: { on } })),
    onSuccess: async (data) => {
      client.setQueryData(TRAILER_PLAYER, data)
      // Titles and the member's profile say it too.
      await Promise.all(
        [['titles'], ['me', 'profile']].map((queryKey) => client.invalidateQueries({ queryKey })),
      )
    },
  })
}

export type ContentLanguageSettings = components['schemas']['ContentLanguageSettings']

const CONTENT_LANGUAGE = ['content-language'] as const

/** The instance's content language (movie and series data) and the languages on offer. */
export function useContentLanguage() {
  return useQuery({
    queryKey: CONTENT_LANGUAGE,
    queryFn: () => unwrap(api.GET('/api/v1/catalog/content-language')),
  })
}

/** Choose the content language; what was read in the old one is read again. */
export function useSetContentLanguage() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (language: string) =>
      unwrap(api.PUT('/api/v1/catalog/content-language', { body: { language } })),
    onSuccess: async (data) => {
      client.setQueryData(CONTENT_LANGUAGE, data)
      await Promise.all(
        ['discover', 'titles', 'seasons', 'catalog-preview'].map((key) =>
          client.invalidateQueries({ queryKey: [key] }),
        ),
      )
    },
  })
}

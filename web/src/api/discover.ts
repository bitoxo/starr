import {
  infiniteQueryOptions,
  keepPreviousData,
  type QueryClient,
  queryOptions,
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query'

import { api } from './client'
import { retryUnlessNotFound } from '@/lib/detail'
import { albumQuery, albumsMeant, songQuery, type WantedAlbum } from '@/lib/findAlbum'

import { unwrap } from './errors'
import { FOLLOWS } from './follows'
import { refetchMyQuotas } from './me'
import type { components } from './schema'

export type DiscoverCategory = components['schemas']['DiscoverCategory']
export type DiscoverList = components['schemas']['DiscoverList']
export type DiscoverGenre = components['schemas']['DiscoverGenre']
export type Attribution = components['schemas']['Attribution']
export type TitleCard = components['schemas']['TitleCard']
export type Highlight = components['schemas']['Highlight']
export type SongCard = components['schemas']['SongCard']
export type TitlePage = components['schemas']['TitlePage']
export type TitleDetails = components['schemas']['TitleDetails']
export type SeasonDetails = components['schemas']['SeasonDetails']
export type Availability = components['schemas']['Availability']
export type MediaKind = components['schemas']['MediaKind']
export type MyRequest = components['schemas']['MyRequest']
export type CreatedRequest = components['schemas']['CreatedRequest']
export type SkippedUnit = components['schemas']['SkippedUnit']
export type ArtistDetails = components['schemas']['ArtistDetails']
export type AlbumDetails = components['schemas']['AlbumDetails']
export type MusicBrainzMatch = components['schemas']['MusicBrainzMatchDto']
export type LabelDetails = components['schemas']['LabelDetails']
export type LabelAlbum = components['schemas']['LabelAlbum']
export type DiscographyAlbum = components['schemas']['DiscographyAlbum']
export type ReleaseType = components['schemas']['ReleaseType']
export type SecondaryType = components['schemas']['SecondaryType']
export type SeasonEpisodes = components['schemas']['SeasonEpisodes']
export type PodcastDetails = components['schemas']['PodcastDetails']

/**
 * A title as the API addresses it: its kind and its id in the category's catalog, an opaque string
 * (the TMDB id for movies and series).
 */
export interface TitleRef {
  kind: MediaKind
  id: string
}

const DISCOVER = ['discover'] as const
const TITLES = ['titles'] as const
const MINE = ['requests', 'mine'] as const

export function useDiscoverCategories() {
  return useQuery({
    queryKey: [...DISCOVER, 'categories'],
    queryFn: () => unwrap(api.GET('/api/v1/discover')),
  })
}

const nextPage = (last: TitlePage) => last.next ?? undefined

/**
 * The cards of all loaded pages, each title once: catalog lists shift between page loads, so
 * a title can show up on page n and again on n+1.
 */
export function uniqueCards(pages: TitlePage[] | undefined): TitleCard[] {
  const seen = new Set<string>()
  return (pages ?? [])
    .flatMap((p) => p.items)
    .filter((card) => {
      const key = `${card.kind}-${card.id}`
      if (seen.has(key)) return false
      seen.add(key)
      return true
    })
}

/**
 * A list the category pages ask for: the Discover lists, plus "On \<provider\>" (`provider`), one
 * genre (`genre`), for series "On the air" and for music "New from your artists".
 */
export type PageList = DiscoverList | 'on_provider' | 'genre' | 'on_the_air' | 'from_your_artists'

/**
 * The name key of a list: the podcast directory's Popular is its chart, "Top podcasts".
 */
export function listKey(
  category: string,
  list: DiscoverList,
): `discover.lists.${DiscoverList | 'top_podcasts'}` {
  return category === 'podcasts' && list === 'popular'
    ? 'discover.lists.top_podcasts'
    : `discover.lists.${list}`
}

export type ListSort = 'popularity' | 'rating' | 'release_date'

/** Filters of a list; unset ones are left out of the request. */
export interface ListParams {
  provider?: number
  genre?: string
  sort?: ListSort
  hideOwned?: boolean
}

/** One list of a category, page by page for endless scrolling. */
export function useDiscoverList(
  category: string,
  list: PageList,
  params: ListParams = {},
  {
    enabled = true,
    refetchInterval,
  }: {
    enabled?: boolean
    /** Ask again after this many milliseconds (per the last answer), or not (`false`). */
    refetchInterval?: (query: { state: { data?: { pages: TitlePage[] } } }) => number | false
  } = {},
) {
  return useInfiniteQuery({
    queryKey: [...DISCOVER, 'list', category, list, params],
    enabled,
    refetchInterval,
    queryFn: ({ pageParam }) =>
      unwrap(
        api.GET('/api/v1/discover/{category}/{list}', {
          params: { path: { category, list }, query: { page: pageParam, ...params } },
        }),
      ),
    initialPageParam: 1,
    getNextPageParam: nextPage,
  })
}

/**
 * The hero (A4): up to ten trending movies and series with a backdrop, interleaved by rank, or one
 * category's top 10 on its page (`category`). Under `discover`, so a request refreshes it like the
 * lanes. Music has none (no backdrops): `enabled` false.
 */
export function useHighlights(category?: string, { enabled = true }: { enabled?: boolean } = {}) {
  return useQuery({
    queryKey: [...DISCOVER, 'highlights', category ?? null],
    enabled,
    queryFn: () =>
      unwrap(
        api.GET('/api/v1/discover/highlights', {
          params: { query: category ? { category } : {} },
        }),
      ),
  })
}

/**
 * Search across movies, series, artists and albums; idle while `query` is blank. A search the
 * text has moved past is aborted (TanStack Query cancels a fetch whose `signal` was read once
 * nothing observes it), so stale queries do not wait in MusicBrainz's 1 req/s queue.
 */
export function useSearch(query: string) {
  const text = query.trim()
  return useInfiniteQuery({ ...searchFor(text), enabled: text !== '' })
}

const searchFor = (text: string) =>
  infiniteQueryOptions({
    queryKey: [...DISCOVER, 'search', text],
    queryFn: ({ pageParam, signal }) =>
      unwrap(
        api.GET('/api/v1/search', {
          params: { query: { query: text, page: pageParam } },
          signal,
        }),
      ),
    initialPageParam: 1,
    getNextPageParam: nextPage,
  })

/**
 * Songs matching `query`, each with the album it opens. Asked on its own, and only while `enabled`:
 * the search page waits for the title search first, as both may share one slow request budget.
 * Never retried by itself: the section offers "Try again". Aborted like `useSearch`. Kept for five
 * minutes: coming back to the window does not spend that budget again.
 */
export function useSongs(query: string, enabled: boolean) {
  const text = query.trim()
  return useQuery({ ...songsFor(text), enabled: enabled && text !== '' })
}

const songsFor = (text: string) =>
  queryOptions({
    queryKey: [...DISCOVER, 'songs', text],
    staleTime: 5 * 60 * 1000,
    retry: false,
    queryFn: ({ signal }) =>
      unwrap(api.GET('/api/v1/search/songs', { params: { query: { query: text } }, signal })),
  })

/**
 * Looks for the album a member means, with the searches they could type themselves: by artist and
 * title, then by artist and song. Asks outside, so only ever on their click. `null` when no hit, or
 * more than one, fits; the search page then has the first answer already.
 */
export function useFindAlbum() {
  const client = useQueryClient()
  return async (wanted: WantedAlbum): Promise<string | null> => {
    const found = await client.fetchInfiniteQuery(searchFor(albumQuery(wanted)))
    const [album, another] = albumsMeant(wanted, uniqueCards(found.pages))
    if (album) return another ? null : album
    const { items } = await client.fetchQuery(songsFor(songQuery(wanted)))
    const [songs, others] = albumsMeant(
      wanted,
      items.map((song) => song.album),
    )
    return songs && !others ? songs : null
  }
}

/**
 * A title's details. `staleTime` for callers that only show facts and pass by often (the hero
 * revisits its ten titles every round), so they do not ask again each time.
 */
export function useTitle(ref: TitleRef | null, { staleTime }: { staleTime?: number } = {}) {
  return useQuery({
    queryKey: [...TITLES, ref?.kind, ref?.id],
    enabled: ref !== null,
    staleTime,
    // An unknown title says "not found" at once instead of retrying.
    retry: retryUnlessNotFound,
    queryFn: () =>
      unwrap(
        api.GET('/api/v1/titles/{kind}/{id}', {
          params: { path: { kind: ref?.kind ?? 'movie', id: ref?.id ?? '' } },
        }),
      ),
  })
}

/**
 * The episodes of one season, asked for when its "Episodes" disclosure opens (A7). Kept for a day
 * like the server's cache; not under `titles`, so a request does not reload it.
 */
export function useSeasonEpisodes(seriesId: string, season: number, enabled: boolean) {
  return useQuery({
    queryKey: ['seasons', seriesId, season],
    enabled,
    staleTime: 24 * 60 * 60 * 1000,
    retry: retryUnlessNotFound,
    queryFn: () =>
      unwrap(
        api.GET('/api/v1/titles/series/{id}/seasons/{number}', {
          params: { path: { id: seriesId, number: season } },
        }),
      ),
  })
}

/**
 * An artist with each album's status: the default view (the category's release types), or with
 * `all` the whole discography for "Show all", asked for only while `enabled`.
 */
export function useArtist(
  id: string | null,
  { all = false, enabled = true }: { all?: boolean; enabled?: boolean } = {},
) {
  return useQuery({
    queryKey: all ? [...TITLES, 'artist', id, 'all'] : [...TITLES, 'artist', id],
    enabled: id !== null && enabled,
    // "Show all" fails visibly with its own "Try again": the default view stays meanwhile.
    retry: all ? false : retryUnlessNotFound,
    queryFn: () =>
      unwrap(
        api.GET('/api/v1/artists/{id}', {
          params: all
            ? { path: { id: id ?? '' }, query: { all: true } }
            : { path: { id: id ?? '' } },
        }),
      ),
  })
}

/**
 * Artists similar to an artist, the closest first. Extra to the artist's page: a failure is shown
 * nowhere and not retried by itself. Read anew with the other titles after a request, which may
 * change an artist's state.
 */
export function useSimilarArtists(id: string, { enabled }: { enabled: boolean }) {
  return useQuery({
    queryKey: [...TITLES, 'artist', id, 'similar'],
    enabled,
    retry: false,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
    queryFn: () =>
      unwrap(api.GET('/api/v1/artists/{id}/similar', { params: { path: { id } } })).then(
        (found) => found.artists,
      ),
  })
}

/** An album with its status and the member's journey. */
export function useAlbum(id: string | null, { staleTime }: { staleTime?: number } = {}) {
  return useQuery({
    queryKey: [...TITLES, 'album', id],
    enabled: id !== null,
    staleTime,
    retry: retryUnlessNotFound,
    queryFn: () => unwrap(api.GET('/api/v1/albums/{id}', { params: { path: { id: id ?? '' } } })),
  })
}

/** A music label with its recent releases (never requested). */
export function useLabel(id: string | null) {
  return useQuery({
    queryKey: [...TITLES, 'label', id],
    enabled: id !== null,
    retry: retryUnlessNotFound,
    queryFn: () => unwrap(api.GET('/api/v1/labels/{id}', { params: { path: { id: id ?? '' } } })),
  })
}

/** A podcast from the directory, with whether it is in a podcasts library. */
export function usePodcast(id: string | null, { staleTime }: { staleTime?: number } = {}) {
  return useQuery({
    queryKey: [...TITLES, 'podcast', id],
    enabled: id !== null,
    staleTime,
    retry: retryUnlessNotFound,
    queryFn: () => unwrap(api.GET('/api/v1/podcasts/{id}', { params: { path: { id: id ?? '' } } })),
  })
}

/**
 * The details of an album, artist or label as far as the query cache already holds them (an
 * album opened before, or asked for its "Open in" link): read once, never fetched, so a preview
 * card costs no request and does not grow when details arrive later.
 */
export function cachedMusicDetails(
  client: QueryClient,
  card: Pick<TitleCard, 'kind' | 'id'>,
): { album?: AlbumDetails; artist?: ArtistDetails; label?: LabelDetails } {
  switch (card.kind) {
    case 'album':
      return { album: client.getQueryData<AlbumDetails>([...TITLES, 'album', card.id]) }
    case 'artist':
      return { artist: client.getQueryData<ArtistDetails>([...TITLES, 'artist', card.id]) }
    case 'label':
      return { label: client.getQueryData<LabelDetails>([...TITLES, 'label', card.id]) }
    default:
      return {}
  }
}

const NO_LINKS: components['schemas']['OpenInLink'][] = []

/** Details are only asked for their "Open in" link here; covers are passed by often. */
const OPEN_IN_STALE = 10 * 60_000

/**
 * Where an available title opens: the media server links of its details (movies and series),
 * album or podcast. Asked only while `enabled` (the title is available), so browsing a lane
 * does not load the details of every cover.
 */
export function useOpenIn(card: Pick<TitleCard, 'kind' | 'id'>, enabled: boolean) {
  const video = card.kind === 'movie' || card.kind === 'series'
  const title = useTitle(enabled && video ? { kind: card.kind, id: card.id } : null, {
    staleTime: OPEN_IN_STALE,
  })
  const album = useAlbum(enabled && card.kind === 'album' ? card.id : null, {
    staleTime: OPEN_IN_STALE,
  })
  const podcast = usePodcast(enabled && card.kind === 'podcast' ? card.id : null, {
    staleTime: OPEN_IN_STALE,
  })
  const query = video ? title : card.kind === 'podcast' ? podcast : album
  return {
    links: (enabled && query.data?.openIn) || NO_LINKS,
    pending:
      enabled && (video || card.kind === 'album' || card.kind === 'podcast') && query.isPending,
  }
}

/** The member's requests; with `showHidden` also the ones they hid. */
export function useMyRequests(showHidden = false) {
  return useQuery({
    queryKey: [...MINE, { hidden: showHidden }],
    queryFn: () =>
      unwrap(api.GET('/api/v1/requests', { params: { query: { hidden: showHidden } } })),
    // "Show hidden" keeps the list (and the switch in it) until the other one is there.
    placeholderData: keepPreviousData,
    // Progress moves while downloads run; polling stops in background tabs.
    refetchInterval: 30_000,
  })
}

/** A request changes what lists, search, details and "Requests" show. */
function useMemberRequestMutation<V, R>(call: (vars: V) => Promise<R>) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: call,
    onSettled: () =>
      Promise.all([
        client.invalidateQueries({ queryKey: DISCOVER }),
        client.invalidateQueries({ queryKey: TITLES }),
        client.invalidateQueries({ queryKey: MINE }),
        // Requesting with "also get new seasons/albums" follows the series or artist.
        client.invalidateQueries({ queryKey: FOLLOWS }),
        // Withdraw, cancel and hide also act on the private area's requests.
        client.invalidateQueries({ queryKey: ['private'] }),
        // What counts against the member's quota.
        refetchMyQuotas(client),
      ]),
  })
}

export interface NewRequest {
  kind: MediaKind
  titleId: string
  /** Series only. */
  seasons?: number[]
  /** Artists only: the albums (release-group ids) to request. */
  albums?: string[]
  follow?: boolean
}

export function useCreateRequest() {
  return useMemberRequestMutation((body: NewRequest) =>
    unwrap(api.POST('/api/v1/requests', { body })),
  )
}

export function useWithdrawRequest() {
  return useMemberRequestMutation((id: number) =>
    unwrap(api.POST('/api/v1/requests/{id}/withdraw', { params: { path: { id } } })),
  )
}

/** Cancel what a request still asks for and has not started downloading. */
export function useCancelRequest() {
  return useMemberRequestMutation((id: number) =>
    unwrap(api.POST('/api/v1/requests/{id}/cancel', { params: { path: { id } } })),
  )
}

/** Hide a finished request from the member's list, or show it again. */
export function useHideRequest() {
  return useMemberRequestMutation(({ id, hidden }: { id: number; hidden: boolean }) =>
    unwrap(api.PUT('/api/v1/requests/{id}/hidden', { params: { path: { id } }, body: { hidden } })),
  )
}

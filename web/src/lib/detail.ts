import type { AlbumDetails, MyRequest, TitleDetails, TitleRef } from '@/api/discover'
import { ApiError } from '@/api/errors'
import type { BrowseCategory } from '@/components/shell/nav'

/*
 * The logic behind the detail overlay (A7): where to watch, who made it, the tracklist by disc,
 * what the member can still withdraw, and how a missing title is told apart.
 */

type Provider = TitleDetails['watchProviders'][number]
type Crew = TitleDetails['crew'][number]
type Track = AlbumDetails['tracks'][number]

export type ProviderGroup = 'stream' | 'rent' | 'buy'

const GROUP_OF: Record<Provider['kind'], ProviderGroup> = {
  flatrate: 'stream',
  free: 'stream',
  ads: 'stream',
  rent: 'rent',
  buy: 'buy',
}

/** Offers as Stream (flatrate, free, with ads) · Rent · Buy, each named provider once per group. */
export function providerGroups(providers: Provider[]): [ProviderGroup, Provider[]][] {
  return (['stream', 'rent', 'buy'] as const)
    .map((group): [ProviderGroup, Provider[]] => {
      const seen = new Set<number>()
      return [
        group,
        providers.filter((p) => {
          if (GROUP_OF[p.kind] !== group || seen.has(p.id) || !p.name.trim()) return false
          seen.add(p.id)
          return true
        }),
      ]
    })
    .filter(([, list]) => list.length > 0)
}

/** TMDB's statuses of a series that gets no new seasons. */
export function seriesEnded(status: string | null | undefined): boolean {
  return status === 'Ended' || status === 'Canceled'
}

/** Directors or creators (shown above the cast), and writers (in Details). */
export function crewGroups(crew: Crew[]): { leads: Crew[]; writers: Crew[] } {
  return {
    leads: crew.filter((c) => c.role === 'director' || c.role === 'creator'),
    writers: crew.filter((c) => c.role === 'writer'),
  }
}

export type Disc = { disc: number; title: string; tracks: Track[]; seconds: number }

/** The tracklist by disc; the total running time only when every length is known. */
export function discs(tracks: Track[]): { discs: Disc[]; totalSeconds: number | null } {
  const byDisc = new Map<number, Disc>()
  for (const track of tracks) {
    const disc = byDisc.get(track.disc) ?? {
      disc: track.disc,
      title: track.discTitle,
      tracks: [],
      seconds: 0,
    }
    disc.tracks.push(track)
    disc.seconds += track.lengthSeconds ?? 0
    byDisc.set(track.disc, disc)
  }
  const known = tracks.length > 0 && tracks.every((t) => t.lengthSeconds != null)
  return {
    discs: [...byDisc.values()].sort((a, b) => a.disc - b.disc),
    totalSeconds: known ? tracks.reduce((sum, t) => sum + (t.lengthSeconds ?? 0), 0) : null,
  }
}

/** A request of the member that can still be withdrawn, with what it asks for. */
export type Withdrawable = { id: number; seasons: number[]; albums: string[] }

type ItemState = MyRequest['items'][number]['state']

/** Whether a part is over (as the server's ended states): withdrawing leaves it as it is. */
const ENDED: Record<ItemState, boolean> = {
  pending_approval: false,
  approved: false,
  submitted: false,
  in_progress: false,
  partially_available: false,
  available: false,
  failed: false,
  rejected: true,
  cancelled: true,
  revoked: true,
  removed: true,
}

/**
 * The member may still withdraw it: nothing of it is approved yet. Parts that are already over
 * (rejected, cancelled, revoked, removed) don't count; withdrawing takes back the waiting ones.
 */
export function waitingForApproval(request: MyRequest): boolean {
  return (
    request.canWithdraw &&
    request.items.every((i) => i.state === 'pending_approval' || ENDED[i.state])
  )
}

/**
 * The member's requests for `target` that can be withdrawn, as on the Requests page, with the
 * parts that still wait. An album is requested through its artist, and counts while it waits.
 */
export function withdrawables(requests: MyRequest[], target: TitleRef): Withdrawable[] {
  const matches = (r: MyRequest) =>
    target.kind === 'album'
      ? r.kind === 'artist' &&
        r.items.some((i) => i.album?.id === target.id && i.state === 'pending_approval')
      : r.kind === target.kind && r.titleId === target.id
  return requests
    .filter((r) => matches(r) && waitingForApproval(r))
    .map((r) => {
      const waiting = r.items.filter((i) => i.state === 'pending_approval')
      return {
        id: r.id,
        seasons: waiting.flatMap((i) => (i.season != null ? [i.season] : [])),
        albums: waiting.flatMap((i) => (i.album ? [i.album.title] : [])),
      }
    })
}

/** The catalog does not know the title (404): say so at once. */
export function isNotFound(error: unknown): boolean {
  return error instanceof ApiError && error.status === 404
}

/**
 * The title's category is switched on but not ready (409 `discover.not_ready`): members are told
 * it isn't available right now, never why.
 */
export function isNotReady(error: unknown): boolean {
  return error instanceof ApiError && error.code === 'discover.not_ready'
}

/** The member category a title kind belongs to; `null` for the private category's kinds. */
export function categoryOfKind(kind: TitleRef['kind']): BrowseCategory | null {
  switch (kind) {
    case 'movie':
      return 'movies'
    case 'series':
      return 'series'
    case 'album':
    case 'artist':
    case 'label':
      return 'music'
    case 'podcast':
      return 'podcasts'
    default:
      return null
  }
}

/**
 * TanStack Query `retry`: a 404 or a category that isn't ready never gets better at once, anything
 * else gets three more tries.
 */
export function retryUnlessNotFound(failures: number, error: unknown): boolean {
  return !isNotFound(error) && !isNotReady(error) && failures < 3
}

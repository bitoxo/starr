import type { CategoryName, CategorySettings, RoleKind } from '@/api/categories'
import type { MyServiceState } from '@/api/me'
import type { Service, ServiceType } from '@/api/services'
import type admin from '@/locales/en/admin.json'

type ServiceErrorKey = keyof (typeof admin)['services']['errors']

/** Error codes that mean "works, but look at it" rather than "broken". */
// Still read, but incomplete or read-only: a warning, not a failure.
const WARNING_CODES = new Set(['version_unsupported', 'throttled', 'key_rights_missing'])

export type CheckResult = 'pending' | 'ok' | 'warning' | 'unreachable' | 'error'

/** What the last check of a service found, however long ago. */
export function checkResult(service: Pick<Service, 'lastCheckAt' | 'lastError'>): CheckResult {
  if (!service.lastCheckAt) return 'pending'
  return service.lastError ? failureOf(service.lastError) : 'ok'
}

/** What an error code of a check means for the service. */
export function failureOf(code: string): 'warning' | 'unreachable' | 'error' {
  if (code === 'transient') return 'unreachable'
  return WARNING_CODES.has(code) ? 'warning' : 'error'
}

/**
 * Services are checked every 15 minutes: after this long, nobody knows how one is now. The server
 * lists overdue checks in the Inbox by the same rule (`CHECK_OVERDUE` in `attention.rs`).
 */
const STALE_AFTER_MS = 60 * 60_000

export type ServiceStatus = CheckResult | 'stale'

/** How a service is now: what its last check found, as long as that is recent. */
export function serviceStatus(
  service: Pick<Service, 'lastCheckAt' | 'lastError' | 'updatedAt'>,
  now: Date = new Date(),
): ServiceStatus {
  const stale = now.getTime() - Date.parse(lastKnownAt(service)) > STALE_AFTER_MS
  return stale ? 'stale' : checkResult(service)
}

/** The last check, or since when a service without one waits for it. */
export function lastKnownAt(service: Pick<Service, 'lastCheckAt' | 'updatedAt'>): string {
  return service.lastCheckAt ?? service.updatedAt
}

/** Product name of a media server adapter type, for "Open in". */
export function serviceName(type: string): string {
  if (type === 'jellyfin') return 'Jellyfin'
  if (type === 'emby') return 'Emby'
  if (type === 'navidrome') return 'Navidrome'
  if (type === 'audiobookshelf') return 'Audiobookshelf'
  return type
}

type ServiceNoticeKey = keyof (typeof admin)['services']['notices']

/** Translation key for a service notice code. */
export function serviceNoticeKey(code: string): `services.notices.${ServiceNoticeKey}` {
  return `services.notices.${code as ServiceNoticeKey}`
}

/** Translation key for an API or check error code (dots become underscores). */
export function serviceErrorKey(code: string): `services.errors.${ServiceErrorKey}` {
  const key = code.replaceAll('.', '_') as ServiceErrorKey
  return `services.errors.${key}`
}

/**
 * The intro of My services: one sentence that fits every card below. What the member has to do
 * comes first (activate, switch an old password), then what is not ready yet.
 */
export type ServicesIntro = 'empty' | 'ready' | 'suspended' | 'activate' | 'oldPassword' | 'notYet'

export function servicesIntro(states: MyServiceState[]): ServicesIntro {
  if (states.length === 0) return 'empty'
  if (states.every((s) => s === 'suspended')) return 'suspended'
  if (states.includes('activate')) return 'activate'
  if (states.includes('oldPassword')) return 'oldPassword'
  if (states.every((s) => s === 'ready')) return 'ready'
  return 'notYet'
}

/**
 * An example address per service type, with its usual port; public services (TMDB, MusicBrainz,
 * StashDB) bring their own default from the API instead.
 */
const EXAMPLE_URL: Record<string, string> = {
  radarr: 'http://radarr:7878',
  sonarr: 'http://sonarr:8989',
  lidarr: 'http://lidarr:8686',
  whisparr: 'http://whisparr:6969',
  jellyfin: 'http://jellyfin:8096',
  emby: 'http://emby:8096',
  navidrome: 'http://navidrome:4533',
  audiobookshelf: 'http://audiobookshelf:80',
}

export function exampleUrl(typeId: string, defaultBaseUrl?: string | null): string {
  return defaultBaseUrl ?? EXAMPLE_URL[typeId] ?? 'http://service:port'
}

/** Public catalogs Starr talks to through one connection only, to stay within their limits. */
const ONE_ONLY = new Set(['musicbrainz', 'deezer', 'itunes', 'stashdb'])

/** Whether a second service of this type would be refused (the server has the last word). */
export function oneIsEnough(typeId: string): boolean {
  return ONE_ONLY.has(typeId)
}

/** What a service type is for in Starr, in the order they are offered. */
export const SERVICE_GROUPS = ['sources', 'servers', 'catalogs', 'private'] as const
export type ServiceGroup = (typeof SERVICE_GROUPS)[number]

export function serviceGroup(type: Pick<ServiceType, 'capabilities' | 'categories'>): ServiceGroup {
  if (type.categories.length > 0 && type.categories.every((c) => c === 'adult')) return 'private'
  if (type.capabilities.includes('libraries')) return 'servers'
  return type.capabilities.includes('requests') ? 'sources' : 'catalogs'
}

/** One role a service plays in a category (what removing it takes away). */
export type ServiceDependency = { category: CategoryName; role: RoleKind }

/** Every category role of `serviceId`, in category order. */
export function serviceDependencies(
  categories: CategorySettings[],
  serviceId: number,
): ServiceDependency[] {
  const out: ServiceDependency[] = []
  for (const c of categories) {
    if (c.catalogs.some((r) => r.serviceId === serviceId)) {
      out.push({ category: c.category, role: 'catalog' })
    }
    if (c.source?.serviceId === serviceId) out.push({ category: c.category, role: 'source' })
    if (c.consumers.some((r) => r.serviceId === serviceId)) {
      out.push({ category: c.category, role: 'consume' })
    }
  }
  return out
}

/** Where open albums move between Lidarr and Starr (`MoveOpenAlbums`). */
export const OPEN_ALBUMS = {
  pathname: '/admin/media/categories/music',
  hash: '#open-albums',
} as const

/** Where the music server members listen in is chosen. */
export const MUSIC_SERVER = {
  pathname: '/admin/media/categories/music',
  search: '?section=services',
  hash: '#open-in',
} as const

/** The services the admin runs (`OwnService`). */
export const OWN_SERVICES = {
  pathname: '/admin/media/services',
  hash: '#own-services',
} as const

/** Where the sorter is set up (`Sorter`). */
export const SORTER = {
  pathname: '/admin/media/services',
  hash: '#sorter',
} as const

/** Error code of an album that Lidarr monitors, but whose artist it does not (`requests.rs`). */
export const ARTIST_OFF = 'artist_not_monitored'

/** An admin-set address as a link target, only for `http(s)` (never `javascript:` and co). */
export function safeHttpUrl(raw: string): string | null {
  try {
    const url = new URL(raw)
    return url.protocol === 'http:' || url.protocol === 'https:' ? url.href : null
  } catch {
    return null
  }
}

/**
 * Whether two service URLs share scheme, host and port. A URL on another origin needs the API key
 * (or login) again, so a stored key never follows the address to another server.
 */
export function sameOrigin(a: string, b: string): boolean {
  try {
    return new URL(a.trim()).origin === new URL(b.trim()).origin
  } catch {
    return false
  }
}

/** Starr itself as the source of music: built in, without a service behind it. */
export function onWishlist(settings: Pick<CategorySettings, 'source'>): boolean {
  return settings.source?.adapterType === 'wishlist'
}

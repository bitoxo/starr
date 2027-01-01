import {
  ClapperboardIcon,
  CompassIcon,
  FilmIcon,
  HeadphonesIcon,
  HeartIcon,
  InboxIcon,
  ListChecksIcon,
  LockOpenIcon,
  MusicIcon,
  PodcastIcon,
  SearchIcon,
  ServerIcon,
  SettingsIcon,
  TvIcon,
  UsersIcon,
  type LucideIcon,
} from 'lucide-react'

import type { Category } from '@/components/CategoryDot'

/** One navigation target. `label` is a `common` i18n key. */
export interface NavEntry {
  to: string
  icon: LucideIcon
  label: string
  /** Active only on exactly `to` (default: also below it). */
  end?: boolean
  /** Active on these paths as well (e.g. Discover on category pages). */
  also?: RegExp
  /** Category items carry their dot (and stay icons in the rail). */
  dot?: Category
  /** Indented under the item before it. */
  sub?: boolean
}

/** A run of entries; groups are separated. */
export interface NavGroup {
  id: string
  items: NavEntry[]
}

export function isActive(entry: NavEntry, pathname: string): boolean {
  if (entry.also?.test(pathname)) return true
  if (pathname === entry.to) return true
  return !entry.end && pathname.startsWith(`${entry.to}/`)
}

const CATEGORY_ICON: Record<'movies' | 'series' | 'music' | 'podcasts', LucideIcon> = {
  movies: FilmIcon,
  series: TvIcon,
  music: MusicIcon,
  podcasts: PodcastIcon,
}

export type BrowseCategory = keyof typeof CATEGORY_ICON

export function isBrowseCategory(value: string): value is BrowseCategory {
  return value in CATEGORY_ICON
}

export const FOR_YOU: NavEntry = {
  to: '/for-you',
  icon: HeadphonesIcon,
  label: 'nav.forYou',
}

/**
 * The member navigation: Discover with the categories the member may browse, then Search, "For you"
 * (`forYou`: there is something on it), Requests and My services. The private area only
 * while the session has unlocked it — otherwise it is not in the list at all (absent, not hidden).
 */
export function memberNav(
  categories: BrowseCategory[],
  { forYou, privateOpen }: { forYou: boolean; privateOpen: boolean },
): NavGroup[] {
  const groups: NavGroup[] = [
    {
      id: 'browse',
      items: [
        { to: '/', icon: CompassIcon, label: 'nav.discover', end: true },
        ...categories.map((category) => ({
          to: `/discover/${category}`,
          icon: CATEGORY_ICON[category],
          label: `categories.${category}`,
          dot: category,
          sub: true,
        })),
      ],
    },
    {
      id: 'mine',
      items: [
        { to: '/search', icon: SearchIcon, label: 'nav.search' },
        ...(forYou ? [FOR_YOU] : []),
        { to: '/requests', icon: InboxIcon, label: 'nav.requests' },
        { to: '/services', icon: ServerIcon, label: 'nav.myServices' },
      ],
    },
  ]
  if (privateOpen) {
    groups.push({
      id: 'private',
      items: [
        {
          to: '/private',
          icon: LockOpenIcon,
          label: 'nav.private',
          // Browse, search and the scene, performer and studio pages.
          end: true,
          also: /^\/private\/(search|scenes|performers|studios)(\/|$)/,
        },
        { to: '/private/requests', icon: ListChecksIcon, label: 'nav.privateRequests', sub: true },
        { to: '/private/following', icon: HeartIcon, label: 'nav.privateFollowing', sub: true },
      ],
    })
  }
  return groups
}

export const ADMIN_SETTINGS = '/admin/media/categories'

/** The admin's five places; the pages within one are in `placeOf`. Inbox carries a count. */
export const ADMIN_PLACES: NavEntry[] = [
  { to: '/admin/inbox', icon: InboxIcon, label: 'nav.inbox' },
  {
    to: '/admin/requests',
    icon: ClapperboardIcon,
    label: 'nav.adminRequests',
    also: /^\/admin\/(downloads|album-notes)$/,
  },
  {
    to: '/admin/people/members',
    icon: UsersIcon,
    label: 'nav.people',
    also: /^\/admin\/(people\/|media\/accounts$)/,
  },
  { to: '/admin/media/services', icon: ServerIcon, label: 'nav.services' },
  { to: ADMIN_SETTINGS, icon: SettingsIcon, label: 'nav.settings', also: /^\/admin\/system\// },
]

/** A page within a place. `label` is a `common` i18n key. */
export type PlacePage = Pick<NavEntry, 'to' | 'label'>

const REQUESTS: PlacePage[] = [
  { to: '/admin/requests', label: 'nav.adminRequests' },
  { to: '/admin/downloads', label: 'nav.downloads' },
]
const ALBUM_NOTES: PlacePage = { to: '/admin/album-notes', label: 'nav.albumNotes' }
const PEOPLE: PlacePage[] = [
  { to: '/admin/people/members', label: 'nav.members' },
  { to: '/admin/people/invitations', label: 'nav.invitations' },
  { to: '/admin/people/announcements', label: 'nav.announcements' },
  { to: '/admin/media/accounts', label: 'nav.accounts' },
  { to: '/admin/people/admins', label: 'nav.admins' },
]

/** What an admin page belongs to, by what shows the way between its pages. */
export type Place =
  | { kind: 'tabs'; label: string; pages: PlacePage[] }
  /** One of many, which the page of the place lists. */
  | { kind: 'back'; label: string; to: string }

/**
 * The way from `pathname` to the other pages of its place; `null` where there is none. `albumNotes`:
 * members miss albums. Their page names itself also once the last one is gone.
 */
export function placeOf(pathname: string, { albumNotes }: { albumNotes: boolean }): Place | null {
  const within = ADMIN_PLACES.find((place) => isActive(place, pathname))
  switch (within?.label) {
    case 'nav.adminRequests':
      return {
        kind: 'tabs',
        label: within.label,
        pages: albumNotes || pathname === ALBUM_NOTES.to ? [...REQUESTS, ALBUM_NOTES] : REQUESTS,
      }
    case 'nav.people':
      return { kind: 'tabs', label: within.label, pages: PEOPLE }
    case 'nav.settings':
      return pathname === ADMIN_SETTINGS
        ? null
        : { kind: 'back', label: 'nav.allSettings', to: ADMIN_SETTINGS }
    default:
      return null
  }
}

export const ADMIN_INBOX = '/admin/inbox'

/** Navigation state that asks the shell to put focus into the search field on arrival. */
export const FOCUS_SEARCH = { focusSearch: true } as const

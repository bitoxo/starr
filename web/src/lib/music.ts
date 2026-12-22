import type { DiscographyAlbum, TitleCard } from '@/api/discover'

/** The groups an artist's discography is shown in, in this order. */
export const GROUPS = ['album', 'ep', 'single', 'other', 'secondary'] as const
export type DiscographyGroup = (typeof GROUPS)[number]

/** Live albums, compilations and the like go together, whatever their primary type. */
export function groupOf(album: DiscographyAlbum): DiscographyGroup {
  if (album.secondaryTypes.length > 0) return 'secondary'
  if (album.releaseType === 'album' || album.releaseType === 'ep') return album.releaseType
  if (album.releaseType === 'single') return 'single'
  return 'other'
}

/** How the albums of each group are ordered: as the server sends them (newest first) or by listens. */
export type DiscographyOrder = 'newest' | 'played'

/** Most listened first; albums without listens keep their order behind them (the sort is stable). */
function byListens(a: DiscographyAlbum, b: DiscographyAlbum): number {
  return (b.listens ?? -1) - (a.listens ?? -1)
}

/** The discography by group: only the category's release types unless `all`. */
export function discographyGroups(
  albums: DiscographyAlbum[],
  all: boolean,
  order: DiscographyOrder = 'newest',
): [DiscographyGroup, DiscographyAlbum[]][] {
  const shown = all ? albums : albums.filter((a) => a.inDefaultView)
  const ordered = order === 'played' ? [...shown].sort(byListens) : shown
  return GROUPS.map((group): [DiscographyGroup, DiscographyAlbum[]] => [
    group,
    ordered.filter((a) => groupOf(a) === group),
  ]).filter(([, items]) => items.length > 0)
}

/**
 * How many releases the discography shows by default: those of the category's release types, or all
 * of them for an artist with none (the server then sends the whole discography).
 */
export function defaultReleaseCount(albums: DiscographyAlbum[]): number {
  const inView = albums.filter((a) => a.inDefaultView).length
  return inView > 0 ? inView : albums.length
}

/**
 * "Select all" of one discography group: adds all of `ids` (its albums that can be chosen), or takes
 * them out once all are chosen. What is chosen in other groups stays.
 */
export function toggleGroup(ids: string[], selected: Set<string>): Set<string> {
  if (!ids.every((id) => selected.has(id))) return new Set([...selected, ...ids])
  return new Set([...selected].filter((id) => !ids.includes(id)))
}

export type SearchGroup = 'video' | 'artist' | 'album' | 'label' | 'podcast'

/**
 * Search results by kind: movies and series together, then artists, albums, labels, podcasts.
 * Empty groups are left out.
 */
export function searchGroups(cards: TitleCard[]): [SearchGroup, TitleCard[]][] {
  const groupOf = (card: TitleCard): SearchGroup =>
    card.kind === 'artist' ||
    card.kind === 'album' ||
    card.kind === 'label' ||
    card.kind === 'podcast'
      ? card.kind
      : 'video'
  return (['video', 'artist', 'album', 'label', 'podcast'] as const)
    .map((g): [SearchGroup, TitleCard[]] => [g, cards.filter((c) => groupOf(c) === g)])
    .filter(([, items]) => items.length > 0)
}

/** MusicBrainz's label types by the key their names have in `music.label.types`. */
const LABEL_TYPES = {
  'Original Production': 'originalProduction',
  'Bootleg Production': 'bootlegProduction',
  'Reissue Production': 'reissueProduction',
  Production: 'production',
  Imprint: 'imprint',
  Distributor: 'distributor',
  Holding: 'holding',
  Publisher: 'publisher',
  Manufacturer: 'manufacturer',
  'Rights Society': 'rightsSociety',
} as const

export type LabelTypeKey = (typeof LABEL_TYPES)[keyof typeof LABEL_TYPES]

/** The key of a label type MusicBrainz names (`Original Production`); null for other names. */
export function labelTypeKey(raw: string | null | undefined): LabelTypeKey | null {
  if (!raw) return null
  return Object.hasOwn(LABEL_TYPES, raw) ? LABEL_TYPES[raw as keyof typeof LABEL_TYPES] : null
}

/** How a label's years active read (`music.label.active.<key>`); null when nothing is known. */
export type ActiveYears =
  | { key: 'since'; from: number }
  | { key: 'range'; from: number; to: number }
  | { key: 'until'; to: number }
  | { key: 'endedSince'; from: number }
  | { key: 'ended' }

export function activeYears(label: {
  founded?: number | null
  dissolved?: number | null
  ended: boolean
}): ActiveYears | null {
  const { founded, dissolved, ended } = label
  if (founded != null && dissolved != null) return { key: 'range', from: founded, to: dissolved }
  if (dissolved != null) return { key: 'until', to: dissolved }
  if (founded != null)
    return ended ? { key: 'endedSince', from: founded } : { key: 'since', from: founded }
  return ended ? { key: 'ended' } : null
}

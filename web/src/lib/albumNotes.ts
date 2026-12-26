import {
  CircleCheckIcon,
  CircleSlashIcon,
  GaugeIcon,
  HourglassIcon,
  type LucideIcon,
  SearchIcon,
} from 'lucide-react'

import type { AdminAlbumNote, MyAlbumNote } from '@/api/albumNotes'
import { formatReleaseDay } from '@/lib/format'
import type { StateTone } from '@/lib/states'

/*
 * Albums members miss that MusicBrainz does not have yet. A note is no request: its few states
 * stand here, beside the table of request states (`lib/states.ts`).
 */

type Look = { tone: StateTone; icon: LucideIcon }

export const MY_NOTE: Record<MyAlbumNote['state'], Look> = {
  looking: { tone: 'info', icon: SearchIcon },
  found: { tone: 'info', icon: HourglassIcon },
  over_quota: { tone: 'warn', icon: GaugeIcon },
  available: { tone: 'ok', icon: CircleCheckIcon },
  closed: { tone: 'neutral', icon: CircleSlashIcon },
}

export const NOTE: Record<AdminAlbumNote['state'], Look> = {
  open: { tone: 'info', icon: SearchIcon },
  found: { tone: 'ok', icon: CircleCheckIcon },
  closed: { tone: 'neutral', icon: CircleSlashIcon },
}

/** `2026`, `2026-11` or `2026-11-20`, only as precisely as it is known. */
export function formatReleased(released: string): string {
  if (released.length === 4) return formatReleaseDay(`${released}-01-01`, 'year')
  if (released.length === 7) return formatReleaseDay(`${released}-01`, 'month')
  return formatReleaseDay(released)
}

/** Where to add an album to MusicBrainz, for its artist (`id`: MBID). */
export function addReleasePage(id: string): string {
  return `https://musicbrainz.org/release/add?artist=${encodeURIComponent(id)}`
}

/** An album's page at MusicBrainz (`id`: the release group's MBID). */
export function albumPage(id: string): string {
  return `https://musicbrainz.org/release-group/${encodeURIComponent(id)}`
}

/** The number in a Deezer id `deezer:<n>`; `null` for any other id. */
export function deezerNumber(id: string): number | null {
  const number = Number(/^deezer:([1-9][0-9]*)$/.exec(id)?.[1] ?? Number.NaN)
  return Number.isSafeInteger(number) ? number : null
}

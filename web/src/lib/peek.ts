import type { TFunction } from 'i18next'

import type { AlbumDetails, ArtistDetails, LabelDetails, TitleCard } from '@/api/discover'
import { formatDay, formatRegion, formatTrackLength } from '@/lib/format'
import { activeYears, labelTypeKey } from '@/lib/music'

/*
 * What the preview card shows of a title without a backdrop (albums, artists, labels, podcasts):
 * the "Info-first" layout. A kicker over the title, a subtitle under it, then a description or
 * a short list (tracks, newest albums), then the facts: a ruled sheet from SHEET_MIN facts on,
 * chips below that. Facts come from the card itself, so they are there when the card opens;
 * details only count when they were already cached at that moment (never fetched here).
 */

/** From this many facts on they show as the ruled sheet; fewer as chips. */
export const SHEET_MIN = 3

/** How many tracks or albums the short list shows. */
const ROWS = 3

/** One fact: its label (the sheet's left column) and its value. */
export interface PeekFact {
  key: string
  label: string
  value: string
  /** The fact as a chip reads on its own ("240 episodes"). */
  chip: string
  /** A number or date: tabular figures (`type-data`). */
  data: boolean
}

/** A line of the short list: a track or an album. */
export interface PeekRow {
  lead: string
  text: string
  trail?: string
}

/** Details of the title already in the query cache when the card opened. */
export interface PeekCache {
  album?: AlbumDetails
  artist?: ArtistDetails
  label?: LabelDetails
}

export interface Peek {
  /** Kind and type over the title ("EP · Live"). */
  kicker: string[]
  subtitle: string | null
  /** A podcast's overview, at most three lines; when there is one, no list. */
  description: string | null
  rows: PeekRow[]
  rowsTitle: string | null
  /** "+ 9 more" under the tracks. */
  more: string | null
  facts: PeekFact[]
  /** The facts as the ruled sheet (else chips). */
  sheet: boolean
}

function text(raw: string | null | undefined): string | null {
  const trimmed = raw?.trim()
  return trimmed ? trimmed : null
}

export function peekOf(card: TitleCard, cache: PeekCache, t: TFunction<'member'>): Peek {
  const facts: PeekFact[] = []
  const fact = (key: string, label: string, value: string, more: Partial<PeekFact> = {}) =>
    facts.push({ key, label, value, chip: value, data: false, ...more })
  const genres = (list: string[]) => {
    if (list.length > 0) fact('genres', t('discover.peek.genres'), list.slice(0, 3).join(', '))
  }
  const peek: Omit<Peek, 'facts' | 'sheet'> = {
    kicker: [t(`discover.kind.${card.kind}`)],
    subtitle: null,
    description: null,
    rows: [],
    rowsTitle: null,
    more: null,
  }

  switch (card.kind) {
    case 'album': {
      const { album } = cache
      const type = card.releaseType ?? album?.releaseType
      const secondary = card.secondaryTypes?.length ? card.secondaryTypes : album?.secondaryTypes
      peek.kicker = [
        type ? t(`music.types.${type}`) : t('discover.kind.album'),
        ...(secondary ?? []).map((s) => t(`music.secondary.${s}`)),
      ]
      // An album's overview is MusicBrainz's disambiguation ("deluxe edition"): it belongs with
      // the artist, not in the description, so the tracks still show.
      const note = text(card.overview) ?? text(album?.disambiguation)
      peek.subtitle = [text(card.artist), note].filter(Boolean).join(' · ') || null
      const date = card.releaseDate ?? album?.releaseDate
      const released = date ? formatDay(date) : card.year != null ? String(card.year) : null
      if (released) fact('released', t('discover.peek.released'), released, { data: true })
      if (album?.trackCount != null)
        fact('tracks', t('discover.peek.tracks'), String(album.trackCount), {
          chip: t('discover.peek.tracksCount', { count: album.trackCount }),
          data: true,
        })
      const labelName = text(album?.label)
      if (labelName) fact('label', t('discover.peek.label'), labelName)
      genres(album && album.genres.length > 0 ? album.genres : card.genres)
      if (album) {
        peek.rows = album.tracks.slice(0, ROWS).map((track) => ({
          lead: String(track.position).padStart(2, '0'),
          text: track.title,
          trail: track.lengthSeconds != null ? formatTrackLength(track.lengthSeconds) : undefined,
        }))
        const rest = album.tracks.length - ROWS
        peek.more = rest > 0 ? t('discover.peek.more', { count: rest }) : null
        peek.rowsTitle = peek.rows.length > 0 ? t('discover.peek.tracklist') : null
      }
      break
    }
    case 'artist': {
      const { artist } = cache
      // An artist's overview is MusicBrainz's disambiguation ("English rock band").
      peek.subtitle = text(card.overview) ?? text(artist?.disambiguation)
      genres(artist && artist.genres.length > 0 ? artist.genres : card.genres)
      if (artist) {
        peek.rows = artist.albums
          .filter((a) => a.inDefaultView)
          .slice(0, ROWS)
          .map((a) => ({ lead: a.year != null ? String(a.year) : '–', text: a.title }))
        peek.rowsTitle = peek.rows.length > 0 ? t('discover.peek.newest') : null
      }
      break
    }
    case 'label': {
      const { label } = cache
      peek.subtitle = text(card.overview) ?? text(label?.disambiguation)
      if (card.labelType) {
        const key = labelTypeKey(card.labelType)
        fact('type', t('discover.peek.type'), key ? t(`music.label.types.${key}`) : card.labelType)
      }
      if (card.country) fact('country', t('discover.peek.country'), formatRegion(card.country))
      const years = activeYears({
        founded: card.year,
        dissolved: card.dissolved,
        ended: card.ended ?? false,
      })
      if (years) {
        const value = t(`music.label.active.${years.key}`, years)
        // "Active since 1990" reads on its own; "founded 1990, closed" already says what it is.
        const prefixed = years.key === 'since' || years.key === 'range'
        fact('active', t('discover.peek.active'), value, {
          chip: prefixed ? t('discover.peek.activeChip', { years: value }) : value,
          data: years.key !== 'ended',
        })
      }
      if (label) {
        peek.rows = label.albums.slice(0, ROWS).map((a) => ({
          lead: a.year != null ? String(a.year) : '–',
          text: a.title,
          trail: a.artist,
        }))
        peek.rowsTitle = peek.rows.length > 0 ? t('discover.peek.newest') : null
      }
      break
    }
    case 'podcast': {
      if (card.explicit) peek.kicker.push(t('discover.peek.explicit'))
      peek.subtitle = text(card.artist)
      peek.description = text(card.overview)
      if (card.releaseDate) {
        const day = formatDay(card.releaseDate)
        fact('latest', t('discover.peek.latestEpisode'), day, {
          chip: t('discover.peek.latestChip', { date: day }),
          data: true,
        })
      }
      if (card.episodeCount != null)
        fact('episodes', t('discover.peek.episodes'), String(card.episodeCount), {
          chip: t('discover.peek.episodesCount', { count: card.episodeCount }),
          data: true,
        })
      genres(card.genres)
      break
    }
    default:
      // Movies and series keep their backdrop layout; scenes never reach a preview card.
      break
  }
  return { ...peek, facts, sheet: facts.length >= SHEET_MIN }
}

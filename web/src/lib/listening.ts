import type { ListeningSummary, TopPlays } from '@/api/plays'

/*
 * What the figures of a member's listening are worth showing. A section with too little behind it
 * is left out: no chart with one bar, no favourites that were each played once.
 */

const HOUR_MS = 3_600_000

/** Fewer plays say nothing about when somebody listens. */
const MIN_PLAYS_FOR_WEEK = 50

/** A ranking of fewer is no ranking. */
const MIN_RANKED = 3

/** Two years are a before and after, not a way through the years. */
const MIN_YEARS_TO_FOLLOW = 3

export type Year = ListeningSummary['years'][number]

/** Hours for a chart: whole ones, below ten with one decimal. */
export function chartHours(ms: number): number {
  const hours = ms / HOUR_MS
  return hours < 10 ? Math.round(hours * 10) / 10 : Math.round(hours)
}

/** Every year in order when at least two have hours, else `null`. */
export function comparableYears(summary: ListeningSummary): Year[] | null {
  return summary.years.filter((year) => year.msHeard > 0).length < 2 ? null : summary.years
}

/** The year with the most time heard; the earlier one of two equals. */
export function bestYear(years: Year[]): Year | undefined {
  return years.reduce<Year | undefined>(
    (best, year) => (best && best.msHeard >= year.msHeard ? best : year),
    undefined,
  )
}

/** The year is not over yet. */
export function isThisYear(year: number, now: Date = new Date()): boolean {
  return year === now.getFullYear()
}

/** How many years ago it was, on today's date. */
export function yearsAgo(year: number, now: Date = new Date()): number {
  return now.getFullYear() - year
}

export const KINDS = ['songs', 'albums', 'artists'] as const
export type Kind = (typeof KINDS)[number]

export interface Ranked {
  name: string
  /** Absent for an artist. */
  artist?: string
  /** The MusicBrainz ID of the artist (of whose song or album it is), where known. */
  artistMbid?: string | null
  plays: number
}

/** The rankings worth showing: at least three entries, the first one played more than once. */
export function rankings(top: TopPlays): { kind: Kind; entries: Ranked[] }[] {
  const title = (entry: TopPlays['songs'][number]): Ranked => ({
    name: entry.title,
    artist: entry.artist,
    artistMbid: entry.artistMbid,
    plays: entry.plays,
  })
  const all: Record<Kind, Ranked[]> = {
    songs: top.songs.map(title),
    albums: top.albums.map(title),
    artists: top.artists.map(({ name, mbid, plays }) => ({ name, artistMbid: mbid, plays })),
  }
  return KINDS.map((kind) => ({ kind, entries: all[kind] })).filter(
    ({ entries }) => entries.length >= MIN_RANKED && (entries[0]?.plays ?? 0) > 1,
  )
}

/** The hour of the week (0–167, Monday 0:00 first) with the most time, or `null` for too few plays. */
export function peakHour(top: TopPlays): number | null {
  if (top.plays < MIN_PLAYS_FOR_WEEK || top.msHeard === 0) return null
  const hours = top.week.flat()
  return hours.indexOf(Math.max(...hours))
}

/** The step of an amount on the scale: 0 (next to nothing) to 4 (much). */
export function step(amount: number, max: number): 0 | 1 | 2 | 3 | 4 {
  const part = max > 0 ? amount / max : 0
  if (part < 0.04) return 0
  return (Math.min(3, Math.floor(part * 4)) + 1) as 1 | 2 | 3 | 4
}

/** An artist of the chart over the years. */
export interface ArtistLine {
  name: string
  /** Where known. */
  mbid?: string | null
  /** Time heard in each year. */
  ms: number[]
  /** The most in one year, and which year that was: the earlier one of two equals. */
  most: number
  bestYear: number
}

export interface ArtistsOverTime {
  years: number[]
  /** By their best year, the one heard more first when it is the same. */
  rows: ArtistLine[]
  /** The artist heard most among those with the earliest best year, and with the latest. */
  first: ArtistLine
  last: ArtistLine
}

/**
 * The artists heard longest, in the order of their best years, without those who would be next to
 * nothing in every year beside the others. `null` when there is too little to follow: fewer than
 * three years with hours, fewer than three artists, or not an hour of anybody in any year.
 */
export function artistsOverTime(summary: ListeningSummary): ArtistsOverTime | null {
  if (summary.years.filter((year) => year.msHeard > 0).length < MIN_YEARS_TO_FOLLOW) return null
  const years = summary.years.map(({ year }) => year)
  const most = Math.max(...summary.artistYears.flatMap((artist) => artist.msHeard))
  const rows = summary.artistYears
    .map(({ name, mbid, msHeard }) => {
      const best = Math.max(...msHeard)
      return { name, mbid, ms: msHeard, most: best, bestYear: years[msHeard.indexOf(best)] ?? 0 }
    })
    .filter((row) => step(row.most, most) > 0)
    .sort((a, b) => a.bestYear - b.bestYear || b.most - a.most)
  const first = rows[0]
  const last = rows.find((row) => row.bestYear === rows.at(-1)?.bestYear)
  if (!first || !last || rows.length < MIN_RANKED || most < HOUR_MS) return null
  return { years, rows, first, last }
}

/** Forgotten favourites when there are at least three, as for every ranking. */
export function forgotten(summary: ListeningSummary): ListeningSummary['forgotten'] {
  return summary.forgotten.length < MIN_RANKED ? [] : summary.forgotten
}

type Day = ListeningSummary['onThisDay'][number]

/** The day with the most plays; the latest of equals, as the days come latest first. */
export function fullestDay(days: Day[]): Day | undefined {
  return days.reduce<Day | undefined>(
    (best, day) => (best && best.plays >= day.plays ? best : day),
    undefined,
  )
}

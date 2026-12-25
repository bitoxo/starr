import type { HeardArtist } from '@/api/heardArtists'

/*
 * Ticking artists to follow while Starr still finds out who they are. A tick belongs to a name, so
 * it stays when the name is matched later; what is followed are the artists behind the names, each
 * once.
 */

export const PRESETS = ['top25', 'top50', 'hours'] as const
export type Preset = (typeof PRESETS)[number]

/** "All from 5 hours". */
export const PRESET_HOURS = 5

const HOUR_MS = 3_600_000

/** The list with the picks that are not stored yet, as it will be with them. */
export function withPicks(
  artists: HeardArtist[],
  picks: readonly { name: string; mbid: string | null }[],
): HeardArtist[] {
  if (picks.length === 0) return artists
  const picked = new Map(picks.map(({ name, mbid }) => [name, mbid]))
  return artists.map((artist) => {
    const mbid = picked.get(artist.name)
    if (mbid === undefined) return artist
    const following = mbid !== null && artists.some((a) => a.mbid === mbid && a.following)
    return { ...artist, mbid, following, state: mbid === null ? 'dismissed' : 'matched' }
  })
}

/** Whether following the artist is possible, or may be once Starr knows who it is. */
export function canTick({ state, following }: HeardArtist): boolean {
  return !following && state !== 'notFound' && state !== 'dismissed'
}

/** The names a preset ticks, from the list as it comes: the longest heard first. */
export function presetNames(artists: readonly HeardArtist[], preset: Preset): Set<string> {
  const chosen =
    preset === 'hours'
      ? artists.filter(({ msHeard }) => msHeard >= PRESET_HOURS * HOUR_MS)
      : artists.slice(0, preset === 'top25' ? 25 : 50)
  return new Set(chosen.filter(canTick).map(({ name }) => name))
}

/** The names shown as ticked: those ticked, and other names of the same artists. */
export function tickedWith(
  artists: readonly HeardArtist[],
  ticked: ReadonlySet<string>,
): Set<string> {
  const able = artists.filter(canTick)
  const ids = new Set(able.filter(({ name }) => ticked.has(name)).map(({ mbid }) => mbid))
  return new Set(
    able.filter(({ name, mbid }) => ticked.has(name) || (mbid && ids.has(mbid))).map((a) => a.name),
  )
}

/** The ticks after a tap on `name`, which counts for every name of that artist. */
export function toggled(
  artists: readonly HeardArtist[],
  ticked: ReadonlySet<string>,
  name: string,
): Set<string> {
  const next = new Set(ticked)
  if (!tickedWith(artists, ticked).has(name)) return next.add(name)
  const mbid = artists.find((artist) => artist.name === name)?.mbid
  for (const artist of artists) {
    if (artist.name === name || (mbid && artist.mbid === mbid)) next.delete(artist.name)
  }
  return next
}

/** For names of an artist who is in the list already: the first, most heard name. */
export function sameArtistAs(artists: readonly HeardArtist[]): Map<string, string> {
  const first = new Map<string, string>()
  const same = new Map<string, string>()
  for (const { mbid, name } of artists) {
    if (!mbid) continue
    const known = first.get(mbid)
    if (known === undefined) first.set(mbid, name)
    else same.set(name, known)
  }
  return same
}

/** What following the ticked names does now, and what of them has to wait. */
export function whatFollows(artists: readonly HeardArtist[], ticked: ReadonlySet<string>) {
  const chosen = artists.filter((artist) => canTick(artist) && ticked.has(artist.name))
  return {
    mbids: [...new Set(chosen.flatMap(({ mbid }) => mbid ?? []))],
    /** Names nobody has looked up yet. */
    open: chosen.filter(({ state }) => state === 'open').length,
    /** Names that fit several artists. */
    toChoose: chosen.filter(({ state }) => state === 'choose').map(({ name }) => name),
  }
}

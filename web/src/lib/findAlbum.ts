import type { TitleCard } from '@/api/discover'

/** An album by its names, as a listening history has them. */
export interface WantedAlbum {
  title: string
  artist: string
  /** A song on it. */
  song: string
  /** How many different songs of it are known. */
  songs: number
}

/** The longest text the search takes. */
const MAX_QUERY = 200

/** With so many songs an album is no single, which often shares its name. */
const NO_SINGLE = 4

const query = (...names: string[]) => names.join(' ').slice(0, MAX_QUERY).trim()

/** Without what follows the song's title, such as "- Live" or "(feat. …)": it finds less. */
export const songQuery = (album: WantedAlbum) =>
  query(album.artist, album.song.replace(/(\S)\s+(?:[([]|- ).*$/, '$1'))

/** A name without case, accents and punctuation; as it is when nothing else is left. */
function plain(name: string): string {
  const lower = name.toLowerCase()
  const letters = lower
    .replaceAll('&', ' and ')
    .normalize('NFKD')
    .replace(/\p{M}/gu, '')
    .replace(/['’.]/g, '')
    .replace(/[^\p{L}\p{N}]+/gu, ' ')
    .trim()
  return letters || lower
}

/**
 * Notes after a title that speak of nothing but the edition. Only words known for that count, as in
 * the server's comparison: "(Acoustic Version)" is another recording.
 */
const NOTE = /^(.*\S)\s*(?:[([]([^()[\]]+)[)\]]|\s-\s(.+))$/
const SAYS =
  /^(?:remaster\w*|explicit|mono|stereo|deluxe|anniversary|bonus|original|album|expanded|special|limited|super|collectors)$/
const BESIDE = /^(?:version|edition|digital|digitally|tracks?|in|en|the|\d+(?:st|nd|rd|th)?)$/

function dropEdition(title: string): string {
  const [, before, bracketed, dashed] = NOTE.exec(title.trim()) ?? []
  const words = plain(bracketed ?? dashed ?? '').split(' ')
  return before &&
    words.some((word) => SAYS.test(word)) &&
    words.every((word) => SAYS.test(word) || BESIDE.test(word))
    ? dropEdition(before)
    : title
}

const withoutEdition = (title: string) => plain(dropEdition(title))

/** Without the edition, which catalogs often leave out of the title. */
export const albumQuery = (album: WantedAlbum) => query(album.artist, dropEdition(album.title))

const artistName = (name: string) => plain(name).replace(/^the (?=.)/, '')

/** The same artist, or the one that comes first in the credit. */
function isBy(credit: string | null | undefined, artist: string): boolean {
  if (!credit) return false
  const first = credit.split(/\s*[,;&/]\s*|\s+(?:and|x|feat\.?|ft\.?|featuring)\s+/i)[0] ?? credit
  return [credit, first].some((name) => artistName(name) === artistName(artist))
}

/**
 * The albums among the hits that can be meant: the same artist and the same title, or if there is
 * none, the same title in another edition.
 */
export function albumsMeant(wanted: WantedAlbum, cards: TitleCard[]): string[] {
  const byArtist = cards.filter(
    (card) =>
      card.kind === 'album' &&
      isBy(card.artist, wanted.artist) &&
      !(wanted.songs >= NO_SINGLE && card.releaseType === 'single'),
  )
  for (const name of [plain, withoutEdition]) {
    const ids = new Set(
      byArtist.filter((card) => name(card.title) === name(wanted.title)).map((card) => card.id),
    )
    if (ids.size > 0) return [...ids]
  }
  return []
}

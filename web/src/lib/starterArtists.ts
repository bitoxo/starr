/** The most artists one invitation carries (the server's limit too). */
export const MAX_STARTER_ARTISTS = 100

/** An artist an invitation follows: the MusicBrainz ID and, if known, the name. */
export interface StarterArtist {
  id: string
  name?: string
  /** Tells same-named artists apart in the dialog; not sent. */
  disambiguation?: string
}

const MBID = '[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}'
/** A bare ID, or a link to `…/artist/<id>` on MusicBrainz or a mirror. */
const ARTIST = new RegExp(
  `^(?:(?:https?://)?[^/\\s]+/artist/(${MBID})(?:[/?#]\\S*)?|(${MBID}))$`,
  'i',
)

/** The artist IDs in pasted text, one per line, and every line that names none. */
export function parseArtistLines(text: string): { ids: string[]; invalid: string[] } {
  const ids: string[] = []
  const invalid: string[] = []
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim()
    if (!line) continue
    const match = ARTIST.exec(line)
    const id = match?.[1] ?? match?.[2]
    if (id) ids.push(id.toLowerCase())
    else invalid.push(line)
  }
  return { ids, invalid }
}

/** Artists picked by search, then those pasted, each once. */
export function starterArtists(
  picked: readonly StarterArtist[],
  pasted: readonly string[],
): StarterArtist[] {
  const known = new Set(picked.map((a) => a.id))
  return [...picked, ...[...new Set(pasted)].filter((id) => !known.has(id)).map((id) => ({ id }))]
}

/** What the admin entered: artists picked by search, and the pasted text as typed. */
export interface StarterDraft {
  picked: StarterArtist[]
  pasted: string
}

export const EMPTY_STARTER_DRAFT: StarterDraft = { picked: [], pasted: '' }

/** The artists a draft stands for, the lines that name none, and whether it can be sent. */
export function readStarterDraft({ picked, pasted }: StarterDraft) {
  const { ids, invalid } = parseArtistLines(pasted)
  const artists = starterArtists(picked, ids)
  return { artists, invalid, ok: invalid.length === 0 && artists.length <= MAX_STARTER_ARTISTS }
}

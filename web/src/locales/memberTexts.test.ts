import { describe, expect, it } from 'vitest'

/*
 * Members get a streaming app, not a view into Starr's plumbing: the texts they can read never name
 * the services behind it or call anything a "catalog". Admin detail lives in `admin.json`, in
 * `_admin` variants of shared texts (shown only to an admin, see `useApiErrorMessage`) and in the
 * few paths listed below.
 */

const files = import.meta.glob<Record<string, unknown>>(
  ['./*/member.json', './*/common.json', './*/auth.json'],
  { eager: true, import: 'default' },
)

const FORBIDDEN =
  /musicbrainz|deezer|lidarr|radarr|sonarr|whisparr|tmdb|tvdb|stashdb|harmony|catalog|katalog/i

/** Keys members never see, or that must keep a name; a trailing dot covers a subtree. */
const NOT_FOR_MEMBERS: Record<string, readonly string[]> = {
  member: [
    // Only for an admin looking through a member's eyes (member view): how to fix it.
    'music.adminHelp.',
    // The link to MusicBrainz's own form: whoever follows it adds the album there.
    'missing.musicbrainz.',
    // The score is TMDB's own; it is read out to screen readers next to the number.
    'title.rating',
  ],
  common: [
    // Errors only admin screens can cause (category and service settings; admin-only endpoints).
    'apiErrors.album_notes.unknown_album',
    'apiErrors.validation.relevance_language',
    'apiErrors.validation.relevance_not_offered',
    'apiErrors.categories.follow_cap_not_offered',
    'apiErrors.categories.no_request_flow',
    'apiErrors.categories.not_a_catalog',
    'apiErrors.services.deezer_exists',
    // Data credits the providers' terms ask for.
    'attribution.tmdb',
  ],
  auth: [
    // The service URL field, only in the admin's service dialogs.
    'validation.url',
  ],
}

/**
 * Service names members do read, on purpose. They are not in the texts: the strings take the name
 * from the API in a variable, so the check above cannot see them. Documented here as the known
 * exceptions (a new one belongs on this list with its reason); each must keep its variable.
 */
const NAMED_FOR_MEMBERS: readonly { ns: string; key: string; reason: string }[] = [
  {
    ns: 'member',
    key: 'category.credit.genres',
    // "Genres from MusicBrainz (CC BY-NC-SA)" under Discover → Music.
    reason: 'The genre licence (CC BY-NC-SA) asks for the credit to name its source.',
  },
  {
    ns: 'member',
    key: 'title.openIn',
    // "Open in Emby" / "Open in Navidrome" on a title the member can play.
    reason: "The member's own action: it opens their media server, which they know by name.",
  },
  {
    ns: 'member',
    key: 'private.openIn',
    reason: "The member's own action in the private area: it opens their media server.",
  },
  {
    ns: 'common',
    key: 'journey.openIn',
    reason: "The member's own action on a ready request: it opens their media server.",
  },
]

function flatten(value: unknown, prefix = '', out = new Map<string, string>()) {
  if (typeof value === 'string') {
    out.set(prefix, value)
  } else if (value && typeof value === 'object') {
    for (const [key, inner] of Object.entries(value)) {
      flatten(inner, prefix ? `${prefix}.${key}` : key, out)
    }
  }
  return out
}

/** Every member-facing string of `strings` (one namespace) that names what members never see. */
function serviceNames(ns: string, strings: object): string[] {
  const skipped = NOT_FOR_MEMBERS[ns] ?? []
  const skip = (key: string) =>
    key.endsWith('_admin') ||
    skipped.some((path) => (path.endsWith('.') ? key.startsWith(path) : key === path))
  return [...flatten(strings)]
    .filter(([key, text]) => !skip(key) && FORBIDDEN.test(text))
    .map(([key, text]) => `${ns}:${key}: ${text}`)
}

describe('member texts name no service', () => {
  it('finds the files', () => {
    expect(Object.keys(files).length).toBeGreaterThanOrEqual(6)
  })

  it.each(Object.keys(files).map((path) => [path] as const))('%s', (path) => {
    const ns = /\/(\w+)\.json$/.exec(path)?.[1] ?? ''
    expect(serviceNames(ns, files[path] ?? {})).toEqual([])
  })

  it.each(NAMED_FOR_MEMBERS.map((n) => [`${n.ns}:${n.key}`, n] as const))(
    'names a service only through its variable: %s',
    (_, { ns, key, reason }) => {
      expect(reason).not.toBe('')
      for (const [path, strings] of Object.entries(files)) {
        if (!path.endsWith(`/${ns}.json`)) continue
        const text = flatten(strings).get(key)
        expect(text, `${path}: ${key}`).toMatch(/\{\{\w+\}\}/)
      }
    },
  )

  it('catches names in any case, but not in admin variants or listed paths', () => {
    const strings = {
      a: 'Not in MusicBrainz yet.',
      b: { c: 'The CATALOG is down.', c_admin: 'Check TMDB under Services.' },
      music: { adminHelp: { add: 'Add it to MusicBrainz' } },
      d: 'Fine words only.',
    }
    expect(serviceNames('member', strings)).toEqual([
      'member:a: Not in MusicBrainz yet.',
      'member:b.c: The CATALOG is down.',
    ])
  })
})

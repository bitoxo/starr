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
    // The score is TMDB's own; it is read out to screen readers next to the number.
    'title.rating',
  ],
  common: [
    // Errors only admin screens can cause (category and service settings; admin-only endpoints).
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

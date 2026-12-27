import { CATEGORIES } from '@/api/members'

/*
 * Fixtures of the account warnings: two members on a video server (Jellyfin) and a music server
 * without an off switch (Navidrome). Alex has every category, Sam only movies.
 */

type State = 'live' | 'paused' | 'planOnly'

export function mediaServer(
  id: number,
  name: string,
  adapterType: string,
  state: State = 'live',
  lastError: string | null = null,
) {
  return {
    id,
    name,
    adapterType,
    baseUrl: 'http://server.example.org',
    capabilities: ['accounts', 'libraries'],
    notices: [],
    lastError,
    writes: { kind: 'accounts', state, automatic: false },
    createdAt: '2026-11-01T12:00:00Z',
    updatedAt: '2026-11-01T12:00:00Z',
  }
}

export const JELLYFIN = 2
export const NAVIDROME = 3

export const jellyfin = (state?: State, lastError?: string) =>
  mediaServer(JELLYFIN, 'Jellyfin', 'jellyfin', state, lastError)
export const navidrome = (state?: State, lastError?: string) =>
  mediaServer(NAVIDROME, 'Navidrome', 'navidrome', state, lastError)

function role(id: number, serviceId: number, serviceName: string, libraries: string[]) {
  return {
    id,
    serviceId,
    serviceName,
    adapterType: serviceName.toLowerCase(),
    libraries: libraries.map((name) => ({ id: `lib-${name}`, name })),
  }
}

const CONSUMERS: Record<string, ReturnType<typeof role>[]> = {
  movies: [role(11, JELLYFIN, 'Jellyfin', ['Films', 'Kids'])],
  series: [role(12, JELLYFIN, 'Jellyfin', ['Shows'])],
  music: [role(13, NAVIDROME, 'Navidrome', ['Songs'])],
}

export const WATCHED = CATEGORIES.map((category) => ({
  category,
  enabled: true,
  requestFlow: category !== 'audiobooks',
  catalogFlow: false,
  sourceFlow: false,
  discoverReady: true,
  requestsReady: true,
  musicbrainzNeeded: false,
  catalogs: [],
  source: null,
  operatorStatement: null,
  consumers: CONSUMERS[category] ?? [],
  defaultRelevance: {
    originalLanguages: [],
    providerRegion: null,
    providers: [],
    releaseRegion: null,
    excludedGenres: [],
  },
}))

export const entitlements = (...on: string[]) =>
  CATEGORIES.map((category) => ({
    category,
    enabled: on.includes(category),
    requestMode: 'approval' as const,
  }))

function member(id: number, username: string, displayName: string, categories: string[]) {
  return {
    id,
    username,
    displayName,
    status: 'active' as const,
    passwordSet: true,
    createdAt: '2026-11-01T08:00:00Z',
    entitlements: entitlements(...categories),
  }
}

export const ALEX = member(7, 'alex', 'Alex', ['movies', 'series', 'music'])
export const SAM = member(8, 'sam', 'Sam', ['movies'])

export function linked(serviceId: number, name: string, more: object = {}) {
  return {
    serviceId,
    decision: 'linked',
    state: 'managed',
    account: { remoteId: `r-${serviceId}-${name}`, username: name },
    origin: 'adopted',
    password: 'deferred',
    linkedUsername: name,
    lockedByStarr: false,
    steps: [],
    ...more,
  }
}

/** The account of a member as the server's own list has it (`/services/{id}/accounts`). */
export const foreign = (member: { id: number; username: string }, more: object = {}) => ({
  remoteId: `r-${member.username}`,
  username: member.username,
  linkedMember: { id: member.id, username: member.username },
  enabled: true,
  privileged: false,
  lockedByService: false,
  lockedByStarr: false,
  serviceUser: false,
  missingRuns: 0,
  ...more,
})

export const undecided = (serviceId: number, more: object = {}) => ({
  serviceId,
  decision: 'undecided',
  state: 'undecided',
  lockedByStarr: false,
  steps: [],
  ...more,
})

export function matrixOf(...rows: [Omit<typeof ALEX, 'status'> & { status: string }, object[]][]) {
  return {
    services: [
      { id: JELLYFIN, name: 'Jellyfin', adapterType: 'jellyfin', disablesByPassword: false },
      { id: NAVIDROME, name: 'Navidrome', adapterType: 'navidrome', disablesByPassword: true },
    ],
    members: rows.map(([m, cells]) => ({
      id: m.id,
      username: m.username,
      displayName: m.displayName,
      status: m.status,
      cells,
    })),
  }
}

/** Both have an account on Jellyfin, Alex also one on Navidrome. */
export const MATRIX = matrixOf(
  [ALEX, [linked(JELLYFIN, 'alex'), linked(NAVIDROME, 'alex')]],
  [SAM, [linked(JELLYFIN, 'sam'), undecided(NAVIDROME)]],
)

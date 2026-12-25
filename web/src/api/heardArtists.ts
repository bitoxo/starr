import { useMutation, useMutationState, useQuery, useQueryClient } from '@tanstack/react-query'

import { withPicks } from '@/lib/followArtists'

import { api } from './client'
import { unwrap } from './errors'
import { FOLLOWS } from './follows'
import type { components } from './schema'

/** Beside the plays it is made of (`api/plays.ts`). */
const HEARD_ARTISTS = ['me', 'plays', 'artists'] as const

type HeardArtists = components['schemas']['MyHeardArtists']
export type HeardArtist = components['schemas']['MyHeardArtist']
export type ArtistCandidate = components['schemas']['ArtistCandidate']

/** How often to look for more: while names are looked up, and while that waits for better times. */
const RUNNING_MS = 3_000
const PAUSED_MS = 30_000

/** The artists the member plays most, the longest heard first; read again while names are found. */
export function useHeardArtists() {
  return useQuery({
    queryKey: HEARD_ARTISTS,
    queryFn: () => unwrap(api.GET('/api/v1/me/plays/artists')),
    refetchInterval: (query) =>
      ({ running: RUNNING_MS, paused: PAUSED_MS, idle: false as const })[
        query.state.data?.matching ?? 'idle'
      ],
  })
}

/** Have the names looked up that nobody has looked up yet; again changes nothing. */
export function useMatchArtists() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => unwrap(api.POST('/api/v1/me/plays/artists/matching')),
    onSuccess: () => client.invalidateQueries({ queryKey: HEARD_ARTISTS }),
  })
}

/** Picks and following are sent one after another: a later answer for a name is stored last, and
 * following waits until the server knows who was picked. */
const IN_ORDER = { id: 'heard-artists' }
const PICK = [...HEARD_ARTISTS, 'pick'] as const

const say = (body: components['schemas']['PickHeardArtist']) =>
  unwrap(api.PUT('/api/v1/me/plays/artists/match', { body }))

export interface ArtistPick {
  name: string
  /** `null`: none of the candidates. */
  mbid: string | null
  /** The name was settled before: the server takes another artist only once that is taken back. */
  again: boolean
  /** Whether the name was ticked before, to go back to if this fails. */
  wasTicked: boolean
}

/** Say who a name is. Until that is stored and read back, see {@link usePendingPicks}. */
export function usePickArtist(onFailed: (error: Error, pick: ArtistPick) => void) {
  const client = useQueryClient()
  return useMutation({
    mutationKey: PICK,
    scope: IN_ORDER,
    mutationFn: async ({ name, mbid, again }: ArtistPick) => {
      if (again && mbid) await say({ name, mbid: null })
      return say({ name, mbid })
    },
    // Here and not at the call: of several picks in a row each has to report its failure.
    onError: onFailed,
    // Stored: from here on it belongs to the list, whatever is read when.
    onSuccess: (_stored, pick) =>
      client.setQueryData<HeardArtists>(
        HEARD_ARTISTS,
        (list) => list && { ...list, artists: withPicks(list.artists, [pick]) },
      ),
    // Waited for, so what is sent next starts from the list as it is now.
    onSettled: () => client.invalidateQueries({ queryKey: HEARD_ARTISTS }),
  })
}

/** The picks on their way to the server, the first one first. */
export function usePendingPicks(): ArtistPick[] {
  return useMutationState({
    filters: { mutationKey: PICK, status: 'pending' },
    select: (mutation) => mutation.state.variables as ArtistPick,
  })
}

/** Follow the artists with these IDs in one go. */
export function useFollowArtists() {
  const client = useQueryClient()
  return useMutation({
    scope: IN_ORDER,
    mutationFn: (mbids: string[]) => {
      // Picks made just before are stored by now. One that failed must not keep the others back:
      // the server takes all or none.
      const list = client.getQueryData<HeardArtists>(HEARD_ARTISTS)
      const known = new Set(list?.artists.map(({ mbid }) => mbid))
      const body = { mbids: mbids.filter((mbid) => known.has(mbid)) }
      return unwrap(api.POST('/api/v1/me/plays/artists/follows', { body }))
    },
    // Waited for: the rows say "Following" when the button is free again. After a failure, too:
    // the list may have changed, and some may be followed.
    onSettled: () =>
      Promise.all([
        client.invalidateQueries({ queryKey: HEARD_ARTISTS }),
        client.invalidateQueries({ queryKey: FOLLOWS }),
      ]),
  })
}

import { useIsMutating, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { api } from './client'
import { ApiError, unwrap } from './errors'
import { LEAVING_LIDARR } from './leavingLidarr'
import { jobFinished } from './runs'
import type { components } from './schema'

export type WatchedArtists = components['schemas']['WatchedArtistsDto']
export type WatchedArtist = components['schemas']['WatchedArtistDto']
export type WatchedArtistObstacle = components['schemas']['WatchedArtistObstacle']
export type WatchedArtistResult = components['schemas']['WatchedArtistResult']

const ALL = ['watched-artists'] as const
const listKey = (serviceId: number) => [...ALL, serviceId] as const

const at = (id: number) => ({ params: { path: { id } } })

/** The artists a Lidarr looks for new albums of by itself, as Starr read them last. */
export function useWatchedArtists(serviceId: number) {
  return useQuery({
    queryKey: listKey(serviceId),
    queryFn: () => unwrap(api.GET('/api/v1/services/{id}/watched-artists', at(serviceId))),
  })
}

/** How far the way out of Lidarr is depends on them, and a follow counts at every Lidarr. */
function useOutdated() {
  const client = useQueryClient()
  return () =>
    Promise.all([
      client.invalidateQueries({ queryKey: ALL }),
      client.invalidateQueries({ queryKey: LEAVING_LIDARR }),
    ])
}

/**
 * Read the artists from Lidarr. It goes on while the dialog is closed; `reading` until the new list
 * is there. Why Lidarr could not be read is the list's `error`.
 */
export function useReadWatchedArtists(serviceId: number) {
  const outdated = useOutdated()
  const mutationKey = ['read-watched-artists', serviceId]
  const read = useMutation({
    mutationKey,
    mutationFn: async () => {
      const { jobId } = await unwrap(
        api.POST('/api/v1/services/{id}/watched-artists/refresh', at(serviceId)),
      )
      const run = await jobFinished(jobId)
      if (run?.state !== 'succeeded') throw new ApiError('unavailable', 0)
    },
    onSettled: outdated,
  })
  return { ...read, reading: useIsMutating({ mutationKey }) > 0 }
}

/** Have a member follow artists of the list, from today on. */
export function useFollowWatchedArtists(serviceId: number) {
  const outdated = useOutdated()
  return useMutation({
    mutationFn: (body: components['schemas']['FollowWatchedArtists']) =>
      unwrap(api.POST('/api/v1/services/{id}/watched-artists/follows', { ...at(serviceId), body })),
    // Also after a failure: some may be followed.
    onSettled: outdated,
  })
}

/** Say that the artists nobody follows are left on purpose, or take that back. */
export function useSettleWatchedArtists(serviceId: number) {
  const outdated = useOutdated()
  return useMutation({
    mutationFn: (settled: boolean) =>
      unwrap(
        api.PUT('/api/v1/services/{id}/watched-artists/settled', {
          ...at(serviceId),
          body: { settled },
        }),
      ),
    onSettled: outdated,
  })
}

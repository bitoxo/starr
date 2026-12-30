import { useQuery } from '@tanstack/react-query'

import { api } from './client'
import { unwrap } from './errors'
import type { components } from './schema'

export type LeavingLidarrState = components['schemas']['LeavingLidarrState']
export type LeavingStep = components['schemas']['LeavingStep']

/** Outdated by whatever changes the services of music or its source. */
export const LEAVING_LIDARR = ['leaving-lidarr'] as const

/** How far the admin is on the way out of Lidarr. */
export function useLeavingLidarr() {
  return useQuery({
    queryKey: LEAVING_LIDARR,
    queryFn: () => unwrap(api.GET('/api/v1/admin/leaving-lidarr')),
    // Albums arrive and services call while the page is open.
    refetchInterval: 30_000,
  })
}

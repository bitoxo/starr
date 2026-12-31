import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { api } from './client'
import { unwrap } from './errors'
import { LEAVING_LIDARR } from './leavingLidarr'
import type { components } from './schema'

export type AcquisitionService = components['schemas']['AcquisitionService']
export type AcquisitionRole = components['schemas']['AcquisitionRole']
export type MusicQuality = components['schemas']['MusicQuality']

const SERVICES = ['acquisition-services'] as const
const QUALITY = ['music-quality'] as const

/** The services the admin runs, in their order, and Starr's sorter; never their keys. */
export function useAcquisitionServices({ enabled = true }: { enabled?: boolean } = {}) {
  return useQuery({
    queryKey: SERVICES,
    enabled,
    queryFn: () => unwrap(api.GET('/api/v1/admin/acquisition-services')),
    // One that stops calling is silent while the page is open.
    refetchInterval: 60_000,
  })
}

/** Whether only the admin brings albums: no service of theirs does right now. */
export function useOnlyByHand(enabled: boolean): boolean {
  const services = useAcquisitionServices({ enabled }).data
  return (
    enabled &&
    services !== undefined &&
    !services.some((s) => s.role === 'adapter' && s.state !== 'paused')
  )
}

function useServiceMutation<Input, Result>(mutationFn: (input: Input) => Promise<Result>) {
  const client = useQueryClient()
  return useMutation({
    // A new key is in the answer and nowhere else: nothing of it stays in the cache.
    gcTime: 0,
    mutationFn,
    // Also after a refusal: somebody else may have changed them.
    onSettled: () => {
      void client.invalidateQueries({ queryKey: LEAVING_LIDARR })
      return client.invalidateQueries({ queryKey: SERVICES })
    },
  })
}

export function useAddAcquisitionService() {
  return useServiceMutation((body: { name: string; role: AcquisitionRole }) =>
    unwrap(api.POST('/api/v1/admin/acquisition-services', { body })),
  )
}

export function useReplaceAcquisitionKey() {
  return useServiceMutation((id: number) =>
    unwrap(api.POST('/api/v1/admin/acquisition-services/{id}/key', { params: { path: { id } } })),
  )
}

export function useChangeAcquisitionService() {
  return useServiceMutation(({ id, ...body }: { id: number; name?: string; paused?: boolean }) =>
    unwrap(
      api.PATCH('/api/v1/admin/acquisition-services/{id}', { params: { path: { id } }, body }),
    ),
  )
}

export function useOrderAcquisitionServices() {
  return useServiceMutation((ids: number[]) =>
    unwrap(api.PUT('/api/v1/admin/acquisition-services/order', { body: { ids } })),
  )
}

export function useRemoveAcquisitionService() {
  return useServiceMutation((id: number) =>
    unwrap(api.DELETE('/api/v1/admin/acquisition-services/{id}', { params: { path: { id } } })),
  )
}

/** In which quality the services shall get music. */
export function useMusicQuality(enabled: boolean) {
  return useQuery({
    queryKey: QUALITY,
    enabled,
    queryFn: () => unwrap(api.GET('/api/v1/admin/acquisition-services/quality')),
  })
}

export function useSetMusicQuality() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (quality: MusicQuality) =>
      unwrap(api.PUT('/api/v1/admin/acquisition-services/quality', { body: { quality } })),
    onSettled: () => client.invalidateQueries({ queryKey: QUALITY }),
  })
}

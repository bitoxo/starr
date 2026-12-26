import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { api } from './client'
import { unwrap } from './errors'

const KEY = ['acquisition-key'] as const

/** The key of a service the admin runs: since when, and when it was used; never the key itself. */
export function useAcquisitionKey() {
  return useQuery({
    queryKey: KEY,
    queryFn: () => unwrap(api.GET('/api/v1/admin/acquisition-key')),
  })
}

/**
 * Creates the key, or replaces it. It is in the answer and nowhere else: nothing of it stays in the
 * cache.
 */
export function useCreateAcquisitionKey() {
  const client = useQueryClient()
  return useMutation({
    gcTime: 0,
    mutationFn: () => unwrap(api.POST('/api/v1/admin/acquisition-key')),
    onSuccess: () => client.invalidateQueries({ queryKey: KEY }),
  })
}

export function useRevokeAcquisitionKey() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => unwrap(api.DELETE('/api/v1/admin/acquisition-key')),
    onSuccess: () => client.invalidateQueries({ queryKey: KEY }),
  })
}

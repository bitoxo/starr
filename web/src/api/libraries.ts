import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { ATTENTION_KEY } from '@/lib/attention'

import type { CategoryName, CategorySettings } from './categories'
import { api } from './client'
import { unwrap } from './errors'
import type { components } from './schema'

export type ServiceLibraries = components['schemas']['ServiceLibraries']
export type Library = components['schemas']['LibraryDto']
export type UnmappedLibrary = components['schemas']['UnmappedLibrary']
export type MemberInstanceLibraries = components['schemas']['MemberInstanceLibraries']

const UNMAPPED = ['libraries', 'unmapped'] as const
const serviceKey = (serviceId: number) => ['services', serviceId, 'libraries'] as const

/** A media server's libraries as last listed by the account scan. */
export function useServiceLibraries(serviceId: number | null, poll = false) {
  return useQuery({
    queryKey: serviceKey(serviceId ?? 0),
    enabled: serviceId !== null,
    refetchInterval: poll ? 1_000 : false,
    queryFn: () =>
      unwrap(
        api.GET('/api/v1/services/{id}/libraries', {
          params: { path: { id: serviceId ?? 0 } },
        }),
      ),
  })
}

/** Save which libraries of a consume instance belong to a category. */
export function useSetRoleLibraries() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({
      category,
      roleId,
      libraryIds,
    }: {
      category: CategoryName
      roleId: number
      libraryIds: string[]
    }) =>
      unwrap(
        api.PUT('/api/v1/categories/{category}/roles/{id}/libraries', {
          params: { path: { category, id: roleId } },
          body: { libraryIds },
        }),
      ),
    onSuccess: (updated) => {
      client.setQueryData<CategorySettings[]>(['categories'], (list) =>
        list?.map((c) => (c.category === updated.category ? updated : c)),
      )
      void client.invalidateQueries({ queryKey: ['libraries'] })
      void client.invalidateQueries({ queryKey: ['services'] })
      void client.invalidateQueries({ queryKey: ['members'] })
    },
  })
}

/** Mark a library as belonging to no category, or undo that. */
export function useSetLibraryIgnored() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({
      serviceId,
      libraryId,
      ignored,
    }: {
      serviceId: number
      libraryId: string
      ignored: boolean
    }) =>
      unwrap(
        api.PUT('/api/v1/services/{id}/libraries/{libraryId}/ignored', {
          params: { path: { id: serviceId, libraryId } },
          body: { ignored },
        }),
      ),
    onSuccess: (_, { serviceId }) => {
      void client.invalidateQueries({ queryKey: UNMAPPED })
      void client.invalidateQueries({ queryKey: serviceKey(serviceId) })
    },
  })
}

/** What a member would get per media server (derived, nothing written). */
export function useMemberLibraries(memberId: number) {
  return useQuery({
    queryKey: ['members', memberId, 'libraries'],
    queryFn: () =>
      unwrap(
        api.GET('/api/v1/members/{id}/libraries', {
          params: { path: { id: memberId } },
        }),
      ),
  })
}

/**
 * Read one media server's libraries again: the account scan lists them for services with accounts,
 * the library sync for the others.
 */
export function useRescanLibraries() {
  return useMutation({
    mutationFn: async ({
      serviceId,
      withAccounts,
    }: {
      serviceId: number
      withAccounts: boolean
    }) => {
      const data = await unwrap(
        api.POST('/api/v1/jobs/{kind}/trigger', {
          params: {
            path: { kind: withAccounts ? 'accounts.scan' : 'inventory.sync' },
            query: { instanceId: serviceId },
          },
        }),
      )
      return data.jobId
    },
  })
}

/**
 * Look on these servers now: each scans, where Starr may have it scan, and is read. How queueing
 * each went, in the same order.
 */
export function useReadLibraries() {
  return useMutation({
    mutationFn: (serviceIds: number[]) =>
      Promise.allSettled(
        serviceIds.map(async (instanceId) => {
          const data = await unwrap(
            api.POST('/api/v1/services/{id}/library-check', {
              params: { path: { id: instanceId } },
            }),
          )
          return data.jobId
        }),
      ),
  })
}

/** Whether Starr has a music server scan once an album's files are in place. */
export function useSetLibraryScans() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ serviceId, on }: { serviceId: number; on: boolean }) =>
      unwrap(
        api.PUT('/api/v1/services/{id}/library-scans', {
          params: { path: { id: serviceId } },
          body: { on },
        }),
      ),
    // Busy until the list says so.
    onSuccess: () => client.invalidateQueries({ queryKey: ['categories'] }),
  })
}

/**
 * After such a read: when it was, and what it changed for the requests. Those follow in a job of
 * their own right after it, so everything is asked for once more a little later.
 */
export function useLibrariesRead() {
  const client = useQueryClient()
  const refresh = () =>
    Promise.all(
      [['categories'], ['requests'], ATTENTION_KEY].map((queryKey) =>
        client.invalidateQueries({ queryKey }),
      ),
    )
  return () => {
    setTimeout(() => void refresh(), 4000)
    return refresh()
  }
}

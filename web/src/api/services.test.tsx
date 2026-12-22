import { act, renderHook, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { fail, ok } from '@/test/render'

import { type Service, useDeleteService, useServices, useUpdateService } from './services'

const api = vi.hoisted(() => ({ GET: vi.fn(), PATCH: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

function hook<T>(use: () => T, client = newClient()) {
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  return { client, ...renderHook(use, { wrapper }) }
}

const newClient = () => new QueryClient({ defaultOptions: { queries: { retry: false } } })

const ABOUT = (id: number) => [
  ['catalog-reference', id],
  ['catalog-providers', id, 'movie', 'CH'],
  ['catalog-preview', id, 'movie', 'balanced'],
  ['source-lists', id],
]

/** Cached answers about services 7 and 8, read outside `['services', id]`. */
function cacheAbout(client: QueryClient) {
  for (const id of [7, 8]) for (const key of ABOUT(id)) client.setQueryData(key, { id })
}

const about = (client: QueryClient, id: number) =>
  ABOUT(id).flatMap((key) => client.getQueryCache().findAll({ queryKey: key, exact: true }))

const invalidated = (client: QueryClient, id: number) =>
  about(client, id).filter((query) => query.state.isInvalidated).length

function service(id: number, candidate: Service['candidate'] = null): Service {
  return { id, candidate } as Service
}
const waiting = { since: '2026-12-22T10:00:00Z', error: null } as Service['candidate']

beforeEach(() => {
  api.GET.mockReset()
  api.PATCH.mockReset().mockResolvedValue(ok({ service: service(7, waiting), jobId: 1 }))
  api.DELETE.mockReset().mockResolvedValue(ok(null))
})

describe('useUpdateService', () => {
  it('does not keep the key or password it sent', async () => {
    api.GET.mockResolvedValue(ok([]))
    const { client, result, unmount } = hook(useUpdateService)
    await act(() => result.current.mutateAsync({ id: 7, body: { apiKey: 'placeholder-key' } }))
    // With the form, the mutation and its variables are gone at once, as after adding a service.
    unmount()
    await act(() => new Promise((resolve) => setTimeout(resolve, 0)))
    expect(client.getMutationCache().getAll()).toEqual([])
  })
})

describe('useServices', () => {
  it('marks what was read about a service outdated once its new key passed its check', async () => {
    const client = newClient()
    cacheAbout(client)
    api.GET.mockResolvedValueOnce(ok([service(7, waiting), service(8)]))
    const { result } = hook(useServices, client)
    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    // Saving it changed nothing yet: the old key still counts.
    expect(invalidated(client, 7)).toBe(0)

    api.GET.mockResolvedValueOnce(ok([service(7), service(8)]))
    await act(() => result.current.refetch())
    expect(invalidated(client, 7)).toBe(4)
    expect(invalidated(client, 8)).toBe(0)
  })

  it('keeps them while the new key failed its check', async () => {
    const client = newClient()
    cacheAbout(client)
    api.GET.mockResolvedValueOnce(ok([service(7, waiting)]))
    const { result } = hook(useServices, client)
    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    const failed = { ...waiting, error: 'unreachable' } as Service['candidate']
    api.GET.mockResolvedValueOnce(ok([service(7, failed)]))
    await act(() => result.current.refetch())
    expect(invalidated(client, 7)).toBe(0)
  })
})

describe('useDeleteService', () => {
  it('forgets what was read about the removed service, whose id a new one may get', async () => {
    api.GET.mockResolvedValue(ok([]))
    const { client, result } = hook(useDeleteService)
    cacheAbout(client)
    await act(() => result.current.mutateAsync(7))
    expect(about(client, 7)).toEqual([])
    expect(about(client, 8)).toHaveLength(4)
  })

  it('keeps what is on screen, and everything when the removal failed', async () => {
    api.GET.mockResolvedValue(ok([]))
    const client = newClient()
    cacheAbout(client)
    const shown = hook(
      () => useQuery({ queryKey: ['source-lists', 7], queryFn: () => ({ id: 7 }) }),
      client,
    )
    await waitFor(() => expect(shown.result.current.isSuccess).toBe(true))
    const { result } = hook(useDeleteService, client)
    api.DELETE.mockResolvedValueOnce(fail('internal', 500))
    await act(() => result.current.mutateAsync(7).catch(() => undefined))
    expect(about(client, 7)).toHaveLength(4)
    await act(() => result.current.mutateAsync(7))
    expect(about(client, 7).map((query) => query.queryKey[0])).toEqual(['source-lists'])
  })
})

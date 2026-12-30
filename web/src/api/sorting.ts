import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { api } from './client'
import { unwrap } from './errors'
import { REQUESTS } from './requests'
import type { components } from './schema'

/*
 * What the sorter decided about an album's files, and an admin's word on it. Every word names the
 * state of the files (`run`) the admin saw; the sorter carries it out after its current step, so an
 * answer here only says that it is taken.
 */

type Schemas = components['schemas']
export type SorterDelivery = Schemas['SorterDelivery']
export type SorterDecision = Schemas['DatedDecision']
export type SorterDecisionKind = Schemas['SorterDecisionKind']
export type DecidedEdition = Schemas['DecidedEdition']
export type Names = Schemas['SortingNames']
export type AlbumCorrection = Schemas['AlbumCorrection']
export type AlbumFiles = Schemas['AlbumFiles']
export type AlbumEditions = Schemas['AlbumEditions']
export type PossibleEdition = Schemas['PossibleEdition']
export type AlbumFault = Schemas['AlbumFault']

/** While the sorter looks, its answer is asked for this often. */
const LOOKING = 2_000

const editionsKey = (id: number) => [...REQUESTS, 'editions', id]

function useWord<V, R>(call: (vars: V) => Promise<R>) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: call,
    // Also after a refusal: the files may be others by now.
    onSettled: () => client.invalidateQueries({ queryKey: REQUESTS }),
  })
}

/** The files are another album, or not good enough. Without `run` no file moves. */
export function useWrongAlbum() {
  return useWord(({ id, ...body }: { id: number; reason: AlbumFault; run?: string }) =>
    unwrap(
      api.POST('/api/v1/admin/acquisitions/{id}/wrong-album', { params: { path: { id } }, body }),
    ),
  )
}

/** What went to the bin last returns; or `delivery`, which was set aside, is taken after all. */
export function usePutBack() {
  return useWord(({ id, ...body }: { id: number; run?: string; delivery?: number }) =>
    unwrap(
      api.POST('/api/v1/admin/acquisitions/{id}/put-back', { params: { path: { id } }, body }),
    ),
  )
}

/** Which editions the files can be, as far as the sorter said; read again while it looks. */
export function useAlbumEditions(id: number, enabled: boolean) {
  return useQuery({
    queryKey: editionsKey(id),
    enabled,
    queryFn: () =>
      unwrap(api.GET('/api/v1/admin/acquisitions/{id}/editions', { params: { path: { id } } })),
    refetchInterval: (query) => (query.state.data?.state === 'asked' ? LOOKING : false),
  })
}

/** Ask the sorter to look. */
export function useLookForEditions() {
  return useWord(({ id, run }: { id: number; run: string }) =>
    unwrap(
      api.POST('/api/v1/admin/acquisitions/{id}/editions', {
        params: { path: { id } },
        body: { run },
      }),
    ),
  )
}

export function useChooseOtherEdition() {
  return useWord(({ id, ...body }: { id: number; run: string; edition: string }) =>
    unwrap(api.POST('/api/v1/admin/acquisitions/{id}/edition', { params: { path: { id } }, body })),
  )
}

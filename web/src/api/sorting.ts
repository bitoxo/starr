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
export type AlbumQuestion = Schemas['AlbumQuestion']
export type SortingQuestion = Schemas['SortingQuestion']
export type SortingCandidate = Schemas['SortingCandidate']
export type SortingReplacement = Schemas['SortingReplacement']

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

const sortingKey = (id: number) => [...REQUESTS, 'sorting', id]

/**
 * What the sorter asks about an album, with every edition and every old file. What the admin reads
 * is what the answer is about, so it does not change while they look; each time it is asked anew.
 */
export function useSortingQuestion(id: number) {
  return useQuery({
    queryKey: sortingKey(id),
    queryFn: () =>
      unwrap(api.GET('/api/v1/admin/acquisitions/{id}/sorting', { params: { path: { id } } })),
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
  })
}

/**
 * An answer to what the sorter asks. Its card goes at once, so nothing is waited for afterwards;
 * the question itself is not read again, or the dialog would show another one.
 */
function useAnswer<V, R>(call: (vars: V) => Promise<R>) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: call,
    onSettled: () => {
      void client.invalidateQueries({
        queryKey: REQUESTS,
        predicate: ({ queryKey }) => queryKey[1] !== 'sorting',
      })
    },
  })
}

/** Take the files as the edition `edition`, one of those the question names. */
export function useTakeAsEdition() {
  return useAnswer(({ id, ...body }: { id: number; question: string; edition: string }) =>
    unwrap(
      api.PUT('/api/v1/admin/acquisitions/{id}/sorting/edition', {
        params: { path: { id } },
        body,
      }),
    ),
  )
}

/** The old files the question lists may go for the new ones. */
export function useReplaceOldFiles() {
  return useAnswer(({ id, question }: { id: number; question: string }) =>
    unwrap(
      api.POST('/api/v1/admin/acquisitions/{id}/sorting/replace', {
        params: { path: { id } },
        body: { question },
      }),
    ),
  )
}

/** Delivery `delivery`, about which the sorter asks, is another album: it goes back. */
export function useSendBack() {
  return useAnswer(({ id, delivery }: { id: number; delivery: number }) =>
    unwrap(
      api.POST('/api/v1/admin/acquisitions/{id}/wrong-album', {
        params: { path: { id } },
        body: { reason: 'wrong', delivery },
      }),
    ),
  )
}

export type AlbumAnswer = Schemas['SortingAnswers']['answers'][number]

/**
 * Answers to several questions at once. They wait at the server for a moment before they count;
 * `undo.until` is the end of it on this computer's clock.
 */
export function useAnswerAlbums() {
  return useAnswer(async (answers: AlbumAnswer[]) => {
    const { results, undo } = await unwrap(
      api.POST('/api/v1/admin/sorting/answers', { body: { answers } }),
    )
    // Counted from the reply: the lists are read again before anything is told.
    return { results, undo: undo && { id: undo.id, until: Date.now() + undo.seconds * 1000 } }
  })
}

/** Takes the answers of one call back, as long as they wait. */
export function useTakeBackAnswers() {
  return useAnswer((id: string) =>
    unwrap(api.DELETE('/api/v1/admin/sorting/answers/{id}', { params: { path: { id } } })),
  )
}

/** The sorter tries again: one album, or all whose delivery failed on its set-up. */
export function useSortAgain() {
  return useAnswer((acquisitionId?: number) =>
    unwrap(api.POST('/api/v1/admin/sorting/retry', { body: { acquisitionId } })),
  )
}

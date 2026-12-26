import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { api } from './client'
import { unwrap } from './errors'
import type { components } from './schema'

/** Albums members miss that MusicBrainz does not have yet. A note orders nothing. */
export const ALBUM_NOTES = ['album-notes'] as const
const ADMIN = ['admin', 'album-notes'] as const

export type AlbumNoteFacts = components['schemas']['AlbumNoteFacts']
export type MyAlbumNote = components['schemas']['MyAlbumNote']
export type SimilarAlbums = components['schemas']['SimilarAlbums']
export type SimilarAlbumNote = components['schemas']['SimilarAlbumNote']
export type AlbumNoteArtist = components['schemas']['AlbumNoteArtist']
export type NoteAlbum = components['schemas']['NoteAlbum']
export type TypedAlbum = components['schemas']['CorrectAlbumNote']
export type AdminAlbumNote = components['schemas']['AdminAlbumNote']
export type AlbumNoteNumbers = components['schemas']['AlbumNoteNumbers']
export type SuggestedAlbum = components['schemas']['SuggestedAlbum']

/** The albums the member misses; those that became requests are among their requests. */
export function useMyAlbumNotes({ enabled = true }: { enabled?: boolean } = {}) {
  return useQuery({
    queryKey: [...ALBUM_NOTES, 'mine'],
    enabled,
    queryFn: () => unwrap(api.GET('/api/v1/album-notes')),
  })
}

/** What a missing album may be: a Deezer album by its number, or a typed title by an artist. */
export type Missing = { deezerId: number; artistId?: string } | { artistId: string; title: string }

/** Asked once per question: each answer costs MusicBrainz a search. */
export function useSimilarAlbums(missing: Missing | null) {
  return useQuery({
    queryKey: [...ALBUM_NOTES, 'similar', missing],
    enabled: missing !== null,
    staleTime: 60_000,
    refetchOnWindowFocus: false,
    retry: false,
    queryFn: () =>
      unwrap(api.GET('/api/v1/album-notes/similar', { params: { query: missing ?? {} } })),
  })
}

/** Artists a missing album may be by: of a Deezer album, or with a typed name. */
export function useNoteArtists(of: { deezerId: number } | { name: string } | null) {
  return useQuery({
    queryKey: [...ALBUM_NOTES, 'artists', of],
    enabled: of !== null,
    staleTime: 60_000,
    refetchOnWindowFocus: false,
    retry: false,
    queryFn: () => unwrap(api.GET('/api/v1/album-notes/artists', { params: { query: of ?? {} } })),
  })
}

function useNotesMutation<V, R>(
  call: (vars: V) => Promise<R>,
  keys: readonly (readonly string[])[],
) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: call,
    onSettled: () =>
      Promise.all(keys.map((queryKey) => client.invalidateQueries({ queryKey: [...queryKey] }))),
  })
}

const MINE = [[...ALBUM_NOTES, 'mine']] as const

export function useNoteAlbum() {
  return useNotesMutation(
    (body: NoteAlbum) => unwrap(api.POST('/api/v1/album-notes', { body })),
    MINE,
  )
}

export function useWithdrawAlbumNote() {
  return useNotesMutation(
    (id: number) => unwrap(api.DELETE('/api/v1/album-notes/{id}', { params: { path: { id } } })),
    MINE,
  )
}

/** Every album members miss, and what came of such notes. */
export function useAlbumNotes() {
  return useQuery({
    queryKey: ADMIN,
    queryFn: () => unwrap(api.GET('/api/v1/admin/album-notes')),
  })
}

const path = (id: number) => ({ params: { path: { id } } })

/** What an admin does with a note. */
export type NoteAction =
  | { act: 'correct'; id: number; album: TypedAlbum }
  | { act: 'join'; id: number; into: number }
  | { act: 'close'; id: number; reason: string | null }
  | { act: 'match'; id: number; album: string }
  | { act: 'refuse'; id: number; albumId: string }
  | { act: 'reopen'; id: number }

function send(action: NoteAction) {
  const { id } = action
  switch (action.act) {
    case 'correct':
      return api.PUT('/api/v1/admin/album-notes/{id}', { ...path(id), body: action.album })
    case 'join':
      return api.POST('/api/v1/admin/album-notes/{id}/join', {
        ...path(id),
        body: { into: action.into },
      })
    case 'close':
      return api.POST('/api/v1/admin/album-notes/{id}/close', {
        ...path(id),
        body: { reason: action.reason },
      })
    case 'match':
      return api.POST('/api/v1/admin/album-notes/{id}/match', {
        ...path(id),
        body: { album: action.album },
      })
    case 'refuse':
      return api.POST('/api/v1/admin/album-notes/{id}/refuse', {
        ...path(id),
        body: { albumId: action.albumId },
      })
    case 'reopen':
      return api.POST('/api/v1/admin/album-notes/{id}/reopen', path(id))
  }
}

export function useAlbumNoteAction() {
  return useNotesMutation((action: NoteAction) => unwrap<unknown>(send(action)), [ADMIN])
}

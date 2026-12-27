import { useMutation, useQueryClient } from '@tanstack/react-query'

import { ATTENTION_KEY } from '@/lib/attention'

import { api } from './client'
import { unwrap } from './errors'
import { REQUESTS } from './requests'
import type { components } from './schema'

/** An ordered album, and one on a music server without a MusicBrainz ID that may be it. */
export type AlbumMatch = components['schemas']['AlbumMatch']
export type MatchedAlbum = components['schemas']['MatchedAlbum']

/** `unrefuse` offers a refused suggestion again. */
export type MatchDecision = 'confirm' | 'refuse' | 'unrefuse'

function send(id: number, decision: MatchDecision) {
  const params = { params: { path: { id } } }
  switch (decision) {
    case 'confirm':
      return api.POST('/api/v1/admin/album-matches/{id}/confirm', params)
    case 'refuse':
      return api.POST('/api/v1/admin/album-matches/{id}/refuse', params)
    case 'unrefuse':
      return api.DELETE('/api/v1/admin/album-matches/{id}/refuse', params)
  }
}

export function useDecideMatch() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ id, decision }: { id: number; decision: MatchDecision }) =>
      unwrap(send(id, decision)),
    onSettled: () =>
      Promise.all(
        [ATTENTION_KEY, REQUESTS].map((queryKey) => client.invalidateQueries({ queryKey })),
      ),
  })
}

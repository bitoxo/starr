import { type QueryClient, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { api } from './client'
import { errorCode, unwrap } from './errors'
import { followClosely, MIXES, type MixTrack, TRACKS } from './mixes'
import type { components } from './schema'

export const STATEMENTS = [...MIXES, 'statements'] as const

export type MixStatement = components['schemas']['MyMixStatement']
export type MixStatementKind = components['schemas']['MixStatementKind']
export type MixArtist = components['schemas']['MixArtist']

/** What the member said about artists in their mixes, the latest first. */
export const useMixStatements = () =>
  useQuery({
    queryKey: STATEMENTS,
    queryFn: () => unwrap(api.GET('/api/v1/me/mixes/statements')),
  })

/** Those the member wants in none of their mixes. */
export const unwantedOf = (statements: MixStatement[] | undefined): MixArtist[] =>
  (statements ?? []).filter(({ kind }) => kind === 'notThisArtist').map(({ artist }) => artist)

function change(client: QueryClient, how: (said: MixStatement[]) => MixStatement[]) {
  client.setQueryData<MixStatement[]>(STATEMENTS, (said) => how(said ?? []))
}

const latestFirst = (said: MixStatement[]) =>
  said.toSorted((a, b) => Date.parse(b.statedAt) - Date.parse(a.statedAt))

/** Not while another change is on its way: its answer would be missing. */
function refresh(client: QueryClient) {
  if (client.isMutating({ mutationKey: STATEMENTS }) <= 1) {
    void client.invalidateQueries({ queryKey: STATEMENTS })
  }
}

/** One that the server has not confirmed yet has an ID below zero. */
let unconfirmed = 0

/**
 * Say something about an artist of a track. An unwanted one counts at once, for whoever leaves
 * their tracks out by {@link unwantedOf}; the server changes the mixes in the background.
 */
export function useStateAboutArtist() {
  const client = useQueryClient()
  return useMutation({
    mutationKey: STATEMENTS,
    mutationFn: async ({
      kind,
      track,
      artist,
    }: {
      kind: MixStatementKind
      track: MixTrack
      artist: MixArtist
    }) => {
      const answer = await api.POST('/api/v1/me/mixes/statements', {
        body: { kind, track: track.id, artist: artist.id },
      })
      const statement = await unwrap(Promise.resolve(answer))
      return { statement, isNew: answer.response.status === 201 }
    },
    onMutate: async ({ kind, artist }) => {
      await client.cancelQueries({ queryKey: STATEMENTS })
      const id = --unconfirmed
      if (kind === 'notThisArtist') {
        const statedAt = new Date().toISOString()
        change(client, (said) => [{ id, kind, artist, statedAt }, ...said])
      }
      return id
    },
    onSuccess: ({ statement }, _, id) => {
      change(client, (said) => [
        statement,
        ...said.filter((one) => one.id !== id && one.id !== statement.id),
      ])
      if (statement.kind === 'notThisArtist') followClosely(client)
    },
    onError: (error, _, id) => {
      change(client, (said) => said.filter((one) => one.id !== id))
      // The page shows a mix that is no longer there.
      if (errorCode(error) === 'mixes.track_not_found') {
        void client.invalidateQueries({ queryKey: TRACKS })
        followClosely(client)
      }
    },
    onSettled: () => refresh(client),
  })
}

export function useTakeBackStatement() {
  const client = useQueryClient()
  return useMutation({
    mutationKey: STATEMENTS,
    mutationFn: ({ id }: MixStatement) =>
      unwrap(api.DELETE('/api/v1/me/mixes/statements/{id}', { params: { path: { id } } })).catch(
        (error: unknown) => {
          // Taken back before, maybe on another device: just what the member wants.
          if (errorCode(error) !== 'mixes.statement_not_found') throw error
        },
      ),
    onMutate: async ({ id }) => {
      await client.cancelQueries({ queryKey: STATEMENTS })
      change(client, (said) => said.filter((one) => one.id !== id))
    },
    onSuccess: (_, { id, kind }) => {
      change(client, (said) => said.filter((one) => one.id !== id))
      if (kind === 'notThisArtist') followClosely(client)
    },
    onError: (_, statement) =>
      change(client, (said) =>
        latestFirst([statement, ...said.filter((one) => one.id !== statement.id)]),
      ),
    onSettled: () => refresh(client),
  })
}

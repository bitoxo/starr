import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useRef } from 'react'

import { api } from './client'
import { unwrap } from './errors'
import { timeZone } from './plays'
import type { components } from './schema'

export const MIXES = ['me', 'mixes'] as const

export type MyMixes = components['schemas']['MyMixes']
export type MyMix = components['schemas']['MyMix']
export type MixFamily = components['schemas']['MixFamily']
export type MixAbout = components['schemas']['MixAbout']
export type MixReason = components['schemas']['MixReason']
export type MixTrack = components['schemas']['MyMixTrack']

/** The cover of a mix, the same one its playlist gets. A new version is a new picture. */
export const mixCover = (family: MixFamily, version: string, slot?: number | null) =>
  `/api/v1/me/mixes/${family}/cover?v=${encodeURIComponent(version)}${slot ? `&slot=${slot}` : ''}`

/** How often to look: while a playlist comes or goes, and otherwise. */
const MOVING_MS = 5_000
const SETTLED_MS = 60_000

/** Something is about to happen by itself: not while the music server is in trouble. */
const isMoving = (mixes: MyMixes | undefined) =>
  !!mixes?.mixes.some(
    ({ state, delayed }) =>
      !delayed &&
      ((state === 'waiting' && mixes.availability === 'available') || state === 'removing'),
  )

/** `follow`: keep looking, for a page that shows them. */
export function useMyMixes({
  enabled = true,
  follow = true,
}: { enabled?: boolean; follow?: boolean } = {}) {
  return useQuery({
    queryKey: MIXES,
    queryFn: () => unwrap(api.GET('/api/v1/me/mixes')),
    enabled,
    refetchInterval: (query) => follow && (isMoving(query.state.data) ? MOVING_MS : SETTLED_MS),
  })
}

/**
 * There is one to look at: in the app, or put together and on its way there. Of a playlist whose
 * mix Starr no longer has, there is only its name.
 */
export const isThere = ({ state, builtAt }: MyMix) =>
  (state === 'inApp' || state === 'waiting') && builtAt != null

/** The tracks of a mix with their reasons. Another edition of it is another answer. */
export function useMixTracks(mix: MyMix) {
  const { family, slot, builtAt } = mix
  const client = useQueryClient()
  const query = useQuery({
    queryKey: [...MIXES, 'tracks', family, slot, builtAt],
    queryFn: () =>
      unwrap(
        api.GET('/api/v1/me/mixes/{family}/tracks', {
          params: { path: { family }, query: slot ? { slot } : {} },
        }),
      ),
    enabled: isThere(mix),
  })
  // Renewed since the mixes were asked for: these tracks are of the next one, whose title and
  // reasons go with them.
  const other = query.data != null && query.data.builtAt !== builtAt
  useEffect(() => {
    if (other) void client.invalidateQueries({ queryKey: MIXES, exact: true })
  }, [other, client])
  return { ...query, tracks: other ? undefined : query.data?.tracks }
}

/** Whether the page speaks of mixes: where there can be some, or are some left. */
export const hasMixes = (mixes: MyMixes) =>
  mixes.availability === 'available' ||
  mixes.on ||
  mixes.mixes.some(({ state }) => state === 'removing')

/** A change whose answer is how the mixes stand now. */
function useMixesMutation<T>(change: (input: T) => Promise<MyMixes>) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: change,
    onSuccess: async (mixes) => {
      // An answer still on its way from before must not bring back the old.
      await client.cancelQueries({ queryKey: MIXES, exact: true })
      client.setQueryData(MIXES, mixes)
    },
  })
}

export const useTurnMixesOn = () =>
  useMixesMutation(() => unwrap(api.PUT('/api/v1/me/mixes', { body: { timeZone: timeZone() } })))

const useSetMixTimeZone = () =>
  useMixesMutation(() => unwrap(api.PATCH('/api/v1/me/mixes', { body: { timeZone: timeZone() } })))

export const useTurnMixesOff = () => useMixesMutation(() => unwrap(api.DELETE('/api/v1/me/mixes')))

export const useSetMix = () =>
  useMixesMutation(({ family, enabled }: { family: MixFamily; enabled: boolean }) =>
    unwrap(
      api.PUT('/api/v1/me/mixes/{family}', { params: { path: { family } }, body: { enabled } }),
    ),
  )

/**
 * Days and weeks of the mixes follow the member's clock: tell Starr once when it is another one
 * than at the last visit. Nobody asked for it, so a failure is silent; the next visit tries again.
 */
export function useTimeZoneForMixes(mixes: MyMixes | undefined) {
  const { mutate } = useSetMixTimeZone()
  const told = useRef(false)
  const differs = !!mixes?.on && mixes.timeZone !== timeZone()
  useEffect(() => {
    if (!differs || told.current) return
    told.current = true
    mutate(undefined)
  }, [differs, mutate])
}

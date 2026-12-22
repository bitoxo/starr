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

/** The cover of a mix in the app, the same one its playlist gets. A new version is a new picture. */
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

export function useMyMixes() {
  return useQuery({
    queryKey: MIXES,
    queryFn: () => unwrap(api.GET('/api/v1/me/mixes')),
    refetchInterval: (query) => (isMoving(query.state.data) ? MOVING_MS : SETTLED_MS),
  })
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
      await client.cancelQueries({ queryKey: MIXES })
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

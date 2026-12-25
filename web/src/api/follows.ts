import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { api } from './client'
import type { TitleRef } from './discover'
import { unwrap } from './errors'
import type { components } from './schema'

export type Follow = components['schemas']['Follow']

export const FOLLOWS = ['follows'] as const

/** The logged-in member's follows (new seasons of a series, new releases of an artist or a label), newest first. */
export function useFollows() {
  return useQuery({
    queryKey: FOLLOWS,
    queryFn: () => unwrap(api.GET('/api/v1/follows')),
  })
}

/** The member's follow of the title `ref` names, if any. */
export function followOf(follows: Follow[] | undefined, ref: TitleRef): Follow | undefined {
  return follows?.find((f) => f.kind === ref.kind && f.titleId === ref.id)
}

/**
 * "After season 2": from where on a series' seasons count as new; null before any had an air
 * date, and for artists (their cutoff is `knownThrough`, a day).
 */
export function followCutoff(follow: Follow): number | null {
  return follow.seasonsThrough != null && follow.seasonsThrough > 0 ? follow.seasonsThrough : null
}

/** What following a title takes: the title, and for an artist or label the name its page shows. */
export interface FollowTarget {
  ref: TitleRef
  /** Listed under it until the server has read the artist or label (right after following). */
  name?: string
}

/** A follow shown at once, before the server answers; its negative id names no follow. */
function pendingFollow({ ref, name }: FollowTarget): Follow {
  const now = new Date().toISOString()
  return {
    id: -Date.now(),
    kind: ref.kind,
    titleId: ref.id,
    title: name ?? '',
    category: ref.kind === 'series' ? 'series' : 'music',
    knownThrough: ref.kind === 'series' ? null : now.slice(0, 10),
    createdAt: now,
  }
}

/**
 * The follows list changed by `change` at once (optimistic), back to what it was if the server
 * refuses, and read anew either way.
 */
function useFollowsMutation<V, R>(
  call: (vars: V) => Promise<R>,
  change: (follows: Follow[], vars: V) => Follow[],
  settle?: (follows: Follow[], result: R) => Follow[],
) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: call,
    // The server's answer stands in for the shown follow until the list is read anew.
    onSuccess: (result: R) => {
      if (settle) client.setQueryData<Follow[]>(FOLLOWS, (follows) => settle(follows ?? [], result))
    },
    onMutate: async (vars: V) => {
      await client.cancelQueries({ queryKey: FOLLOWS })
      const before = client.getQueryData<Follow[]>(FOLLOWS)
      client.setQueryData<Follow[]>(FOLLOWS, (follows) => change(follows ?? [], vars))
      return { before }
    },
    onError: (_error, _vars, context) => {
      if (context) client.setQueryData(FOLLOWS, context.before)
    },
    // Not waited for: the button is free again as soon as the server answered.
    onSettled: () => {
      void client.invalidateQueries({ queryKey: FOLLOWS })
    },
  })
}

export function useFollow() {
  return useFollowsMutation(
    ({ ref, name }: FollowTarget) =>
      unwrap(api.POST('/api/v1/follows', { body: { kind: ref.kind, titleId: ref.id, name } })),
    (follows, target) =>
      followOf(follows, target.ref) ? follows : [pendingFollow(target), ...follows],
    (follows, stored) => [
      stored,
      ...follows.filter((f) => !(f.kind === stored.kind && f.titleId === stored.titleId)),
    ],
  )
}

export function useUnfollow() {
  return useFollowsMutation(
    (id: number) => unwrap(api.DELETE('/api/v1/follows/{id}', { params: { path: { id } } })),
    (follows, id) => follows.filter((f) => f.id !== id),
  )
}

/** Whether `follow` is only shown so far: the server has not answered yet. */
export function isPending(follow: Follow): boolean {
  return follow.id < 0
}

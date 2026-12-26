import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { api } from './client'
import { errorCode, unwrap } from './errors'
import type { components } from './schema'

export type Announcement = components['schemas']['Announcement']
export type AnnouncementAudience = components['schemas']['AnnouncementAudience']
export type AnnouncementText = Pick<
  components['schemas']['AnnouncementText'],
  'title' | 'text' | 'link'
>
export type SendAnnouncement = components['schemas']['SendAnnouncement']

// Mirrors starr_core::announcements.
export const TITLE_MAX = 80
export const TEXT_MAX = 1000
export const LINK_MAX = 2000
/** How long the server keeps one, and so the latest it can end. */
export const KEPT_DAYS = 180

const ADMIN = ['admin', 'announcements'] as const
const CURRENT = ['announcement', 'current'] as const

export function useAnnouncements() {
  return useQuery({
    queryKey: [...ADMIN, 'list'],
    queryFn: () => unwrap(api.GET('/api/v1/admin/announcements')),
  })
}

/** How many members an audience has now; `null` while it names nobody. */
export function useAnnouncementReach(audience: AnnouncementAudience | null) {
  return useQuery({
    queryKey: [...ADMIN, 'reach', audience],
    enabled: audience !== null,
    placeholderData: audience ? keepPreviousData : undefined,
    queryFn: () =>
      unwrap(
        api.POST('/api/v1/admin/announcements/reach', { body: audience ?? { kind: 'everybody' } }),
      ),
  })
}

function useListMutation<V, R>(call: (vars: V) => Promise<R>) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: call,
    onSuccess: () => client.invalidateQueries({ queryKey: [...ADMIN, 'list'] }),
  })
}

export function useSendAnnouncement() {
  return useListMutation((body: SendAnnouncement) =>
    unwrap(api.POST('/api/v1/admin/announcements', { body })),
  )
}

export function useTakeBackAnnouncement() {
  return useListMutation((id: number) =>
    unwrap(api.POST('/api/v1/admin/announcements/{id}/take-back', { params: { path: { id } } })),
  )
}

/** The one on top of the member's pages. Polls only while visible. */
export function useCurrentAnnouncement() {
  return useQuery({
    queryKey: CURRENT,
    queryFn: () => unwrap(api.GET('/api/v1/me/announcement')),
    refetchInterval: 60_000,
  })
}

/** Close it for good; in the bell it then counts as read. One taken back meanwhile is gone too. */
export function useDismissAnnouncement() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: number) =>
      unwrap(api.PUT('/api/v1/me/announcement/{id}/dismissed', { params: { path: { id } } })).catch(
        (error: unknown) => {
          if (errorCode(error) !== 'announcements.not_found') throw error
        },
      ),
    onSuccess: () => {
      client.setQueryData(CURRENT, { announcement: null })
      void client.invalidateQueries({ queryKey: ['notifications', 'member'] })
    },
  })
}

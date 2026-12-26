import { type QueryClient, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { ME_KEY, signedOut, type Me } from '@/auth/session'
import { applyLanguage, loadLanguage } from '@/lib/language'

import { api } from './client'
import { unwrap } from './errors'
import type { components } from './schema'

const keys = {
  profile: ['me', 'profile'] as const,
  sessions: ['me', 'sessions'] as const,
  services: ['me', 'services'] as const,
  apps: ['me', 'apps'] as const,
}

/** The member's quotas: refetched after every request, withdrawal or cancellation. */
export const MY_QUOTAS_KEY = ['me', 'quotas'] as const

export type MyQuota = components['schemas']['MyQuota']

/** After anything that changes what counts against the member's quota. */
export const refetchMyQuotas = (client: QueryClient) =>
  client.invalidateQueries({ queryKey: MY_QUOTAS_KEY })

/** The member's quotas in the categories that have one (the private category only when open). */
export function useMyQuotas() {
  return useQuery({
    queryKey: MY_QUOTAS_KEY,
    queryFn: async () => (await unwrap(api.GET('/api/v1/me/quotas'))).quotas,
  })
}

export function useProfile() {
  return useQuery({ queryKey: keys.profile, queryFn: () => unwrap(api.GET('/api/v1/me')) })
}

/** The apps the member could open titles in: those that work with a server they may use. */
export function useMyApps() {
  return useQuery({
    queryKey: keys.apps,
    queryFn: async () => (await unwrap(api.GET('/api/v1/me/apps'))).apps,
  })
}

export function useUpdateProfile() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (displayName: string) => unwrap(api.PATCH('/api/v1/me', { body: { displayName } })),
    onSuccess: (profile) => {
      client.setQueryData(keys.profile, profile)
      // The shell shows the display name from auth/me.
      void client.invalidateQueries({ queryKey: ME_KEY })
    },
  })
}

/**
 * Save the signed-in person's UI language (members and admins alike) and show the UI in it at once,
 * without reload.
 */
export function useSetLanguage() {
  const client = useQueryClient()
  return useMutation({
    // A refetch of `auth/me` started before the save would bring back the old language.
    onMutate: () => client.cancelQueries({ queryKey: ME_KEY }),
    mutationFn: async (language: string) => {
      // The strings first: once saved, the language must be able to show.
      await loadLanguage(language)
      const kind = client.getQueryData<Me | null>(ME_KEY)?.kind
      if (kind === 'admin') {
        await unwrap(api.PATCH('/api/v1/admin/me', { body: { language } }))
      } else {
        client.setQueryData(
          keys.profile,
          await unwrap(api.PATCH('/api/v1/me', { body: { language } })),
        )
      }
      await applyLanguage(language)
      return language
    },
    onSuccess: (language) =>
      client.setQueryData<Me | null>(ME_KEY, (me) => (me ? { ...me, language } : me)),
  })
}

/**
 * Put the welcome on Discover away for good, on every device. Gone at once; back if the server
 * refuses.
 */
export function useDismissWelcome() {
  const client = useQueryClient()
  // A refetch of `auth/me` started before the server stored it would bring the welcome back.
  const show = async (welcome: boolean) => {
    await client.cancelQueries({ queryKey: ME_KEY })
    client.setQueryData<Me | null>(ME_KEY, (me) => (me ? { ...me, welcome } : me))
  }
  return useMutation({
    mutationFn: () => unwrap(api.DELETE('/api/v1/me/welcome')),
    onMutate: () => show(false),
    onSuccess: () => show(false),
    onError: () => show(true),
  })
}

export function useChangePassword() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: { currentPassword: string; newPassword: string }) =>
      unwrap(api.POST('/api/v1/me/password', { body })),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: keys.sessions })
      // The new password goes to the services that use the Starr password.
      void client.invalidateQueries({ queryKey: keys.services })
    },
  })
}

export type MyService = components['schemas']['MyService']
export type MyServiceState = components['schemas']['MyServiceState']

/** "My services": the member's media servers in member words. */
export function useMyServices() {
  return useQuery({
    queryKey: keys.services,
    queryFn: () => unwrap(api.GET('/api/v1/me/services')),
    // A handoff is written within seconds: refresh while something is on its
    // way, for two minutes at most (setting up can also mean an admin acts).
    refetchInterval: (query) =>
      query.state.data?.services.some((s) => s.state === 'settingUp') &&
      query.state.dataUpdateCount < 24
        ? 5_000
        : false,
  })
}

/** Hand the Starr password to Starr once ("activate"). */
export function useActivateServices() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (password: string) =>
      unwrap(api.POST('/api/v1/me/services/activate', { body: { password } })),
    onSuccess: (data) => client.setQueryData(keys.services, data),
  })
}

/** "Use my Starr password here" on an adopted account. */
export function useUseStarrPassword() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ serviceId, password }: { serviceId: number; password: string }) =>
      unwrap(
        api.POST('/api/v1/me/services/{serviceId}/use-starr-password', {
          params: { path: { serviceId } },
          body: { password },
        }),
      ),
    onSuccess: (data) => client.setQueryData(keys.services, data),
  })
}

export function useSessions() {
  return useQuery({
    queryKey: keys.sessions,
    queryFn: () => unwrap(api.GET('/api/v1/me/sessions')),
  })
}

export function useRevokeSession() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: number) =>
      unwrap(api.DELETE('/api/v1/me/sessions/{id}', { params: { path: { id } } })),
    onSuccess: () => client.invalidateQueries({ queryKey: keys.sessions }),
  })
}

/** Log out everywhere, this device included; then forget everything cached. */
export function useLogOutEverywhere() {
  return useMutation({
    mutationFn: () => unwrap(api.DELETE('/api/v1/me/sessions')),
    onSuccess: signedOut,
  })
}

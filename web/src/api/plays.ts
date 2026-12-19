import { type QueryClient, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useCallback, useEffect, useRef, useState } from 'react'

import { uploadFetch } from '@/lib/upload'

import { api } from './client'
import { useDiscoverCategories } from './discover'
import { ApiError, errorCode, unwrap } from './errors'
import type { components } from './schema'

const PLAYS = ['me', 'plays'] as const
const OVERVIEW = [...PLAYS, 'overview'] as const
const IMPORT = [...PLAYS, 'import'] as const
const SERVERS = [...PLAYS, 'servers'] as const

export type MyPlays = components['schemas']['MyPlays']
export type PlayImport = components['schemas']['PlayImportInfo']
export type PlayServer = components['schemas']['PlayServer']

/** The largest file Starr takes (1 GiB). */
export const MAX_UPLOAD_BYTES = 1024 ** 3

/** Confirmed or asked for, and not finished. */
export function isUnderWay(playImport: PlayImport | null | undefined): boolean {
  return playImport?.state === 'waiting' || playImport?.state === 'running'
}

/** What is stored of the member's listening, whether plays are received, and what is awaited. */
export function useMyPlays({ enabled = true }: { enabled?: boolean } = {}) {
  return useQuery({
    queryKey: OVERVIEW,
    queryFn: () => unwrap(api.GET('/api/v1/me/plays')),
    enabled,
  })
}

/**
 * Whether the member has a listening page: with music, or with a history (or a music server that
 * still sends plays) from when they had it. `undefined` until known.
 */
export function useHasListening(): boolean | undefined {
  const categories = useDiscoverCategories()
  const music = categories.data?.some((c) => c.enabled && c.category === 'music')
  const plays = useMyPlays({ enabled: music === false })
  if (music) return true
  if (categories.isError || plays.isError) return false
  return plays.data && (plays.data.plays > 0 || plays.data.receiving)
}

const fetchImport = async () => (await unwrap(api.GET('/api/v1/me/plays/import'))).import ?? null

/** The member's one import, whatever its source; asked every two seconds while it is under way. */
export function usePlayImport() {
  const client = useQueryClient()
  return useQuery({
    queryKey: IMPORT,
    queryFn: async () => {
      const before = client.getQueryData<PlayImport | null>(IMPORT)
      const now = await fetchImport()
      if (isUnderWay(before) && !isUnderWay(now)) {
        void client.invalidateQueries({ queryKey: OVERVIEW })
      }
      return now
    },
    refetchInterval: (query) => (isUnderWay(query.state.data) ? 2_000 : false),
  })
}

/** Show `playImport` at once; an answer still on its way from before must not bring back the old. */
async function showImport(client: QueryClient, playImport: PlayImport | null) {
  await client.cancelQueries({ queryKey: IMPORT })
  client.setQueryData(IMPORT, playImport)
}

/** The music servers whose recorded plays the member can import. */
export function usePlayServers() {
  return useQuery({
    queryKey: SERVERS,
    queryFn: async () => (await unwrap(api.GET('/api/v1/me/plays/import/servers'))).servers,
  })
}

/** The token is in the answer and nowhere else: nothing of it stays in the cache. */
export function useStartReceiving() {
  const client = useQueryClient()
  return useMutation({
    gcTime: 0,
    mutationFn: () => unwrap(api.POST('/api/v1/me/plays/token')),
    onSuccess: () => client.invalidateQueries({ queryKey: OVERVIEW }),
  })
}

export function useStopReceiving() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => unwrap(api.DELETE('/api/v1/me/plays/token')),
    onSuccess: () => client.invalidateQueries({ queryKey: OVERVIEW }),
  })
}

/** The member has asked Spotify for their history (`true`), or no longer waits for it. */
export function useWaitForSpotify() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (waits: boolean) =>
      unwrap<unknown>(
        waits
          ? api.PUT('/api/v1/me/plays/spotify-request')
          : api.DELETE('/api/v1/me/plays/spotify-request'),
      ),
    onSuccess: () => client.invalidateQueries({ queryKey: OVERVIEW }),
  })
}

export function useConfirmImport() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: number) =>
      unwrap(api.POST('/api/v1/me/plays/import/confirm', { body: { id } })),
    onSuccess: async (confirmed) => {
      await showImport(client, confirmed)
      // Nobody waits for Spotify any more.
      await client.invalidateQueries({ queryKey: OVERVIEW })
    },
    onError: (error) => {
      if (errorCode(error) === 'plays.import_not_found') {
        return client.invalidateQueries({ queryKey: IMPORT })
      }
    },
  })
}

/** Discard an upload, or stop an import under way; what it added stays. */
export function useEndImport() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => unwrap(api.DELETE('/api/v1/me/plays/import')),
    onSuccess: async () => {
      await showImport(client, null)
      await client.invalidateQueries({ queryKey: OVERVIEW })
    },
  })
}

/** `gcTime: 0`: the password does not stay in the cache once the form is gone. */
export function useImportFromServer() {
  const client = useQueryClient()
  return useMutation({
    gcTime: 0,
    mutationFn: (login: { serviceId: number; username: string; password: string }) =>
      unwrap(api.POST('/api/v1/me/plays/import/servers', { body: login })),
    onSuccess: (started) => showImport(client, started),
    onError: () => client.invalidateQueries({ queryKey: IMPORT }),
  })
}

export function useDeletePlays() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => unwrap(api.DELETE('/api/v1/me/plays')),
    onSuccess: async () => {
      await showImport(client, null)
      await client.invalidateQueries({ queryKey: OVERVIEW })
    },
  })
}

/** The connection ended before Starr answered: anything from a lost network to a refusal. */
export const BROKE_OFF = 'broke_off'

export type Upload =
  | { phase: 'idle' }
  /** `sent`: 0–1. */
  | { phase: 'sending'; sent: number }
  /** All sent; Starr reads the file. */
  | { phase: 'checking' }
  /** `code`: an API error code or `BROKE_OFF`. */
  | { phase: 'refused'; code: string }

/**
 * Uploads a history file. Starr refuses some uploads before it has read them, and a browser that
 * is still sending then sees a broken connection instead of the reason. So what can be known
 * before is checked before, and after a break the state of the import tells the rest.
 */
export function useHistoryUpload() {
  const client = useQueryClient()
  const [upload, setUpload] = useState<Upload>({ phase: 'idle' })
  const running = useRef<AbortController | null>(null)
  // Leaving the page ends it: nothing would show how it went.
  useEffect(() => () => running.current?.abort(), [])

  const underWay = useCallback(async () => {
    const current = await fetchImport()
    await showImport(client, current)
    return isUnderWay(current)
  }, [client])

  const start = async (files: File[]) => {
    const [first] = files
    if (!first || running.current) return
    const controller = new AbortController()
    running.current = controller
    // The ZIP as it is; loose JSON files one after the other.
    const body = files.length === 1 ? first : new Blob(files)
    setUpload({ phase: 'sending', sent: 0 })
    try {
      if (body.size > MAX_UPLOAD_BYTES) throw new ApiError('plays.import_too_large', 413)
      if (await underWay()) throw new ApiError('plays.import_under_way', 409)
      controller.signal.throwIfAborted()
      const checked = await unwrap(
        api.POST('/api/v1/me/plays/import', {
          // The generated type of a binary body is `string`.
          body: body as unknown as string,
          bodySerializer: (file) => file,
          headers: { 'Content-Type': 'application/octet-stream' },
          signal: controller.signal,
          fetch: uploadFetch(body, (sent) => {
            if (!controller.signal.aborted) {
              setUpload(sent < 1 ? { phase: 'sending', sent } : { phase: 'checking' })
            }
          }),
        }),
      )
      await showImport(client, checked)
      setUpload({ phase: 'idle' })
    } catch (error) {
      if (controller.signal.aborted) {
        setUpload({ phase: 'idle' })
        return
      }
      let code = error instanceof ApiError ? error.code : BROKE_OFF
      if (code === BROKE_OFF && (await underWay().catch(() => false))) {
        code = 'plays.import_under_way'
      }
      setUpload({ phase: 'refused', code })
    } finally {
      if (running.current === controller) running.current = null
    }
  }

  return {
    upload,
    start: (files: File[]) => void start(files),
    /** End the upload that is running. */
    cancel: () => running.current?.abort(),
    /** Put the refusal away. */
    reset: () => setUpload((now) => (now.phase === 'refused' ? { phase: 'idle' } : now)),
  }
}

export type HistoryUpload = ReturnType<typeof useHistoryUpload>

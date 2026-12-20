import {
  keepPreviousData,
  type QueryClient,
  useMutation,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query'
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
const FIGURES = [...PLAYS, 'figures'] as const

export type MyPlays = components['schemas']['MyPlays']
export type PlayImport = components['schemas']['PlayImportInfo']
export type PlayServer = components['schemas']['PlayServer']
export type ListeningSummary = components['schemas']['MyListeningSummary']
export type TopPlays = components['schemas']['MyTopPlays']

/** The largest file Starr takes (1 GiB). */
export const MAX_UPLOAD_BYTES = 1024 ** 3

/** Confirmed or asked for, and not finished. */
export function isUnderWay(playImport: PlayImport | null | undefined): boolean {
  return playImport?.state === 'waiting' || playImport?.state === 'running'
}

/** What is stored of the member's listening, whether plays are received, and what is awaited. */
export function useMyPlays({
  enabled = true,
  refetchInterval = false,
}: { enabled?: boolean; refetchInterval?: number | false } = {}) {
  return useQuery({
    queryKey: OVERVIEW,
    queryFn: () => unwrap(api.GET('/api/v1/me/plays')),
    enabled,
    refetchInterval,
  })
}

/** The browser's time zone by its IANA name; UTC when the browser does not know it. */
export function timeZone(): string {
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone
  return zone && zone !== 'Etc/Unknown' ? zone : 'UTC'
}

/** The date on the member's calendar, also when the page stays open over midnight. */
function useToday(): string {
  const [today, setToday] = useState(() => new Date().toDateString())
  useEffect(() => {
    const look = setInterval(() => setToday(new Date().toDateString()), 60_000)
    return () => clearInterval(look)
  }, [])
  return today
}

/**
 * What the figures of a member's listening belong to: the stored plays. Part of their query keys,
 * so they are asked for again whenever `useMyPlays` finds plays added or deleted.
 */
const basis = (plays: MyPlays | undefined) =>
  [plays?.plays, plays?.firstPlayedAt, plays?.lastPlayedAt, timeZone()] as const

/**
 * What all plays add up to, with this day in earlier years, so it is asked for again when the day
 * is another one; `null`, without asking, when there are none. That `null` also keeps
 * deleted figures from coming back as the placeholder of the next ones.
 */
export function useListeningSummary(plays: MyPlays | undefined) {
  const today = useToday()
  return useQuery({
    queryKey: [...FIGURES, 'summary', today, ...basis(plays)],
    queryFn: () =>
      plays?.plays
        ? unwrap(
            api.GET('/api/v1/me/plays/summary', { params: { query: { timeZone: timeZone() } } }),
          )
        : null,
    enabled: !!plays,
    placeholderData: keepPreviousData,
  })
}

/**
 * What was played most and when, in one year or in all. `data.year` says which one: the year
 * before stays until the new one is there.
 */
export function useTopPlays(plays: MyPlays | undefined, year: number | null) {
  return useQuery({
    queryKey: [...FIGURES, 'top', year, ...basis(plays)],
    queryFn: async () => ({
      year,
      ...(await unwrap(
        api.GET('/api/v1/me/plays/top', {
          params: { query: { timeZone: timeZone(), ...(year !== null && { year }) } },
        }),
      )),
    }),
    enabled: !!plays && plays.plays > 0,
    placeholderData: keepPreviousData,
  })
}

/**
 * Whether the member has a listening page: with music, or with a history (or a music server that
 * still sends plays) from when they had it. `undefined` until known, also while it can't be asked:
 * a failed call says nothing about the member.
 */
export function useHasListening(): boolean | undefined {
  const categories = useDiscoverCategories()
  const music = categories.data?.some((c) => c.enabled && c.category === 'music')
  const plays = useMyPlays({ enabled: music === false })
  if (music !== false) return music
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

/**
 * Discard an upload, or stop an import under way; what it added stays. Names the import the member
 * sees: on another device it may have gone on, and then a discard (`checked`) is refused.
 */
export function useEndImport() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ id, state }: PlayImport) =>
      unwrap(
        api.DELETE('/api/v1/me/plays/import', {
          params: { query: { id, unconfirmed: state === 'checked' } },
        }),
      ),
    onSettled: () => client.invalidateQueries({ queryKey: PLAYS }),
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
      client.removeQueries({ queryKey: FIGURES })
      // The mixes made of them end as well.
      await client.invalidateQueries({ queryKey: ['me', 'mixes'] })
    },
  })
}

/** Answers of a proxy in front of Starr that gave up or found the file too large. */
const PROXY = new Set([413, 502, 503, 504])

/** Whether a failed upload carries no reason from Starr itself. */
const isUnexplained = (error: unknown) =>
  !(error instanceof ApiError) || (error.code === 'unavailable' && PROXY.has(error.status))

/** How often, two seconds apart, to look for the result of a check nobody told us about. */
const LOOKS = 15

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

  const look = useCallback(async () => {
    const current = await fetchImport()
    await showImport(client, current)
    return current
  }, [client])

  /** After a break: did Starr get the file anyway? It checks a complete one by itself. */
  const explain = async (before: number | undefined, complete: boolean, signal: AbortSignal) => {
    for (let looks = complete ? LOOKS : 1; looks > 0 && !signal.aborted; looks -= 1) {
      const current = await look().catch(() => null)
      if (isUnderWay(current)) return 'plays.import_under_way'
      if (current?.state === 'checked' && current.id !== before) return null
      if (looks > 1) await new Promise((resolve) => setTimeout(resolve, 2_000))
    }
    return BROKE_OFF
  }

  const start = async (files: File[]) => {
    const [first] = files
    if (!first || running.current) return
    const controller = new AbortController()
    running.current = controller
    // The ZIP as it is; loose JSON files one after the other.
    const body = files.length === 1 ? first : new Blob(files)
    setUpload({ phase: 'sending', sent: 0 })
    let before: number | undefined
    let complete = false
    try {
      if (body.size > MAX_UPLOAD_BYTES) throw new ApiError('plays.import_too_large', 413)
      const current = await look()
      if (isUnderWay(current)) throw new ApiError('plays.import_under_way', 409)
      before = current?.id
      controller.signal.throwIfAborted()
      const checked = await unwrap(
        api.POST('/api/v1/me/plays/import', {
          // The generated type of a binary body is `string`.
          body: body as unknown as string,
          bodySerializer: (file) => file,
          headers: { 'Content-Type': 'application/octet-stream' },
          signal: controller.signal,
          fetch: uploadFetch(body, (sent) => {
            complete = sent >= 1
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
      const code = isUnexplained(error)
        ? await explain(before, complete, controller.signal)
        : errorCode(error)
      setUpload(code && !controller.signal.aborted ? { phase: 'refused', code } : { phase: 'idle' })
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

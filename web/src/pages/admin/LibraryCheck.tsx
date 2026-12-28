import { RefreshCwIcon } from 'lucide-react'
import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'

import { type Consumer, useCategories } from '@/api/categories'
import { useApiErrorMessage } from '@/api/errors'
import { useLibrariesRead, useReadLibraries } from '@/api/libraries'
import { useJobRun, useRun } from '@/api/runs'
import { ActionButton } from '@/components/ActionButton'
import { Button } from '@/components/ui/button'
import { announce } from '@/lib/announce'
import { formatDateTime, formatRelative } from '@/lib/format'
import { serviceErrorKey } from '@/lib/services'
import { useNow } from '@/lib/useNow'

/** When the servers were read; the oldest counts, `null` while one of them never was. */
function lastRead(servers: Consumer[]): string | null {
  const times = servers.map((s) => s.libraryReadAt ?? null)
  if (times.includes(null)) return null
  return (times as string[]).reduce((oldest, at) => (at < oldest ? at : oldest))
}

/** How often to look while a server scans, or is about to. */
const SCAN_POLL_MS = 5_000

/**
 * When Starr last read the libraries of these servers, and a button to do it now, after a scan where
 * Starr may have the server do one: Starr finds a new album there only then. While it reads, the
 * button takes no second press. What went wrong stays until the next press or a later read: until
 * then the list below is as old as before.
 */
export function LibraryCheck({ servers }: { servers: Consumer[] }) {
  const { t } = useTranslation('admin')
  const now = useNow()
  const errorMessage = useApiErrorMessage()
  const read = useReadLibraries()
  const refresh = useLibrariesRead()
  const [running, setRunning] = useState<{ jobId: number; server: Consumer }[]>([])
  const [failed, setFailed] = useState<Failure[]>([])
  const [asked, setAsked] = useState(false)
  const scanning = servers.filter((s) => s.scans?.stage === 'running')
  const waiting = servers.filter((s) => s.scans?.stage === 'wanted')
  useCategories({ poll: scanning.length + waiting.length > 0 && SCAN_POLL_MS })
  // A read after a scan may have changed the list below.
  const reads = servers.map((s) => s.libraryReadAt).join()
  const [seen, setSeen] = useState(reads)
  useEffect(() => {
    if (seen === reads) return
    setSeen(reads)
    refresh()
    // refresh changes every render; a new read is what matters.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [seen, reads])
  // Said once, when nothing is left to wait for: a scan goes on after its job.
  const busy = read.isPending || running.length + scanning.length + waiting.length > 0
  useEffect(() => {
    if (!asked || busy) return
    setAsked(false)
    if (failed.length === 0) announce(t('wishlist.library.done'))
  }, [asked, busy, failed, t])
  if (servers.length === 0) return null
  const at = lastRead(servers)

  // Starr reads on its own, too.
  const unread = failed.filter(({ id, at }) => {
    const readAt = servers.find((s) => s.serviceId === id)?.libraryReadAt
    return !at || !readAt || Date.parse(readAt) <= Date.parse(at)
  })

  // Starr goes on trying for a day; until then the admin can have the server scan.
  const refused = servers.flatMap(({ serviceId, serviceName, scans }) =>
    scans?.on && !scans.paused && scans.error
      ? [{ serviceId, serviceName, error: scans.error }]
      : [],
  )

  // A code of a newer release has no sentence here.
  const why = (code: string) => t(serviceErrorKey(code), { defaultValue: code })
  const start = async () => {
    setFailed([])
    const jobs = await read.mutateAsync(servers.map((s) => s.serviceId))
    // One that can't be asked doesn't keep the others from being watched.
    setRunning(
      jobs.flatMap((job, i) =>
        job.status === 'fulfilled' ? [{ jobId: job.value, server: servers[i] }] : [],
      ),
    )
    const failure = jobs.find((job) => job.status === 'rejected')
    if (failure) toast.error(errorMessage(failure.reason))
    else setAsked(true)
  }
  const finish = async (server: Consumer, result: Result) => {
    if (!result.ok)
      setFailed((all) => [...all, { ...result, id: server.serviceId, name: server.serviceName }])
    // Whether the server still scans is known only after this.
    await refresh()
    setRunning((jobs) => jobs.filter((j) => j.server.serviceId !== server.serviceId))
  }

  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
      <p className="text-sm text-text-2">
        {at ? (
          <time dateTime={at} title={formatDateTime(at)}>
            {t('wishlist.library.last', { when: formatRelative(at, now) })}
          </time>
        ) : (
          t('wishlist.library.never')
        )}
      </p>
      <ActionButton
        onClick={() => void start()}
        busy={read.isPending || running.length > 0}
        doing="checking"
        icon={<RefreshCwIcon aria-hidden />}
      >
        {t('wishlist.library.check')}
      </ActionButton>
      {running.map(({ jobId, server }) => (
        <Watch
          key={server.serviceId}
          jobId={jobId}
          onDone={(result) => void finish(server, result)}
        />
      ))}
      <div role="status" className="flex max-w-prose basis-full flex-col gap-1 empty:hidden">
        {scanning.map((s) => (
          <p key={s.serviceId} className="text-sm text-text-2">
            {t('wishlist.library.scanning', { service: s.serviceName })}
          </p>
        ))}
        {waiting.map((s) => (
          <p key={s.serviceId} className="text-sm text-text-2">
            {t('wishlist.library.scanFollows', { service: s.serviceName })}
          </p>
        ))}
      </div>
      <div
        role="alert"
        className="flex basis-full flex-wrap items-center gap-x-4 gap-y-2 empty:hidden"
      >
        {(unread.length > 0 || refused.length > 0) && (
          <>
            <div className="flex max-w-prose flex-col gap-1 text-sm text-warn">
              {unread.map(({ id, name, code }) => (
                <p key={id}>
                  {code
                    ? t('wishlist.library.failedWhy', { service: name, why: why(code) })
                    : t('wishlist.library.failed', { service: name })}
                </p>
              ))}
              {refused.map(({ serviceId, serviceName, error }) => (
                <p key={`scan-${serviceId}`}>
                  {t('wishlist.library.scanFailed', { service: serviceName, why: why(error) })}
                </p>
              ))}
            </div>
            <Button asChild size="sm">
              <Link to="/admin/media/services">{t('inbox.service.open')}</Link>
            </Button>
          </>
        )}
      </div>
    </div>
  )
}

/** Why a read failed, and when it ended. */
type Reason = { code?: string | null; at?: string | null }
type Failure = Reason & { id: number; name: string }
type Result = { ok: true } | ({ ok: false } & Reason)

/** Polls one queued read until it finished, and then for why it failed. */
function Watch({ jobId, onDone }: { jobId: number; onDone: (result: Result) => void }) {
  const run = useJobRun(jobId).data
  const finished = run != null && run.state !== 'running'
  // How a scan went is told by the server's own state; its run may be about several servers.
  const scan = run?.kind === 'library.scan'
  const ok = finished && run.state === 'succeeded' && (scan || run.expectation !== 'unmet')
  const detail = useRun(finished && !ok ? run.id : null)
  // Without the reason it still failed.
  const known = finished && (ok || !detail.isPending)
  useEffect(() => {
    if (!known) return
    const item = detail.data?.report?.items?.find((i) => i.outcome === 'failed')
    onDone(ok ? { ok } : { ok, code: item?.code, at: run.finishedAt })
    // onDone changes every render; the transition to finished is what matters.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [known])
  return null
}

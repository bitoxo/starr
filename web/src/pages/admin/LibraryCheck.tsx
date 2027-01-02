import { RefreshCwIcon } from 'lucide-react'
import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useAttention } from '@/api/attention'
import { type Consumer, useCategories } from '@/api/categories'
import { useApiErrorMessage } from '@/api/errors'
import { useLibrariesRead, useReadLibrary } from '@/api/libraries'
import { useJobRun, useRun } from '@/api/runs'
import { ActionButton } from '@/components/ActionButton'
import { announce } from '@/lib/announce'
import { formatDateTime, formatRelative } from '@/lib/format'
import { serviceErrorKey } from '@/lib/services'
import { useNow } from '@/lib/useNow'

/** How often to look while a server scans, or is about to. */
const SCAN_POLL_MS = 5_000

/**
 * At a music server while Starr waits for albums there: when its library was last read, and a button
 * to do it now. Shows nothing at any other service, nor while Lidarr gets the music.
 */
export function LibraryCheck({ serviceId }: { serviceId: number }) {
  const waits = useAttention().data?.wishlist ?? false
  const music = useCategories().data?.find((c) => c.category === 'music')
  const server = music?.consumers.find((c) => c.serviceId === serviceId)
  return waits && server ? <Check server={server} /> : null
}

/**
 * The read comes after a scan where Starr may have the server do one: Starr finds a new album there
 * only then. While it reads, the button takes no second press. What went wrong stays until the next
 * press or a later read: until then Starr knows no more than before.
 */
function Check({ server }: { server: Consumer }) {
  const { t } = useTranslation('admin')
  const now = useNow()
  const errorMessage = useApiErrorMessage()
  const read = useReadLibrary()
  const refresh = useLibrariesRead()
  const [jobId, setJobId] = useState<number | null>(null)
  const [failure, setFailure] = useState<Reason | null>(null)
  const [asked, setAsked] = useState(false)
  const { serviceName: service, libraryReadAt: readAt, scans } = server
  const scanning = scans?.stage === 'running'
  const waiting = scans?.stage === 'wanted'
  useCategories({ poll: scanning || waiting ? SCAN_POLL_MS : true })
  // A read after a scan may have changed what is open.
  const [seen, setSeen] = useState(readAt)
  useEffect(() => {
    if (seen === readAt) return
    setSeen(readAt)
    refresh()
    // refresh changes every render; a new read is what matters.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [seen, readAt])
  // Said once, when nothing is left to wait for: a scan goes on after its job.
  const busy = read.isPending || jobId !== null || scanning || waiting
  useEffect(() => {
    if (!asked || busy) return
    setAsked(false)
    if (!failure) announce(t('libraryCheck.done'))
  }, [asked, busy, failure, t])

  // Starr reads on its own, too.
  const unread =
    failure && (!failure.at || !readAt || Date.parse(readAt) <= Date.parse(failure.at))
      ? failure
      : null
  // Starr goes on trying for a day; until then the admin can have the server scan.
  const refused = scans?.on && !scans.paused ? scans.error : null
  // A code of a newer release has no sentence here.
  const why = (code: string) => t(serviceErrorKey(code), { defaultValue: code })

  const start = async () => {
    setFailure(null)
    try {
      setJobId(await read.mutateAsync(server.serviceId))
      setAsked(true)
    } catch (error) {
      toast.error(errorMessage(error))
    }
  }
  const finish = async (result: Result) => {
    if (!result.ok) setFailure(result)
    // Whether the server still scans is known only after this.
    await refresh()
    setJobId(null)
  }

  return (
    <div className="flex max-w-full flex-col items-start gap-1 text-sm">
      <p className="text-text-2">
        {readAt ? (
          <time dateTime={readAt} title={formatDateTime(readAt)}>
            {t('libraryCheck.last', { when: formatRelative(readAt, now) })}
          </time>
        ) : (
          t('libraryCheck.never')
        )}
      </p>
      <ActionButton
        size="sm"
        onClick={() => void start()}
        busy={read.isPending || jobId !== null}
        doing="checking"
        aria-label={t('libraryCheck.label', { service })}
        icon={<RefreshCwIcon aria-hidden />}
      >
        {t('libraryCheck.check')}
      </ActionButton>
      {jobId !== null && <Watch jobId={jobId} onDone={(result) => void finish(result)} />}
      <div role="status" className="text-text-2 empty:hidden">
        {scanning && <p>{t('libraryCheck.scanning', { service })}</p>}
        {waiting && <p>{t('libraryCheck.scanFollows', { service })}</p>}
      </div>
      <div role="alert" className="flex flex-col gap-1 wrap-anywhere text-warn empty:hidden">
        {unread && (
          <p>
            {unread.code
              ? t('libraryCheck.failedWhy', { service, why: why(unread.code) })
              : t('libraryCheck.failed', { service })}
          </p>
        )}
        {refused && <p>{t('libraryCheck.scanFailed', { service, why: why(refused) })}</p>}
      </div>
    </div>
  )
}

/** Why a read failed, and when it ended. */
type Reason = { code?: string | null; at?: string | null }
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

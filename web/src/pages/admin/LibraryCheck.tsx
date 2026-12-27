import { RefreshCwIcon } from 'lucide-react'
import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import type { Consumer } from '@/api/categories'
import { useApiErrorMessage } from '@/api/errors'
import { useLibrariesRead, useReadLibraries } from '@/api/libraries'
import { useJobRun } from '@/api/runs'
import { ActionButton } from '@/components/ActionButton'
import { announce } from '@/lib/announce'
import { formatDateTime, formatRelative } from '@/lib/format'
import { useNow } from '@/lib/useNow'

/** When the servers were read; the oldest counts, `null` while one of them never was. */
function lastRead(servers: Consumer[]): string | null {
  const times = servers.map((s) => s.libraryReadAt ?? null)
  if (times.includes(null)) return null
  return (times as string[]).reduce((oldest, at) => (at < oldest ? at : oldest))
}

/**
 * When Starr last read the libraries of these servers, and a button to do it now: Starr finds a
 * new album there only then. While it reads, the button takes no second press.
 */
export function LibraryCheck({ servers }: { servers: Consumer[] }) {
  const { t } = useTranslation('admin')
  const now = useNow()
  const errorMessage = useApiErrorMessage()
  const read = useReadLibraries()
  const refresh = useLibrariesRead()
  const [running, setRunning] = useState<{ jobId: number; name: string }[]>([])
  if (servers.length === 0) return null
  const at = lastRead(servers)

  const start = async () => {
    const jobs = await read.mutateAsync(servers.map((s) => s.serviceId))
    // One that can't be asked doesn't keep the others from being watched.
    setRunning(
      jobs.flatMap((job, i) =>
        job.status === 'fulfilled' ? [{ jobId: job.value, name: servers[i].serviceName }] : [],
      ),
    )
    const refused = jobs.find((job) => job.status === 'rejected')
    if (refused) toast.error(errorMessage(refused.reason))
  }
  const finish = (jobId: number, name: string, ok: boolean) => {
    setRunning((jobs) => jobs.filter((j) => j.jobId !== jobId))
    refresh()
    if (ok) announce(t('wishlist.library.done'))
    else toast.error(t('wishlist.library.failed', { service: name }))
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
      {running.map(({ jobId, name }) => (
        <Watch key={jobId} jobId={jobId} onDone={(ok) => finish(jobId, name, ok)} />
      ))}
    </div>
  )
}

/** Polls one queued read until it finished. */
function Watch({ jobId, onDone }: { jobId: number; onDone: (ok: boolean) => void }) {
  const run = useJobRun(jobId).data
  const finished = run != null && run.state !== 'running'
  useEffect(() => {
    if (finished) onDone(run.state === 'succeeded' && run.expectation !== 'unmet')
    // onDone changes every render; the transition to finished is what matters.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [finished])
  return null
}

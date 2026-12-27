import { useQuery } from '@tanstack/react-query'
import { CircleAlertIcon, CircleCheckIcon, TriangleAlertIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { api } from '@/api/client'
import { unwrap } from '@/api/errors'
import { useJobRun, useRun } from '@/api/runs'
import { Spinner } from '@/components/Spinner'
import { ServiceNotices } from '@/components/ServiceStatusChip'
import { TechnicalDetails } from '@/components/TechnicalDetails'
import { serviceErrorTopic } from '@/lib/docs/admin'
import { checkResult, serviceErrorKey } from '@/lib/services'
import { cn } from '@/lib/utils'

import { AdminDocsLink } from './AdminDocsLink'

/*
 * The check of a service's connection, followed from the queued job to its outcome: for a new
 * service (the wizard) and for a changed URL or key (the edit form).
 */

/**
 * The service as its finished check left it. Kept per job, apart from the other service queries: ids
 * are used again after a removal, and an attempt removed after its check is not asked for again.
 */
function useCheckedService(id: number | null, jobId: number | null, finished: boolean) {
  return useQuery({
    queryKey: ['service-check', jobId],
    enabled: finished && id !== null,
    staleTime: Infinity,
    queryFn: () => unwrap(api.GET('/api/v1/services/{id}', { params: { path: { id: id ?? 0 } } })),
  })
}

const NO_NOTICES: string[] = []

export type CheckOutcome = {
  tone: 'info' | 'ok' | 'warn' | 'bad'
  message: string
  /** No result: the run broke off, or it can't be read. Says nothing about the address or key. */
  unfinished: boolean
  /** The error code behind a failure or warning. */
  code: string | null
  /** The service's own words, behind "Technical details". */
  extra: string | null
  /** The finished run, for its link. */
  runId: number | null
  /** A changed URL or key failed its check: the previous settings stay. */
  notApplied: boolean
  /** What the admin should know about the version the check found. */
  notices: string[]
}

/**
 * Follows a queued check to its outcome. With `candidate`, the job checks a changed URL or key:
 * it is applied when the check passes, otherwise the service's `candidate` carries the error.
 */
export function useCheckOutcome({
  serviceId,
  jobId,
  typeName,
  candidate,
}: {
  /** Null while there is nothing to follow yet. */
  serviceId: number | null
  jobId: number | null
  typeName: string
  candidate: boolean
}): CheckOutcome {
  const { t } = useTranslation('admin')
  const run = useJobRun(jobId).data ?? null
  const finished = run !== null && run.state !== 'running'
  const checked = useCheckedService(serviceId, jobId, finished)
  const service = checked.data
  const detail = useRun(finished && run ? run.id : null).data
  const extra = detail?.report?.items?.[0]?.detail ?? null
  const runId = finished && run ? run.id : null
  const waiting: CheckOutcome = {
    tone: 'info',
    message: run ? t('services.check.running') : t('services.check.queued'),
    unfinished: false,
    code: null,
    extra: null,
    runId: null,
    notApplied: false,
    notices: NO_NOTICES,
  }

  if (finished && run && run.state !== 'succeeded') {
    return {
      tone: 'bad',
      message: t('services.check.jobFailed', { error: run.error ?? run.state }),
      unfinished: true,
      code: null,
      extra: null,
      runId,
      // The change is still waiting: it can be corrected or dropped.
      notApplied: candidate && service?.candidate != null,
      notices: NO_NOTICES,
    }
  }
  if (finished && checked.isError) {
    return {
      ...waiting,
      tone: 'bad',
      message: t('services.errors.unavailable'),
      unfinished: true,
      runId,
    }
  }
  if (!finished || !service) return waiting
  const errorText = (code: string) =>
    t(serviceErrorKey(code), { defaultValue: t('services.errors.unknown') })
  if (candidate && service.candidate) {
    if (service.candidate.error == null) return waiting
    return {
      tone: 'bad',
      message: t('services.check.notApplied', { error: errorText(service.candidate.error) }),
      unfinished: false,
      code: service.candidate.error,
      extra,
      runId,
      notApplied: true,
      notices: NO_NOTICES,
    }
  }
  if (candidate) {
    // Applied only if this run checked it and it passed; otherwise it was dropped meanwhile.
    const item = detail?.report?.items?.[0]
    if (!item) return waiting
    if (item.outcome !== 'succeeded') {
      return {
        tone: 'warn',
        message: t('services.check.dropped'),
        unfinished: false,
        code: null,
        extra: null,
        runId,
        notApplied: false,
        notices: NO_NOTICES,
      }
    }
  }
  const status = checkResult(service)
  if (status === 'ok') {
    const version = service.detectedVersion ?? ''
    return {
      tone: 'ok',
      message: candidate
        ? t('services.check.applied', { type: typeName, version })
        : t('services.check.ok', { type: typeName, version }),
      unfinished: false,
      code: null,
      extra: null,
      runId,
      notApplied: false,
      notices: service.notices,
    }
  }
  if (!service.lastError) return waiting
  return {
    tone: status === 'warning' ? 'warn' : 'bad',
    message: errorText(service.lastError),
    unfinished: false,
    code: service.lastError,
    extra,
    runId,
    notApplied: false,
    notices: service.notices,
  }
}

/** Shows the outcome of a check as it comes in. */
export function CheckResult({ outcome }: { outcome: CheckOutcome }) {
  const { t } = useTranslation('admin')
  const { tone } = outcome
  const help = serviceErrorTopic(outcome.code)
  const icon = {
    info: <Spinner className="text-info" />,
    ok: <CircleCheckIcon aria-hidden className="size-4 shrink-0 text-ok" />,
    warn: <TriangleAlertIcon aria-hidden className="size-4 shrink-0 text-warn" />,
    bad: <CircleAlertIcon aria-hidden className="size-4 shrink-0 text-bad" />,
  }[tone]

  return (
    <div
      role="status"
      aria-live="polite"
      className={cn(
        'chip flex flex-col gap-2 rounded-card px-4 py-3 text-base',
        {
          info: '[--chip:var(--color-info)]',
          ok: '[--chip:var(--color-ok)]',
          warn: '[--chip:var(--color-warn)]',
          bad: '[--chip:var(--color-bad)]',
        }[tone],
      )}
    >
      <div className="flex items-start gap-2.5">
        <span className="mt-0.5">{icon}</span>
        <span>{outcome.message}</span>
      </div>
      {outcome.notApplied && (
        <p className="pl-6.5 text-sm text-text-2">{t('services.check.notAppliedHint')}</p>
      )}
      {help && <AdminDocsLink topic={help} className="ml-6.5" />}
      <ServiceNotices service={outcome} className="pl-6.5" />
      {outcome.extra && <TechnicalDetails text={outcome.extra} className="pl-6.5" />}
      {outcome.runId !== null && (
        <Link
          to={`/admin/system/runs?run=${outcome.runId}`}
          className="pl-6.5 text-sm underline underline-offset-2 opacity-90 transition-opacity hover:opacity-100"
        >
          {t('services.check.viewRun')}
        </Link>
      )}
    </div>
  )
}

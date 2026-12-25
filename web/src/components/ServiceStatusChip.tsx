import { TriangleAlertIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import type { Service } from '@/api/services'
import { StatusChip, type StatusTone } from '@/components/StatusChip'
import { formatDateTime, formatRelative } from '@/lib/format'
import {
  lastKnownAt,
  type ServiceStatus,
  serviceErrorKey,
  serviceNoticeKey,
  serviceStatus,
} from '@/lib/services'
import { useNow } from '@/lib/useNow'
import { cn } from '@/lib/utils'

const TONE: Record<ServiceStatus, StatusTone> = {
  pending: 'info',
  ok: 'ok',
  warning: 'warn',
  unreachable: 'bad',
  error: 'bad',
  stale: 'neutral',
}

export function ServiceStatusChip({ service }: { service: Service }) {
  const { t } = useTranslation('admin')
  const status = serviceStatus(service, useNow())
  return <StatusChip tone={TONE[status]}>{t(`services.status.${status}`)}</StatusChip>
}

/** Below the status chip: since when it is so, why, and how old that knowledge is. */
export function ServiceStatusDetail({ service }: { service: Service }) {
  const { t } = useTranslation('admin')
  const now = useNow()
  const status = serviceStatus(service, now)
  if (status === 'pending') return null
  const since = status === 'stale' ? lastKnownAt(service) : service.failingSince
  return (
    <div className="text-sm text-text-3">
      {since && (
        <p>
          <time dateTime={since}>{t('services.since', { when: formatDateTime(since) })}</time>
        </p>
      )}
      {status !== 'stale' && service.lastError && (
        <p>
          {t(serviceErrorKey(service.lastError), { defaultValue: t('services.errors.unknown') })}
        </p>
      )}
      {status === 'stale' ? (
        <p>{t('services.staleHint')}</p>
      ) : (
        service.lastCheckAt && (
          <p>
            <time dateTime={service.lastCheckAt} title={formatDateTime(service.lastCheckAt)}>
              {t('services.checked', { when: formatRelative(service.lastCheckAt, now) })}
            </time>
          </p>
        )
      )}
    </div>
  )
}

/** What the admin should know about a service's version (e.g. an update that fixes access). */
export function ServiceNotices({
  service,
  className,
}: {
  service: Pick<Service, 'notices'>
  className?: string
}) {
  const { t } = useTranslation('admin')
  if (service.notices.length === 0) return null
  return (
    <ul className={cn('flex flex-col gap-1', className)}>
      {service.notices.map((code) => (
        <li key={code} className="flex items-start gap-1.5 text-sm text-warn">
          <TriangleAlertIcon aria-hidden className="mt-0.5 size-3.5 shrink-0" />
          {t(serviceNoticeKey(code), { defaultValue: code })}
        </li>
      ))}
    </ul>
  )
}

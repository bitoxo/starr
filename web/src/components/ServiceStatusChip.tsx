import { TriangleAlertIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import type { Service } from '@/api/services'
import { StatusChip, type StatusTone } from '@/components/StatusChip'
import { type ServiceStatus, serviceNoticeKey, serviceStatus } from '@/lib/services'
import { cn } from '@/lib/utils'

const TONE: Record<ServiceStatus, StatusTone> = {
  pending: 'info',
  ok: 'ok',
  warning: 'warn',
  error: 'bad',
}

export function ServiceStatusChip({ service }: { service: Service }) {
  const { t } = useTranslation('admin')
  const status = serviceStatus(service)
  return <StatusChip tone={TONE[status]}>{t(`services.status.${status}`)}</StatusChip>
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

import { HourglassIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { type MyQuota, useMyQuotas } from '@/api/me'
import type { CategoryName } from '@/api/members'
import { CategoryDot } from '@/components/CategoryDot'
import { formatWeekday } from '@/lib/format'
import { atLimit, quotaLine } from '@/lib/quota'
import { cn } from '@/lib/utils'

/** "3 of 5 used in the last 7 days". */
function useUsage() {
  const { t } = useTranslation('member')
  return (q: MyQuota) => t('allowance.used', { used: q.used, limit: q.limit, count: q.days })
}

/**
 * The member's quota in the request dialog, before they click: unobtrusive usage while what they
 * ask for fits, "this one needs approval" at the limit (with the day the next one is free), how
 * many fit when only some of the chosen seasons do. `units` counts what nobody asked for yet,
 * `joined` what someone else asked for already (free only while its download runs: "may need
 * approval"). Nothing for a category without a quota.
 */
export function QuotaNote({
  category,
  units,
  joined = 0,
  className,
}: {
  category: CategoryName
  units: number
  joined?: number
  className?: string
}) {
  const { t } = useTranslation('member')
  const usage = useUsage()
  const quotas = useMyQuotas()
  const quota = quotas.data?.find((q) => q.category === category)
  if (!quota) return null
  const line = quotaLine(quota, units, joined)
  if (line.kind === 'usage') {
    return <p className={cn('text-sm text-text-3', className)}>{usage(quota)}</p>
  }
  const common = {
    used: quota.used,
    units: t(`allowance.ofUnits.${category}`, { count: quota.limit }),
    period: t('allowance.period', { count: quota.days }),
  }
  const text =
    line.kind === 'part'
      ? t('allowance.part', {
          ...common,
          count: line.fits,
          fits: t(`allowance.units.${category}`, { count: line.fits }),
        })
      : line.kind === 'maybe'
        ? t('allowance.maybe', common)
        : quota.nextFreeAt
          ? t('allowance.overNextFree', { ...common, date: formatWeekday(quota.nextFreeAt) })
          : t('allowance.over', common)
  return (
    <p className={cn('flex items-start gap-2 text-sm text-text-2', className)}>
      <HourglassIcon aria-hidden className="mt-0.5 size-4 shrink-0 text-warn" strokeWidth={1.75} />
      <span>{text}</span>
    </p>
  )
}

/**
 * "Your allowance" on the profile: each limited category with what is used, and the day the next
 * one is free once the quota is used up. In request mode approval it is information only: those
 * requests wait for approval either way.
 */
export function AllowanceList({ quotas }: { quotas: MyQuota[] }) {
  const { t } = useTranslation(['member', 'common'])
  const usage = useUsage()
  return (
    <ul className="flex flex-col divide-y divide-line">
      {quotas.map((q) => {
        const full = atLimit(q)
        return (
          <li key={q.category} className="flex flex-col gap-2 py-3 first:pt-0 last:pb-0">
            <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1">
              <span className="flex items-center gap-2 text-base text-text">
                <CategoryDot category={q.category} />
                {t(`common:categories.${q.category}`)}
              </span>
              <span className="text-sm text-text-2">{usage(q)}</span>
            </div>
            <div aria-hidden className="h-1 overflow-hidden rounded-full bg-night-2">
              <div
                className={cn('h-full rounded-full', full ? 'bg-warn' : 'bg-text-3')}
                style={{ width: `${Math.min(100, (q.used / q.limit) * 100)}%` }}
              />
            </div>
            {(full && q.nextFreeAt) || q.requestMode === 'approval' ? (
              <p className="text-sm text-text-3">
                {[
                  full && q.nextFreeAt
                    ? t('allowance.nextFree', { date: formatWeekday(q.nextFreeAt) })
                    : null,
                  q.requestMode === 'approval' ? t('allowance.approvalAnyway') : null,
                ]
                  .filter(Boolean)
                  .join(' · ')}
              </p>
            ) : null}
          </li>
        )
      })}
    </ul>
  )
}

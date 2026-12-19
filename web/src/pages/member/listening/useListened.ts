import { useTranslation } from 'react-i18next'

import { formatMinutes, formatNumber } from '@/lib/format'
import { chartHours } from '@/lib/listening'

/** Time heard in words: "512 hours"; below ten hours to the minute, "3 h 12 min". */
export function useListened() {
  const { t } = useTranslation('member')
  return (ms: number) => {
    const hours = chartHours(ms)
    return hours < 10
      ? formatMinutes(ms / 60_000)
      : t('listening.figures.hours', { count: hours, number: formatNumber(hours) })
  }
}

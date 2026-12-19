import { useTranslation } from 'react-i18next'

import type { TopPlays } from '@/api/plays'
import { formatDayOfWeek, formatHour, formatShare } from '@/lib/format'

import { HeatMap } from './HeatMap'
import { useListened } from './useListened'

const DAYS = [0, 1, 2, 3, 4, 5, 6] as const
const HOURS = Array.from({ length: 24 }, (_, hour) => hour)

/** Time by weekday and hour. */
export function WhenYouListen({
  top,
  peak,
  period,
}: {
  top: TopPlays
  /** The hour of the week with the most time, 0–167. */
  peak: number
  period: string
}) {
  const { t } = useTranslation('member')
  const listened = useListened()
  const most = top.week.flat()[peak] ?? 0
  const bestDay = DAYS[Math.floor(peak / 24)] ?? 0
  const value = (ms: number) => (ms > 0 ? listened(ms) : t('listening.figures.nothing'))

  return (
    <section
      aria-labelledby="listening-when"
      className="flex min-w-0 flex-col gap-5 rounded-panel bg-night-1 p-5 sm:p-6"
    >
      <div className="flex flex-col gap-1.5">
        <h2 id="listening-when" className="type-display text-2xl font-bold text-balance text-text">
          {t('listening.figures.when.title', {
            day: t(`listening.figures.when.day${bestDay}`),
            hour: formatHour(peak % 24),
          })}
        </h2>
        <p className="text-base text-pretty text-text-2">
          {t('listening.figures.when.text', { period, share: formatShare(most / top.msHeard) })}
        </p>
      </div>
      <HeatMap
        label={t('listening.figures.when.chart')}
        columns={HOURS.map(formatHour)}
        rows={DAYS.map((day) => ({
          key: day,
          head: (
            <>
              <span aria-hidden>{formatDayOfWeek(day, 'short')}</span>
              <span className="sr-only">{formatDayOfWeek(day)}</span>
            </>
          ),
          ms: top.week[day] ?? [],
        }))}
        most={most}
        value={value}
        tip={(day, hour) => {
          const ms = top.week[day]?.[hour] ?? 0
          const share = ms / top.msHeard
          return {
            title: t('listening.figures.when.cell', {
              day: formatDayOfWeek(day),
              hour: formatHour(hour),
            }),
            text:
              share >= 0.001
                ? t('listening.figures.when.cellShare', {
                    time: value(ms),
                    share: formatShare(share),
                  })
                : value(ms),
          }
        }}
        foot={[0, 6, 12, 18].map((hour) => (
          <td key={hour} colSpan={6} className="p-0 pt-1 text-sm text-text-2">
            {formatHour(hour)}
          </td>
        ))}
        headClass="w-8"
        cellClass="h-6.5 lg:h-8"
      />
    </section>
  )
}

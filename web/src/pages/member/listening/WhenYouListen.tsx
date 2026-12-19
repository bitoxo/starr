import { type PointerEvent, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { TopPlays } from '@/api/plays'
import { formatDayOfWeek, formatHour, formatShare } from '@/lib/format'
import { step } from '@/lib/listening'
import { useRovingFocus } from '@/lib/roving'
import { cn } from '@/lib/utils'

import { useListened } from './useListened'

const FILL = ['bg-night-2', 'bg-data-1', 'bg-data-2', 'bg-data-3', 'bg-data-4'] as const

/** Where the label of an hour stands, so that it never leaves the chart. */
const ALIGN = (hour: number) =>
  hour < 8 ? 'left-0' : hour > 15 ? 'right-0' : 'left-1/2 -translate-x-1/2'

/**
 * Time by weekday and hour. One table for everybody: a grid that is one tab stop and moves with
 * the arrow keys, each cell with its value, which is shown on hover, focus and tap.
 */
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
  const roving = useRovingFocus<HTMLTableCellElement>(7 * 24, { grid: true })
  const [shown, setShown] = useState<number | null>(null)
  const grid = useRef<HTMLTableElement>(null)
  // A tap may leave the focus where it was, so there is no blur to wait for.
  useEffect(() => {
    if (shown === null) return
    const outside = (event: Event) => {
      if (event.target instanceof Node && !grid.current?.contains(event.target)) setShown(null)
    }
    document.addEventListener('pointerdown', outside)
    return () => document.removeEventListener('pointerdown', outside)
  }, [shown])
  const most = top.week.flat()[peak] ?? 0
  const days = [0, 1, 2, 3, 4, 5, 6] as const
  const bestDay = days[Math.floor(peak / 24)] ?? 0

  /** Follows a mouse, and a finger that slides over the chart. */
  const point = (event: PointerEvent) => {
    const under = document.elementFromPoint?.(event.clientX, event.clientY) ?? event.target
    const hour = (under as HTMLElement).closest<HTMLElement>('[data-hour]')?.dataset.hour
    if (hour !== undefined) setShown(Number(hour))
  }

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
      <table
        ref={grid}
        role="grid"
        aria-label={t('listening.figures.when.chart')}
        onKeyDown={(event) => {
          if (event.key === 'Escape') setShown(null)
          roving.onKeyDown(event)
        }}
        onPointerDown={point}
        onPointerMove={point}
        onPointerLeave={(event) => event.pointerType === 'mouse' && setShown(null)}
        onPointerCancel={() => setShown(null)}
        onBlur={() => setShown(null)}
        className="-mx-0.5 w-full table-fixed touch-pan-y border-separate border-spacing-0.5"
      >
        <thead>
          <tr>
            <td className="w-8" />
            {top.week[0]?.map((_, hour) => (
              <th key={hour} scope="col" className="h-0 p-0">
                <span className="sr-only">{formatHour(hour)}</span>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {days.map((day) => (
            <tr key={day}>
              <th scope="row" className="p-0 text-left text-sm font-normal text-text-2">
                <span aria-hidden>{formatDayOfWeek(day, 'short')}</span>
                <span className="sr-only">{formatDayOfWeek(day)}</span>
              </th>
              {top.week[day]?.map((ms, hour) => {
                const index = day * 24 + hour
                const item = roving.itemProps(index)
                const value = ms > 0 ? listened(ms) : t('listening.figures.when.nothing')
                return (
                  <td
                    key={hour}
                    {...item}
                    role="gridcell"
                    data-hour={index}
                    onFocus={() => {
                      item.onFocus()
                      setShown(index)
                    }}
                    className={cn(
                      'relative h-6.5 rounded-[3px] lg:h-8 p-0',
                      FILL[step(ms, most)],
                      shown === index && 'ring-2 ring-text',
                    )}
                  >
                    <span className="sr-only">{value}</span>
                    {shown === index && (
                      <span
                        aria-hidden
                        className={cn(
                          'pointer-events-none absolute bottom-full z-10 mb-2 flex w-max flex-col rounded-control border border-line bg-night-2 px-3 py-2 text-sm text-text-2',
                          ALIGN(hour),
                        )}
                      >
                        <span className="font-semibold text-text">
                          {t('listening.figures.when.cell', {
                            day: formatDayOfWeek(day),
                            hour: formatHour(hour),
                          })}
                        </span>
                        {ms / top.msHeard >= 0.001
                          ? t('listening.figures.when.cellShare', {
                              time: value,
                              share: formatShare(ms / top.msHeard),
                            })
                          : value}
                      </span>
                    )}
                  </td>
                )
              })}
            </tr>
          ))}
        </tbody>
        <tfoot aria-hidden>
          <tr>
            <td />
            {[0, 6, 12, 18].map((hour) => (
              <td key={hour} colSpan={6} className="p-0 pt-1 text-sm text-text-2">
                {formatHour(hour)}
              </td>
            ))}
          </tr>
        </tfoot>
      </table>
      <div aria-hidden className="mt-auto flex items-center gap-0.5 text-sm text-text-2">
        <span className="mr-1.5">{t('listening.figures.when.less')}</span>
        {FILL.map((fill) => (
          <span key={fill} className={cn('h-2.5 w-4.5 rounded-[2px]', fill)} />
        ))}
        <span className="ml-1.5">{t('listening.figures.when.more')}</span>
      </div>
    </section>
  )
}

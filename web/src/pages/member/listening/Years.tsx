import { useEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { formatNumber } from '@/lib/format'
import { bestYear, chartHours, isThisYear, type Year } from '@/lib/listening'
import { useRovingFocus } from '@/lib/roving'
import { cn } from '@/lib/utils'

import { usePlaysText } from './parts'
import { useListened } from './useListened'

/** Hours per year. A year is also the filter of the sections below. */
export function Years({
  years,
  picked,
  onPick,
}: {
  years: Year[]
  picked: number | null
  onPick: (year: number | null) => void
}) {
  const { t } = useTranslation('member')
  const listened = useListened()
  const playsText = usePlaysText()
  const roving = useRovingFocus<HTMLButtonElement>(years.length)
  const best = bestYear(years)
  // Two figures per year when four would run into each other.
  const crowded = years.length > 16
  const box = useRef<HTMLDivElement>(null)
  // More years than fit: begin where the bright bar is. Only once, then the member scrolls.
  useEffect(() => {
    const bright = box.current?.querySelector<HTMLElement>('[data-bright]')
    if (!box.current || !bright) return
    box.current.scrollLeft = bright.offsetLeft - (box.current.clientWidth - bright.offsetWidth) / 2
  }, [])
  if (!best) return null
  const told = years.find((year) => year.year === picked) ?? best
  const value = (year: Year) =>
    year.msHeard > 0
      ? listened(year.msHeard)
      : year.plays > 0
        ? playsText(year.plays)
        : t('listening.figures.years.nothing')

  return (
    <section aria-labelledby="listening-years" className="flex flex-col gap-6">
      <div className="flex flex-wrap items-end justify-between gap-x-8 gap-y-4">
        <div className="flex flex-col gap-1.5">
          <h2 id="listening-years" className="type-display text-2xl font-bold text-text">
            {t(
              isThisYear(best.year)
                ? 'listening.figures.years.bestSoFar'
                : 'listening.figures.years.best',
              { year: best.year },
            )}
          </h2>
          <p className="max-w-prose text-base text-pretty text-text-2" aria-live="polite">
            {told.msHeard > 0
              ? t('listening.figures.years.text', { time: value(told), year: told.year })
              : t('listening.figures.years.unknown', { plays: value(told), year: told.year })}{' '}
            {t('listening.figures.years.pick')}
          </p>
        </div>
        {/* Always there: nothing moves, and no focus is lost, when a year is picked. */}
        <Button
          size="sm"
          variant={picked === null ? 'ghost' : 'secondary'}
          aria-pressed={picked === null}
          onClick={() => onPick(null)}
          className={cn(picked === null && 'bg-night-2 text-text')}
        >
          {t('listening.figures.allYears')}
        </Button>
      </div>
      {/* Padding and margin: room for the focus ring inside the scrolling box. */}
      <div ref={box} className="relative -m-1 overflow-x-auto p-1">
        <div
          role="group"
          aria-label={t('listening.figures.years.chart')}
          onKeyDown={roving.onKeyDown}
          className="flex"
        >
          {years.map((year, index) => {
            const bright = year.year === told.year
            return (
              <button
                key={year.year}
                type="button"
                {...roving.itemProps(index)}
                aria-label={`${year.year}: ${value(year)}`}
                data-bright={bright || undefined}
                aria-pressed={year.year === picked}
                aria-disabled={year.plays === 0 || undefined}
                onClick={() => year.plays > 0 && onPick(year.year === picked ? null : year.year)}
                className={cn(
                  'group flex min-w-6 flex-1 flex-col rounded-control text-sm',
                  year.plays > 0 ? 'cursor-pointer' : 'cursor-default',
                )}
              >
                <span className="flex h-52 w-full flex-col items-center justify-end gap-1.5 border-b border-line">
                  <span
                    className={cn(
                      'type-data font-semibold whitespace-nowrap text-text',
                      !bright &&
                        'opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100',
                    )}
                  >
                    {formatNumber(chartHours(year.msHeard))}
                  </span>
                  <span
                    className={cn(
                      'block w-[70%] max-w-9 rounded-t-[4px] transition-colors duration-(--dur-1)',
                      bright ? 'bg-data-4' : 'bg-data-2 group-hover:bg-data-3',
                    )}
                    style={{
                      height: `${(year.msHeard / best.msHeard) * 84}%`,
                      minHeight: year.msHeard > 0 ? 2 : 0,
                    }}
                  />
                </span>
                <span
                  className={cn(
                    'type-data w-full pt-2 text-center',
                    bright ? 'font-semibold text-text' : 'text-text-2',
                  )}
                >
                  <span className={cn(!crowded && 'sm:hidden')}>{String(year.year).slice(2)}</span>
                  {!crowded && <span className="hidden sm:inline">{year.year}</span>}
                </span>
              </button>
            )
          })}
        </div>
      </div>
      <table className="sr-only">
        <caption>{t('listening.figures.years.chart')}</caption>
        <thead>
          <tr>
            <th scope="col">{t('listening.figures.years.year')}</th>
            <th scope="col">{t('listening.figures.years.time')}</th>
            <th scope="col">{t('listening.figures.years.plays')}</th>
          </tr>
        </thead>
        <tbody>
          {years.map((year) => (
            <tr key={year.year}>
              <th scope="row">{year.year}</th>
              <td>{value(year)}</td>
              <td>{formatNumber(year.plays)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  )
}

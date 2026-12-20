import { useTranslation } from 'react-i18next'

import type { ListeningSummary } from '@/api/plays'
import { formatLongDate, formatTime } from '@/lib/format'
import { fullestDay, yearsAgo } from '@/lib/listening'

import { usePlaysText } from './parts'
import { useListened } from './useListened'

/** What played on today's date: the year with the most plays in words, the others as a list. */
export function OnThisDay({ days }: { days: ListeningSummary['onThisDay'] }) {
  const { t } = useTranslation('member')
  const playsText = usePlaysText()
  const listened = useListened()
  const told = fullestDay(days)
  if (!told) return null
  const others = days.filter((day) => day !== told)
  const song = {
    date: formatLongDate(told.firstPlayedAt),
    title: told.top.title,
    artist: told.top.artist,
  }
  return (
    <section
      aria-labelledby="listening-day"
      className="flex min-w-0 flex-col gap-6 rounded-panel bg-night-1 p-5 sm:p-6"
    >
      <div className="flex max-w-prose min-w-0 flex-col gap-3">
        <h2 id="listening-day" className="type-display text-2xl font-bold text-text">
          {t('listening.figures.day.title', {
            count: yearsAgo(told.year),
          })}
        </h2>
        <p className="type-display text-xl leading-snug font-semibold text-pretty break-words text-text">
          {told.top.plays > 1
            ? t('listening.figures.day.often', { ...song, count: told.top.plays })
            : told.plays > 1
              ? t('listening.figures.day.among', song)
              : t('listening.figures.day.once', song)}
        </p>
        <p className="text-base text-pretty text-text-2">
          {told.plays > 1
            ? t('listening.figures.day.whole', {
                heard:
                  told.msHeard >= 60_000
                    ? t('listening.figures.day.heard', {
                        plays: playsText(told.plays),
                        time: listened(told.msHeard),
                      })
                    : playsText(told.plays),
                from: formatTime(told.firstPlayedAt),
                to: formatTime(told.lastPlayedAt),
              })
            : t('listening.figures.day.at', { time: formatTime(told.firstPlayedAt) })}
        </p>
      </div>
      {others.length > 0 && (
        <div className="flex min-w-0 flex-col gap-3">
          <h3 id="listening-day-others" className="text-base font-semibold text-text-2">
            {t('listening.figures.day.others')}
          </h3>
          <ul
            aria-labelledby="listening-day-others"
            className="grid gap-x-8 sm:grid-cols-2 lg:grid-cols-3"
          >
            {others.map((day) => (
              <li
                key={day.year}
                className="flex min-w-0 gap-4 border-t border-line py-3 text-base text-text-2"
              >
                <span className="type-data font-semibold text-text">{day.year}</span>
                <span className="flex min-w-0 flex-col">
                  <span className="break-words">
                    {t('listening.figures.day.song', {
                      title: day.top.title,
                      artist: day.top.artist,
                    })}
                  </span>
                  <span className="type-data text-sm">
                    {t('listening.figures.day.all', { plays: playsText(day.plays) })}
                  </span>
                </span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  )
}

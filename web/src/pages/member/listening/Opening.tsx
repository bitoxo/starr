import { useTranslation } from 'react-i18next'

import type { ListeningSummary } from '@/api/plays'
import { formatLongDate, formatNumber } from '@/lib/format'

import { usePlaysText } from './parts'
import { useListened } from './useListened'

/** The page's heading once there is something to tell: how much, of what, since when. */
export function Opening({ summary }: { summary: ListeningSummary }) {
  const { t } = useTranslation('member')
  const listened = useListened()
  const playsText = usePlaysText()
  const days = Math.round(summary.msHeard / 86_400_000)
  const first = summary.firstPlay
  return (
    <header className="flex flex-col gap-4">
      <div className="flex flex-col gap-1.5">
        <p className="text-base font-semibold text-text-2">{t('listening.title')}</p>
        <h1 className="type-display text-3xl font-extrabold text-balance text-text sm:text-4xl">
          {summary.msHeard >= 60_000
            ? t('listening.figures.ofMusic', { time: listened(summary.msHeard) })
            : playsText(summary.plays)}
        </h1>
      </div>
      {first && (
        <p className="max-w-prose text-lg text-pretty break-words text-text-2">
          {t('listening.figures.what', {
            songs: t('listening.figures.songs', {
              count: summary.songs,
              number: formatNumber(summary.songs),
            }),
            artists: t('listening.figures.artists', {
              count: summary.artists,
              number: formatNumber(summary.artists),
            }),
            date: formatLongDate(first.playedAt),
          })}{' '}
          {days >= 2 && t('listening.figures.days', { days: formatNumber(days) })}{' '}
          {t('listening.figures.first', { title: first.title, artist: first.artist })}
        </p>
      )}
      <p className="max-w-prose text-sm text-pretty text-text-3">{t('listening.figures.rule')}</p>
    </header>
  )
}

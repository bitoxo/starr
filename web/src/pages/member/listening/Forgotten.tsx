import { useTranslation } from 'react-i18next'

import type { ListeningSummary } from '@/api/plays'
import { formatMonth } from '@/lib/format'

import { ArtistName, usePlaysText } from './parts'

/** Songs played often, but not in the last two years. */
export function Forgotten({ songs }: { songs: ListeningSummary['forgotten'] }) {
  const { t } = useTranslation('member')
  const playsText = usePlaysText()
  const [first] = songs
  if (!first) return null
  return (
    <section aria-labelledby="listening-forgotten" className="flex min-w-0 flex-col gap-5">
      <div className="flex flex-col gap-1.5">
        <h2 id="listening-forgotten" className="type-display text-2xl font-bold text-text">
          {t('listening.figures.forgotten.title')}
        </h2>
        <p className="max-w-prose text-base text-pretty break-words text-text-2">
          {t('listening.figures.forgotten.rule')}{' '}
          {t('listening.figures.forgotten.leads', {
            title: first.title,
            artist: first.artist,
            plays: playsText(first.plays),
          })}
        </p>
      </div>
      <ol className="grid gap-x-8 sm:grid-cols-2 lg:grid-cols-3">
        {songs.map((song, index) => (
          <li
            key={index}
            className="flex min-w-0 flex-col border-t border-line py-4 text-base text-text-2"
          >
            <span className="font-semibold break-words text-text">{song.title}</span>
            <ArtistName name={song.artist} mbid={song.artistMbid} className="break-words" />
            <span className="type-data pt-1 text-sm">
              {t('listening.figures.forgotten.last', {
                plays: playsText(song.plays),
                month: formatMonth(song.lastPlayedAt),
              })}
            </span>
          </li>
        ))}
      </ol>
    </section>
  )
}

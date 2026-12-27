import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Marker } from '@/components/Marker'
import { formatNumber } from '@/lib/format'
import type { Kind, Ranked } from '@/lib/listening'
import { cn } from '@/lib/utils'

import { ArtistName, usePlaysText } from './parts'

/** The songs, albums or artists played most in the period. */
export function MostPlayed({
  rankings,
  period,
}: {
  /** At least one. */
  rankings: { kind: Kind; entries: Ranked[] }[]
  period: string
}) {
  const { t } = useTranslation('member')
  const playsText = usePlaysText()
  const [wanted, setWanted] = useState<Kind>('songs')
  // Another year may have no ranking of that kind; the choice stays for the next one.
  const shown = rankings.find(({ kind }) => kind === wanted) ?? rankings[0]
  const first = shown?.entries[0]
  if (!shown || !first) return null
  const leads = { period, plays: playsText(first.plays) }
  return (
    <section
      aria-labelledby="listening-top"
      className="flex min-w-0 flex-col gap-5 rounded-panel bg-night-1 p-5 sm:p-6"
    >
      <div className="flex flex-col gap-1.5">
        <h2 id="listening-top" className="type-display text-2xl font-bold text-text">
          {t('listening.figures.top.title')}
        </h2>
        <p className="text-base text-pretty break-words text-text-2">
          {first.artist === undefined
            ? t('listening.figures.top.leadsArtist', { ...leads, artist: first.name })
            : t('listening.figures.top.leadsTitle', {
                ...leads,
                title: first.name,
                artist: first.artist,
              })}
        </p>
      </div>
      {rankings.length > 1 && (
        <div
          role="group"
          aria-label={t('listening.figures.top.kind')}
          data-marker-row
          className="isolate -mx-2 flex flex-wrap gap-1"
        >
          {rankings.map(({ kind }) => (
            <button
              key={kind}
              type="button"
              aria-pressed={kind === shown.kind}
              onClick={() => setWanted(kind)}
              className={cn(
                'relative flex h-8 cursor-pointer items-center rounded-full px-3.5 text-sm font-medium transition-colors hover:text-text max-lg:h-11',
                kind === shown.kind ? 'text-text' : 'text-text-2',
              )}
            >
              {kind === shown.kind && <Marker />}
              {t(`listening.figures.top.${kind}`)}
            </button>
          ))}
        </div>
      )}
      <ol className="flex flex-col gap-3.5">
        {shown.entries.map((entry, index) => (
          <li key={index} className="flex flex-col gap-1.5">
            <div className="flex items-baseline justify-between gap-4">
              {/* Long names wrap instead of being cut off. */}
              <p className="flex min-w-0 flex-wrap gap-x-1.5 text-base break-words text-text-2">
                {entry.artist === undefined ? (
                  <ArtistName
                    name={entry.name}
                    mbid={entry.artistMbid}
                    className="max-w-full font-semibold text-text"
                  />
                ) : (
                  <>
                    <span className="max-w-full font-semibold text-text">{entry.name}</span>{' '}
                    <ArtistName
                      name={entry.artist}
                      mbid={entry.artistMbid}
                      className="max-w-full"
                    />
                  </>
                )}
              </p>
              <p className="type-data shrink-0 text-base text-text">
                <span aria-hidden>{formatNumber(entry.plays)}</span>
                <span className="sr-only">{playsText(entry.plays)}</span>
              </p>
            </div>
            <span
              aria-hidden
              className={cn('h-1.5 rounded-r-[4px]', index === 0 ? 'bg-data-4' : 'bg-data-2')}
              style={{ width: `${(entry.plays / first.plays) * 100}%` }}
            />
          </li>
        ))}
      </ol>
    </section>
  )
}

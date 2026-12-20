import { useTranslation } from 'react-i18next'
import { z } from 'zod'

import { useApiErrorMessage } from '@/api/errors'
import { type ListeningSummary, type MyPlays, useTopPlays } from '@/api/plays'
import { QueryError } from '@/components/QueryError'
import { Skeleton } from '@/components/Skeleton'
import { artistsOverTime, comparableYears, forgotten, peakHour, rankings } from '@/lib/listening'
import { useUrlState } from '@/lib/urlState'
import { cn } from '@/lib/utils'

import { ArtistsOverTime } from './ArtistsOverTime'
import { Forgotten } from './Forgotten'
import { MissingHere } from './MissingHere'
import { MostPlayed } from './MostPlayed'
import { OnThisDay } from './OnThisDay'
import { WhenYouListen } from './WhenYouListen'
import { Years } from './Years'

/** `?year=`; 0 for all years. */
const YEAR = z.coerce.number().int()

/**
 * What the member's plays say: their years, for one of them or all what and when, and below that
 * what only all years together can tell.
 */
export function Figures({ plays, summary }: { plays: MyPlays; summary: ListeningSummary }) {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const [wanted, setWanted] = useUrlState('year', YEAR, 0)
  const years = comparableYears(summary)
  const year = years?.some((y) => y.year === wanted && y.plays > 0) ? wanted : null
  const top = useTopPlays(plays, year)
  const artists = artistsOverTime(summary)
  return (
    <>
      {years && <Years years={years} picked={year} onPick={(picked) => setWanted(picked ?? 0)} />}
      {top.data ? (
        <Period top={top.data} year={top.data.year} stale={top.isPlaceholderData} />
      ) : top.isError ? (
        <QueryError message={errorMessage(top.error)} onRetry={() => void top.refetch()} />
      ) : (
        <div aria-busy className="grid gap-6 lg:grid-cols-2">
          <span className="sr-only">{t('listening.figures.loading')}</span>
          <Skeleton className="h-120 w-full rounded-panel" />
          <Skeleton className="h-120 w-full rounded-panel" />
        </div>
      )}
      {artists && <ArtistsOverTime artists={artists} />}
      <Forgotten songs={forgotten(summary)} />
      <MissingHere albums={summary.missingAlbums} />
      <OnThisDay days={summary.onThisDay} />
    </>
  )
}

function Period({
  top,
  year,
  stale,
}: {
  top: NonNullable<ReturnType<typeof useTopPlays>['data']>
  year: number | null
  /** Another period is on its way. */
  stale: boolean
}) {
  const { t } = useTranslation('member')
  const ranked = rankings(top)
  const peak = peakHour(top)
  const period =
    year === null ? t('listening.figures.allYears') : t('listening.figures.onlyYear', { year })
  if (ranked.length === 0 && peak === null) {
    return year === null ? null : (
      <p className="text-base text-text-2">{t('listening.figures.tooFew', { year })}</p>
    )
  }
  return (
    <div
      aria-busy={stale}
      className={cn(
        'grid gap-6 transition-opacity duration-(--dur-2)',
        ranked.length > 0 && peak !== null && 'lg:grid-cols-2',
        stale && 'opacity-60',
      )}
    >
      {ranked.length > 0 && <MostPlayed rankings={ranked} period={period} />}
      {peak !== null && <WhenYouListen top={top} peak={peak} period={period} />}
    </div>
  )
}

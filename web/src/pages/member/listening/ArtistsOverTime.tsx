import { useTranslation } from 'react-i18next'

import type { ArtistsOverTime as Artists } from '@/lib/listening'
import { cn } from '@/lib/utils'

import { HeatMap } from './HeatMap'
import { useListened } from './useListened'

/** The artists heard longest, year by year. Always all years, whichever one is picked. */
export function ArtistsOverTime({ artists: { years, rows, first, last } }: { artists: Artists }) {
  const { t } = useTranslation('member')
  const listened = useListened()
  const value = (ms: number) => (ms > 0 ? listened(ms) : t('listening.figures.nothing'))
  const best = (artist: typeof first) => ({
    artist: artist.name,
    year: artist.bestYear,
    time: listened(artist.most),
  })
  const [from, to] = [best(first), best(last)]
  return (
    <section aria-labelledby="listening-artists" className="flex min-w-0 flex-col gap-5">
      <div className="flex flex-col gap-1.5">
        <h2
          id="listening-artists"
          className="type-display text-2xl font-bold text-balance break-words text-text"
        >
          {from.year === to.year
            ? t('listening.figures.artistYears.title')
            : t('listening.figures.artistYears.fromTo', { first: from.artist, last: to.artist })}
        </h2>
        <p className="max-w-prose text-base text-pretty break-words text-text-2">
          {from.year === to.year
            ? t('listening.figures.artistYears.oneYear', from)
            : t('listening.figures.artistYears.twoYears', {
                ...from,
                laterArtist: to.artist,
                laterYear: to.year,
                laterTime: to.time,
              })}
        </p>
      </div>
      {/* With few years the cells stay cells. */}
      <div className="flex flex-col gap-5" style={{ maxWidth: `${years.length * 7 + 11}rem` }}>
        <HeatMap
          label={t('listening.figures.artistYears.chart')}
          columns={years.map(String)}
          rows={rows.map((artist) => ({
            key: artist.name,
            head: (
              // Two lines at most, as high as a cell; the whole name on hover. No link: the grid is
              // one tab stop that moves with the arrow keys.
              <span
                title={artist.name}
                className="line-clamp-2 pr-2 leading-4 break-words text-text sm:text-base sm:leading-[1.0625rem]"
              >
                {artist.name}
              </span>
            ),
            ms: artist.ms,
          }))}
          most={Math.max(...rows.map((artist) => artist.most))}
          value={value}
          tip={(row, column) => ({
            title: t('listening.figures.artistYears.cell', {
              artist: rows[row]?.name,
              year: years[column],
            }),
            text: value(rows[row]?.ms[column] ?? 0),
          })}
          foot={years.map((year, index) => (
            <td key={year} className="type-data p-0 pt-1 text-center text-sm text-text-2">
              <span
                className={cn(
                  years.length <= 16 && 'sm:hidden',
                  // Every other one where two figures each would run into one another.
                  years.length > 13 && (years.length - index) % 2 === 0 && 'max-sm:invisible',
                )}
              >
                {String(year).slice(2)}
              </span>
              {years.length <= 16 && <span className="hidden sm:inline">{year}</span>}
            </td>
          ))}
          headClass="w-24 sm:w-44"
          cellClass="h-8.5"
        />
      </div>
    </section>
  )
}

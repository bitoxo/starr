import { useTranslation } from 'react-i18next'

import type { TitleRef } from '@/api/discover'
import type { Follow } from '@/api/follows'
import { Cover } from '@/components/Poster'
import { Skeleton } from '@/components/Skeleton'
import { Button } from '@/components/ui/button'
import { coverLift } from '@/lib/motion'
import { useRovingFocus } from '@/lib/roving'
import { cn } from '@/lib/utils'

const TILE = 'w-24 shrink-0 snap-start sm:w-28 lg:w-32'

/**
 * "Your artists": the followed artists as round pictures with their names under them (people are
 * round and named), in a horizontal row that is one tab stop (roving tabindex: arrows, Home and
 * End move, Enter opens). A tap or click opens the artist. Pictures come with the follows (one
 * rule on the server); without one the one fallback tile stands in.
 */
export function ArtistLane({
  label,
  artists,
  isPending,
  isError,
  refetch,
  onOpen,
}: {
  label: string
  artists: Follow[]
  isPending: boolean
  isError: boolean
  refetch: () => void
  onOpen: (ref: TitleRef) => void
}) {
  const { t } = useTranslation(['member', 'common'])
  const roving = useRovingFocus<HTMLButtonElement>(artists.length)
  const lift = coverLift('peer')

  if (isError) {
    return (
      <div className="flex flex-wrap items-center gap-3 rounded-card border border-dashed border-line px-5 py-8">
        <p className="text-base text-text-2">{t('discover.listError')}</p>
        <Button size="sm" onClick={refetch}>
          {t('common:actions.retry')}
        </Button>
      </div>
    )
  }
  return (
    <ul
      aria-label={label}
      aria-busy={isPending}
      onKeyDown={roving.onKeyDown}
      className="-mx-4 flex snap-x scroll-px-4 gap-4 overflow-x-auto px-4 pt-3 pb-4 [scrollbar-width:thin] sm:-mx-10 sm:scroll-px-10 sm:gap-5 sm:px-10"
    >
      {artists.map((artist, i) => (
        <li key={artist.id} className={cn('group relative', TILE)}>
          <button
            type="button"
            {...roving.itemProps(i)}
            onClick={(e) => {
              // Safari does not focus a clicked button; the artist view returns focus here.
              e.currentTarget.focus({ preventScroll: true })
              if (artist.titleId) onOpen({ kind: 'artist', id: artist.titleId })
            }}
            className="peer flex w-full cursor-pointer flex-col items-center gap-2.5 rounded-card text-center focus-visible:outline-none"
          >
            <span
              className={cn(
                'relative block w-full rounded-full ring-polaris ring-offset-2 ring-offset-night-0 group-has-[.peer:focus-visible]:ring-2',
                lift,
              )}
            >
              <Cover file={artist.poster} title={artist.title} sizes="128px" kind="artist" />
            </span>
            <span
              title={artist.title}
              className="line-clamp-2 w-full text-sm leading-snug font-medium text-text"
            >
              {artist.title}
            </span>
          </button>
        </li>
      ))}
      {isPending &&
        Array.from({ length: 6 }, (_, i) => (
          <li key={`placeholder-${i}`} aria-hidden className={cn('flex flex-col gap-2.5', TILE)}>
            <Skeleton className="aspect-square w-full rounded-full" />
            <Skeleton className="mx-auto h-4 w-3/4" />
          </li>
        ))}
    </ul>
  )
}

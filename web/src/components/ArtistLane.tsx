import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import type { TitleRef } from '@/api/discover'
import { Cover } from '@/components/Poster'
import { Skeleton } from '@/components/Skeleton'
import { StateChip } from '@/components/StateChip'
import { Button } from '@/components/ui/button'
import { coverLift } from '@/lib/motion'
import { useRovingFocus } from '@/lib/roving'
import type { StateView } from '@/lib/states'
import { cn } from '@/lib/utils'

const TILE = 'w-24 shrink-0 snap-start sm:w-28 lg:w-32'

/** An artist in a row. */
export interface LaneArtist {
  /** Unique in the row. */
  id: string | number
  /** What opens: the artist's id as their page takes it. */
  titleId?: string | null
  title: string
  poster?: string | null
  /** What the library or the member's requests hold of them. */
  state?: StateView | null
}

/**
 * Artists as round pictures with their names under them (people are round and named), in a
 * horizontal row that is one tab stop (roving tabindex: arrows, Home and End move, Enter opens).
 * A tap or click opens the artist. Pictures come from the server (one rule); without one the one
 * fallback tile stands in. `action` puts a control under each artist; Tab goes from the current
 * artist to theirs, then leaves the row.
 */
export function ArtistLane<A extends LaneArtist>({
  label,
  artists,
  isPending = false,
  isError = false,
  refetch,
  onOpen,
  action,
}: {
  label: string
  artists: A[]
  isPending?: boolean
  isError?: boolean
  refetch?: () => void
  onOpen: (ref: TitleRef) => void
  /** Gets the `tabIndex` that keeps the row's tab order. */
  action?: (artist: A, tabIndex: number) => ReactNode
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
        // Focus on the artist's action, too, makes them the row's current one.
        <li
          key={artist.id}
          onFocus={roving.itemProps(i).onFocus}
          className={cn('group relative flex flex-col', TILE)}
        >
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
              {artist.state && (
                // Dark backing so the tinted chip reads on any picture.
                <span className="absolute bottom-0 left-1/2 max-w-full -translate-x-1/2 overflow-hidden rounded-full bg-night-0/90">
                  <StateChip state={artist.state} className="text-xs" />
                </span>
              )}
            </span>
            <span
              title={artist.title}
              className="line-clamp-2 w-full text-sm leading-snug font-medium text-text"
            >
              {artist.title}
            </span>
          </button>
          {action && (
            // On one line across the row, however long the names are.
            <div className="mt-auto flex justify-center pt-2">
              {action(artist, i === roving.active ? 0 : -1)}
            </div>
          )}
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

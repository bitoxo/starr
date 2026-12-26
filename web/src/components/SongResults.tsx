import { CheckIcon, TriangleAlertIcon } from 'lucide-react'
import { useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { SongCard, TitleRef } from '@/api/discover'
import { Cover } from '@/components/Poster'
import { StateChip } from '@/components/StateChip'
import { Button } from '@/components/ui/button'
import { glideHeight } from '@/lib/motion'
import { cardState } from '@/lib/states'
import { cn } from '@/lib/utils'

/** Songs shown before "Show all": two rows, of two or (on narrow screens) one. */
const FIRST = 4
const FIRST_NARROW = 2

const LIST = 'grid grid-cols-1 gap-x-6 gap-y-1 lg:grid-cols-2'

/** The state of the song search as the search page needs it. */
export interface SongSearch {
  songs: SongCard[]
  isPending: boolean
  isError: boolean
  refetch: () => void
}

/**
 * "Songs" on the search page: a song is a way to the album it is on, so a row opens that album.
 * Loads, fails and retries on its own; the other results never wait for it, and its body keeps two
 * rows' height so that they do not move either. Without songs it says how to find one
 * (`emptyHint`) or shows nothing.
 */
export function SongResults({
  search,
  emptyHint,
  onOpen,
}: {
  search: SongSearch
  emptyHint: boolean
  onOpen: (ref: TitleRef) => void
}) {
  const { t } = useTranslation(['member', 'common'])
  const heading = useId()
  const title = useRef<HTMLHeadingElement>(null)
  const list = useId()
  const [all, setAll] = useState(false)
  const { songs, isPending, isError, refetch } = search
  if (!isPending && !isError && songs.length === 0 && !emptyHint) return null
  const shown = all ? songs : songs.slice(0, FIRST)
  return (
    <section aria-labelledby={heading} aria-busy={isPending} className="flex flex-col gap-4">
      <div className="flex min-h-8 items-center justify-between gap-4 max-lg:min-h-11">
        <h2
          ref={title}
          id={heading}
          tabIndex={-1}
          className="type-display text-xl font-bold text-text focus-visible:outline-none"
        >
          {t('search.groups.song')}
        </h2>
        {songs.length > FIRST_NARROW && (
          <Button
            variant="secondary"
            size="sm"
            className={cn('max-lg:h-11', songs.length <= FIRST && 'lg:hidden')}
            aria-expanded={all}
            aria-controls={list}
            onClick={() => glideHeight(document.getElementById(list), () => setAll(!all))}
          >
            {all ? t('search.songs.fewer') : t('search.songs.all', { count: songs.length })}
          </Button>
        )}
      </div>
      <div className="min-h-37">
        {isPending ? (
          <SongsSkeleton />
        ) : isError ? (
          <div role="status" className="flex flex-wrap items-center gap-3">
            <p className="flex items-start gap-2 text-sm text-text-2">
              <TriangleAlertIcon aria-hidden className="mt-0.5 size-4 shrink-0 text-warn" />
              {t('search.songs.error')}
            </p>
            <Button
              size="sm"
              onClick={() => {
                // The button goes away with the error: focus stays in the section.
                title.current?.focus({ preventScroll: true })
                refetch()
              }}
            >
              {t('common:actions.retry')}
            </Button>
          </div>
        ) : songs.length === 0 ? (
          <p className="text-sm text-text-2">{t('search.songs.empty')}</p>
        ) : (
          <ul id={list} className={LIST}>
            {shown.map((song, i) => (
              // Two songs can share title, artist and album (a reissue's two takes).
              <li
                key={`${song.album.id}-${i}`}
                className={cn(!all && i >= FIRST_NARROW && 'max-lg:hidden')}
              >
                <SongRow song={song} onOpen={onOpen} />
              </li>
            ))}
          </ul>
        )}
      </div>
    </section>
  )
}

function SongRow({ song, onOpen }: { song: SongCard; onOpen: (ref: TitleRef) => void }) {
  const { t } = useTranslation('member')
  const { album } = song
  const state = cardState(album)
  return (
    <button
      type="button"
      onClick={(e) => {
        // Safari does not focus a clicked button; the detail view returns focus here.
        e.currentTarget.focus({ preventScroll: true })
        onOpen({ kind: album.kind, id: album.id })
      }}
      className="-mx-2 flex w-[calc(100%+1rem)] cursor-pointer items-center gap-3 rounded-card p-2 text-left transition-colors duration-(--dur-1) hover:bg-night-1"
    >
      <span className="w-14 shrink-0">
        <Cover file={album.poster} title={album.title} sizes="56px" kind="album" />
      </span>
      <span className="flex min-w-0 flex-1 flex-col">
        <span title={song.title} className="truncate text-sm font-medium text-text">
          {song.title}
        </span>
        <span title={song.artist} className="truncate text-xs text-text-2">
          {song.artist}
        </span>
        <span title={album.title} className="truncate text-xs text-text-3">
          {t('search.songs.on', { album: album.title })}
        </span>
        {song.availableOn && (
          <span className="flex items-center gap-1 text-xs text-text-2">
            <CheckIcon aria-hidden className="size-3.5 shrink-0 text-ok" />
            <span title={song.availableOn} className="truncate">
              {t('search.songs.availableOn', { album: song.availableOn })}
            </span>
          </span>
        )}
      </span>
      {state && <StateChip state={state} className="shrink-0" />}
    </button>
  )
}

/** The first rows' shape, so the results below do not move when the songs arrive. */
function SongsSkeleton() {
  const { t } = useTranslation('common')
  return (
    <div>
      <p role="status" className="sr-only">
        {t('status.loading')}
      </p>
      <ul aria-hidden className={LIST}>
        {Array.from({ length: FIRST }, (_, i) => (
          <li
            key={i}
            className={cn('flex items-center gap-3 py-2', i >= FIRST_NARROW && 'max-lg:hidden')}
          >
            <div className="size-14 shrink-0 rounded-card bg-night-1 motion-safe:animate-pulse" />
            <div className="flex flex-1 flex-col gap-2">
              <div className="h-3.5 w-1/2 rounded-control bg-night-1 motion-safe:animate-pulse" />
              <div className="h-3 w-1/3 rounded-control bg-night-1 motion-safe:animate-pulse" />
            </div>
          </li>
        ))}
      </ul>
    </div>
  )
}

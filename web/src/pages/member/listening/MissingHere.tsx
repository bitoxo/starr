import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'

import { useAlbum, useDiscoverCategories, useFindAlbum } from '@/api/discover'
import type { ListeningSummary } from '@/api/plays'
import { StateChip } from '@/components/StateChip'
import { Button } from '@/components/ui/button'
import { albumQuery } from '@/lib/findAlbum'
import { formatMonth, formatNumber } from '@/lib/format'
import { cardState } from '@/lib/states'
import { useTitleSheet } from '@/lib/useTitleSheet'

import { usePlaysText } from './parts'

type MissingAlbum = ListeningSummary['missingAlbums'][number]

/**
 * Albums played often that the library does not have, each with a way to its page, where it can be
 * requested. Starr looks for that page only on the member's click: until then nobody outside is
 * asked about what they listen to, so there are no covers either.
 */
export function MissingHere({ albums }: { albums: MissingAlbum[] }) {
  const { t } = useTranslation('member')
  const playsText = usePlaysText()
  // Nothing to find albums with while music is not ready.
  const canSearch = useDiscoverCategories().data?.some(
    (c) => c.category === 'music' && c.discoverReady,
  )
  const { open, looking, found } = useOpenAlbum()
  const [first] = albums
  if (!first) return null
  return (
    <section aria-labelledby="listening-missing" className="flex min-w-0 flex-col gap-5">
      <div className="flex flex-col gap-1.5">
        <h2 id="listening-missing" className="type-display text-2xl font-bold text-text">
          {t('listening.figures.missing.title')}
        </h2>
        <p className="max-w-prose text-base text-pretty break-words text-text-2">
          {t('listening.figures.missing.rule')}{' '}
          {t('listening.figures.missing.leads', {
            title: first.title,
            artist: first.artist,
            plays: playsText(first.plays),
            days: formatNumber(first.days),
          })}
        </p>
      </div>
      <ol className="grid gap-x-8 sm:grid-cols-2 lg:grid-cols-3">
        {albums.map((album) => {
          const key = keyOf(album)
          return (
            <li
              key={key}
              className="flex min-w-0 flex-col items-start justify-between gap-3 border-t border-line py-4 text-base text-text-2"
            >
              <div className="flex w-full min-w-0 flex-col">
                <span className="font-semibold break-words text-text">{album.title}</span>
                <span className="break-words">{album.artist}</span>
                <span className="type-data pt-1 text-sm">
                  {t('listening.figures.missing.heard', {
                    plays: playsText(album.plays),
                    month: formatMonth(album.lastPlayedAt),
                  })}
                </span>
              </div>
              {canSearch && (
                <div className="flex flex-wrap items-center gap-3">
                  <Button
                    size="sm"
                    aria-disabled={looking === key || undefined}
                    aria-label={
                      looking === key
                        ? undefined
                        : t('listening.figures.missing.openLabel', {
                            title: album.title,
                            artist: album.artist,
                          })
                    }
                    className="aria-disabled:cursor-default aria-disabled:opacity-50"
                    onClick={(e) => {
                      // Safari does not focus a clicked button; the album's page returns focus here.
                      e.currentTarget.focus({ preventScroll: true })
                      void open(album)
                    }}
                  >
                    {looking === key
                      ? t('listening.figures.missing.looking')
                      : t('listening.figures.missing.open')}
                  </Button>
                  {found[key] && <AlbumState id={found[key]} />}
                </div>
              )}
            </li>
          )
        })}
      </ol>
      <p role="status" className="sr-only">
        {looking !== null && t('listening.figures.missing.looking')}
      </p>
    </section>
  )
}

const keyOf = (album: MissingAlbum) => `${album.artist}\n${album.title}`

/** What became of an album that was opened here: requested, for instance. */
function AlbumState({ id }: { id: string }) {
  const album = useAlbum(id, { staleTime: Infinity }).data
  const state = album && cardState(album)
  return state ? <StateChip state={state} /> : null
}

/** Opens an album's page over this one, or the search for it when it is not clear which it is. */
function useOpenAlbum() {
  const find = useFindAlbum()
  const sheet = useTitleSheet()
  // The address can change while a search runs (a picked year): what opens then adds to that.
  const sheetNow = useRef(sheet)
  useEffect(() => {
    sheetNow.current = sheet
  })
  const navigate = useNavigate()
  const [looking, setLooking] = useState<string | null>(null)
  const [found, setFound] = useState<Record<string, string>>({})
  // The album clicked last; none once the member left the page. Only that one opens.
  const wanted = useRef<string | null>(null)
  useEffect(
    () => () => {
      wanted.current = null
    },
    [],
  )
  const open = async (album: MissingAlbum) => {
    const key = keyOf(album)
    if (wanted.current === key) return
    const known = found[key]
    if (known) {
      wanted.current = null
      setLooking(null)
      sheet.open({ kind: 'album', id: known })
      return
    }
    wanted.current = key
    setLooking(key)
    // A search that failed says so on its own page, with a way to try again.
    const id = await find(album).catch(() => null)
    if (wanted.current !== key) return
    wanted.current = null
    setLooking(null)
    if (id) {
      setFound((before) => ({ ...before, [key]: id }))
      sheetNow.current.open({ kind: 'album', id })
    } else {
      void navigate(`/search?${new URLSearchParams({ q: albumQuery(album), category: 'music' })}`)
    }
  }
  return { open, looking, found }
}

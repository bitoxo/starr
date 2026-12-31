import { useTranslation } from 'react-i18next'

import type { WishlistAlbum } from '@/api/requests'
import { formatDateTime, formatReleaseDay, formatRelative } from '@/lib/format'

/** How it is known that an album is there, or why the music server may not show it. */
export function ListedNotes({ album }: { album: WishlistAlbum }) {
  const { t } = useTranslation(['admin', 'member'])
  const { matched, marked, notRecognised, deliveredAt, scannedAt, released, releaseDate } = album
  const details = [
    matched?.year,
    matched?.tracks != null && t('member:music.tracks', { count: matched.tracks }),
  ].filter(Boolean)
  return (
    <div className="flex flex-col gap-1 text-sm break-words text-text-2 empty:hidden">
      {!marked && !released && releaseDate && (
        <p>
          {t('albums.out', { date: formatReleaseDay(releaseDate, album.releaseDatePrecision) })}
        </p>
      )}
      {notRecognised && deliveredAt && (
        <p className="text-warn">
          {t(scannedAt ? 'albums.notShown' : 'albums.notRecognised', {
            when: formatRelative(deliveredAt),
          })}
        </p>
      )}
      {matched && (
        <p>
          {t('albums.matched.as', {
            title: matched.title,
            service: matched.service ?? t('albums.matched.removedServer'),
            details: details.join(', '),
            context: details.length > 0 ? undefined : 'bare',
          })}
        </p>
      )}
      {marked && !matched?.automatic && (
        <p>{t('albums.markedBy', { name: marked.by, when: formatDateTime(marked.at) })}</p>
      )}
    </div>
  )
}

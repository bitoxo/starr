import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import type { WishlistAlbum } from '@/api/requests'
import { inboxLink } from '@/lib/attention'
import { formatDateTime, formatReleaseDay } from '@/lib/format'

/**
 * How it is known that an album is there, or why the music server may not show it. `wanted`: by
 * this request, which then leads to a question about it.
 */
export function ListedNotes({ album, wanted }: { album: WishlistAlbum; wanted: boolean }) {
  const { t } = useTranslation(['admin', 'member'])
  const {
    matched,
    marked,
    matchAsked,
    notRecognised,
    deliveredAt,
    scannedAt,
    released,
    releaseDate,
  } = album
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
      {wanted && matchAsked && (
        <p className="text-warn">
          {t(`albums.matchAsked.${matchAsked}`)}{' '}
          <Link
            to={inboxLink('albums-matched')}
            className="font-semibold text-text underline underline-offset-4"
          >
            {t('albums.matchAsked.open')}
          </Link>
        </p>
      )}
      {/* An album on the server that may be it says more than what to check. */}
      {notRecognised && !matchAsked && deliveredAt && (
        <p className="text-warn">
          {t(scannedAt ? 'albums.notShown' : 'albums.notRecognised', {
            when: formatDateTime(deliveredAt),
          })}
        </p>
      )}
      {matched && matchAsked !== 'vanished' && (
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

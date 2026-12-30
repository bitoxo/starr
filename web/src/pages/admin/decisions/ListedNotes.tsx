import { useTranslation } from 'react-i18next'

import type { WishlistAlbum } from '@/api/requests'
import { formatDateTime, formatRelative } from '@/lib/format'

/** How it is known that an album is there, or why the music server may not show it. */
export function ListedNotes({ album }: { album: WishlistAlbum }) {
  const { t } = useTranslation(['admin', 'member'])
  const { matched, marked, notRecognised, deliveredAt, scannedAt } = album
  const details = [
    matched?.year,
    matched?.tracks != null && t('member:music.tracks', { count: matched.tracks }),
  ].filter(Boolean)
  return (
    <div className="flex flex-col gap-1 text-sm break-words text-text-2 empty:hidden">
      {notRecognised && deliveredAt && (
        <p className="text-warn">
          {t(scannedAt ? 'wishlist.notShown' : 'wishlist.notRecognised', {
            when: formatRelative(deliveredAt),
          })}
        </p>
      )}
      {matched && (
        <p>
          {t('wishlist.matched.as', {
            title: matched.title,
            service: matched.service ?? t('wishlist.matched.removedServer'),
            details: details.join(', '),
            context: details.length > 0 ? undefined : 'bare',
          })}
        </p>
      )}
      {marked && !matched?.automatic && (
        <p>{t('wishlist.markedBy', { name: marked.by, when: formatDateTime(marked.at) })}</p>
      )}
    </div>
  )
}

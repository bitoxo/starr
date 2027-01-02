import { useTranslation } from 'react-i18next'

import type { WishlistAlbum } from '@/api/requests'
import { formatDateTime } from '@/lib/format'

/** How it is known that an album is there: Starr's own match, or an admin's word. */
export function ListedNotes({ album: { matched, marked, matchAsked } }: { album: WishlistAlbum }) {
  const { t } = useTranslation(['admin', 'member'])
  const details = [
    matched?.year,
    matched?.tracks != null && t('member:music.tracks', { count: matched.tracks }),
  ].filter(Boolean)
  return (
    <div className="flex max-w-prose flex-col gap-1 text-sm break-words text-text-2 empty:hidden">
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

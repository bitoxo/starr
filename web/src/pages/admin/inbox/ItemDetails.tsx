import { type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import type { AttentionItem } from '@/api/attention'
import { JourneyCard } from '@/components/StatusJourney'
import { Button } from '@/components/ui/button'
import { formatDateTime } from '@/lib/format'
import { albumTitles, onlyAlbum, useJourneyTitle } from '@/lib/journey'

import { AdminDocsLink } from '../AdminDocsLink'
import { AlbumRest } from './albums'
import { ConflictChoice, hasChoice, hasMore, ItemMore } from './InboxItem'
import { itemTopic } from './items'
import { InboxEntry } from './useActionError'

/** Whether there is more to an entry than its row says. */
export const hasDetails = (item: AttentionItem) =>
  item.albumQuestion != null ||
  item.albumNote != null ||
  (item.request != null && !item.request.redacted) ||
  hasMore(item) ||
  hasChoice(item) ||
  itemTopic(item) !== null

/** What opens under the arrow of a row: what few need, and the ways on. */
export function ItemDetails({
  item,
  looks,
  dated = false,
  onResolved,
}: {
  item: AttentionItem
  looks: boolean
  /** The row does not say since when. */
  dated?: boolean
  onResolved: () => void
}): ReactNode {
  const { t } = useTranslation('admin')
  const journeyTitle = useJourneyTitle()
  const { request, albumNote, albumQuestion } = item
  const topic = itemTopic(item)
  return (
    <div className="flex flex-col items-start gap-3 pt-3 text-sm text-text-2">
      {hasChoice(item) && (
        <InboxEntry value={{ id: item.id, onGone: onResolved }}>
          <ConflictChoice item={item} onResolved={onResolved} />
        </InboxEntry>
      )}
      <ItemMore item={item} />
      {dated && item.since && (
        <p className="text-text-3">{t('inbox.since', { when: formatDateTime(item.since) })}</p>
      )}
      {albumQuestion && (
        <InboxEntry value={{ id: item.id, onGone: onResolved }}>
          <AlbumRest question={albumQuestion} looks={looks} onResolved={onResolved} />
        </InboxEntry>
      )}
      {request && !request.redacted && (
        <>
          <p>
            {t('inbox.who.requested')}: {formatDateTime(request.createdAt)}
          </p>
          <div className="w-full rounded-card border border-line bg-night-0 p-4">
            <JourneyCard
              title={journeyTitle(
                request.title,
                request.kind,
                null,
                onlyAlbum(request.items)?.title,
              )}
              units={request.items}
              albums={albumTitles(request.items)}
              listen={request.kind === 'podcast'}
              admin
            />
          </div>
        </>
      )}
      {albumNote && (
        <Button asChild size="sm" variant="ghost" className="-ml-3">
          <Link to={`/admin/album-notes?open=${albumNote.id}`}>{t('inbox.missing.open')}</Link>
        </Button>
      )}
      {topic && <AdminDocsLink topic={topic} />}
    </div>
  )
}

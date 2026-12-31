import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import type { RequestEvent, RequestState } from '@/api/requests'
import type { AlbumCorrection } from '@/api/sorting'
import { type AlbumStory, type HistoryEntry, requestHistory } from '@/lib/albumStory'
import { formatDateTime } from '@/lib/format'
import { eventActor, eventDetail, isWishlist } from '@/lib/requestEvents'
import { requestState, stateLabel } from '@/lib/states'

import { useDecisionText } from './text'

/**
 * Everything that happened to a request, in order of time: its states, what the services brought,
 * what the sorter decided and what an admin said. What was taken back stays, struck through and
 * said in words.
 */
export function RequestHistory({
  events,
  stories,
  titles,
  wishlist,
}: {
  events: RequestEvent[]
  stories: AlbumStory[]
  /** Album titles by acquisition, where there are several. */
  titles?: ReadonlyMap<number, string>
  wishlist: boolean
}) {
  return (
    <ol className="flex flex-col gap-3 border-l border-line pl-4">
      {requestHistory(events, stories).map((entry, index) => (
        <li key={index} className="relative flex flex-col gap-0.5 text-sm break-words">
          <span
            aria-hidden
            className="absolute top-1.5 -left-[1.3rem] size-2 rounded-full bg-text-3"
          />
          <Entry
            entry={entry}
            wishlist={wishlist}
            title={entry.acquisitionId == null ? undefined : titles?.get(entry.acquisitionId)}
          />
        </li>
      ))}
    </ol>
  )
}

function Entry({
  entry,
  title,
  wishlist,
}: {
  entry: HistoryEntry
  title?: string
  wishlist: boolean
}) {
  const { t } = useTranslation('admin')
  const text = useDecisionText()
  switch (entry.type) {
    case 'event':
      return <Event event={entry.event} wishlist={wishlist} />
    case 'brought': {
      const { service, delivered } = entry.delivery
      const count = delivered?.count ?? 0
      return (
        <Line at={entry.at} title={title}>
          {service
            ? t('decisions.history.brought', { service, count })
            : t('decisions.history.own', { count })}
        </Line>
      )
    }
    case 'decided':
      return (
        <Line at={entry.at} title={title} takenBack={entry.takenBack}>
          {text.decided(entry.decided)}
        </Line>
      )
    case 'said': {
      const { correction, takenBack } = entry
      const { state } = correction
      return (
        <>
          <Line at={entry.at} title={title} takenBack={takenBack}>
            {text.said(correction)}
          </Line>
          {correction.kept.count > 0 && (
            <span className="text-text-2">{text.kept(correction)}</span>
          )}
          {state === 'refused' && <span className="text-text-2">{text.refused(correction)}</span>}
          {state === 'ended' && <span className="text-text-2">{t('decisions.history.ended')}</span>}
          {/* The search for better files goes on for weeks. */}
          {state === 'open' && correction.kind !== 'poor' && (
            <span className="text-text-2">{t('decisions.history.open')}</span>
          )}
        </>
      )
    }
  }
}

function Line({
  at,
  title,
  takenBack,
  children,
}: {
  at: string
  title?: string
  takenBack?: AlbumCorrection
  children: ReactNode
}) {
  const { t } = useTranslation('admin')
  return (
    <>
      {takenBack ? <del className="text-text-3">{children}</del> : <span>{children}</span>}
      <span className="type-data text-xs text-text-3">
        {[formatDateTime(at), title].filter(Boolean).join(' · ')}
      </span>
      {takenBack && (
        <span className="text-text-2">
          {t('decisions.history.takenBack', {
            by: takenBack.by,
            when: formatDateTime(takenBack.at),
          })}
        </span>
      )}
    </>
  )
}

function Event({ event, wishlist }: { event: RequestEvent; wishlist: boolean }) {
  const { t } = useTranslation('admin')
  // The history names the server's states; an album on the wishlist was never searched for.
  const past = (state: RequestState) => stateLabel(requestState(state, null, null, { wishlist }))
  const { fromState: from, toState: to } = event
  const actor = eventActor(event)
  const detail = eventDetail(event).map((part) => {
    if (!('line' in part)) return part.text
    const { count, ...values } = part.values
    const place = (name: string | undefined) =>
      isWishlist(name) ? t('requests.event.wishlist') : name
    return t(`requests.event.${part.line}`, {
      ...values,
      from: place(values.from),
      to: place(values.to),
      count: Number(count ?? 0),
    })
  })
  return (
    <>
      <span className="text-text">
        {from && from === to
          ? // Nothing changed for the member; the detail says what happened.
            past(to)
          : from
            ? t('requests.detail.transition', { from: past(from), to: past(to) })
            : t('requests.detail.created', { state: past(to) })}
      </span>
      <span className="type-data text-xs text-text-3">
        {formatDateTime(event.at)} · {t(`requests.trigger.${event.trigger}`)}
        {actor && ` · ${actor}`}
      </span>
      {detail.map((line) => (
        <span key={line} className="text-text-2">
          {line}
        </span>
      ))}
    </>
  )
}

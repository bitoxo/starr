import { ExternalLinkIcon } from 'lucide-react'
import { type ReactNode, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useAcquisitionServices } from '@/api/acquisitionServices'
import { useDropAttentionItems } from '@/api/attention'
import { useApiErrorMessage } from '@/api/errors'
import {
  type AdminRequestItem,
  useMarkArrived,
  useUnmarkArrived,
  type WishlistAlbum,
  type WishlistReport,
} from '@/api/requests'
import type { AlbumQuestion } from '@/api/sorting'
import { ActionButton } from '@/components/ActionButton'
import { RequestStateChip } from '@/components/RequestStatus'
import { Button } from '@/components/ui/button'
import { type AlbumStory, choices, hasChoice, isLookedFor, isWanted } from '@/lib/albumStory'
import { formatDateTime, formatDay, formatRelative } from '@/lib/format'

import { MarkArrivedDialog } from '../MarkArrivedDialog'
import { OwnFilesDialog } from './AnswerDialog'
import { AskedAnswers } from './AskedAlbum'
import { type CorrectableAlbum, CorrectAlbumDialog } from './CorrectAlbumDialog'
import { ListedNotes } from './ListedNotes'
import { PutBackDialog } from './PutBackDialog'
import { useDecisionText } from './text'
import { WhatHappened } from './WhatHappened'

/**
 * One album of a request that comes from the admin's own services: what happened to its files, and
 * everything an admin can do about it.
 */
export function AlbumDecisions({
  acquisitionId,
  album,
  item,
  listed,
  report,
  question,
  story,
  failure,
}: {
  acquisitionId: number
  album: { id: string; title: string }
  item: AdminRequestItem
  /** The album while it is open; absent once it has arrived by itself. */
  listed?: WishlistAlbum
  /** What a service or the sorter said last. */
  report?: WishlistReport
  /** What the sorter asks, also about an album that is there. */
  question?: AlbumQuestion | null
  story: AlbumStory
  /** Why it could not be handed over. */
  failure?: ReactNode
}) {
  const { t } = useTranslation(['admin', 'common'])
  const services = useAcquisitionServices()
  const sorter = services.data?.find((s) => s.role === 'sorter')
  const [layer, setLayer] = useState<'correct' | 'putBack' | 'arrived' | 'own' | null>(null)
  // What the admin saw on opening: a word is on those files, never on newer ones.
  const [seen, setSeen] = useState<CorrectableAlbum | null>(null)
  const drop = useDropAttentionItems()
  const { title } = album
  // An ended request says nothing of what others still wait for.
  const wanted = isWanted(item)
  const can = choices(
    story,
    item,
    { report, deliveredAt: listed?.deliveredAt },
    services.data && sorter !== undefined,
  )
  const correctable = { acquisitionId, title, run: story.files?.run, choices: can }
  const changed =
    seen !== null && (seen.run !== correctable.run || seen.choices.wrong !== can.wrong)
  const open = (next: 'correct' | 'putBack') => {
    setSeen(correctable)
    setLayer(next)
  }
  const close = () => setLayer(null)
  // "Mark arrived" would end a word that is still to be done, without saying so.
  const pending = story.headline?.type === 'pending'
  // A fault of the set-up is no question; then the files can still be sent back.
  const asked =
    story.headline?.type === 'question' && question && question.code !== 'no_files'
      ? question
      : undefined

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h4 className="min-w-0 font-medium break-words text-text">{title}</h4>
        <RequestStateChip
          units={[item]}
          state={item.state}
          stage={item.stage}
          arrivingIn={item.arrivingIn}
          admin
        />
      </div>

      {failure}
      <WhatHappened
        title={title}
        story={story}
        report={report}
        asked={asked}
        sorter={sorter}
        searched={isLookedFor(item, report)}
      />
      <Searching
        id={acquisitionId}
        story={story}
        canStop={item.state === 'available' && !pending}
      />
      <NextTry item={item} report={listed?.report} />
      {listed && wanted && <ServiceSaid album={listed} item={item} />}
      {listed && <ListedNotes album={listed} wanted={wanted} />}
      {can.wait === 'atWork' && story.headline && !asked && (
        <p className="text-sm text-text-2">{t('decisions.pending.atWork')}</p>
      )}

      <div className="flex flex-wrap items-center gap-2">
        {asked && (
          <AskedAnswers
            question={asked}
            main="secondary"
            onAnswered={() => drop([`album-question:${acquisitionId}`])}
          />
        )}
        {!asked && hasChoice(can) && (
          <Button
            size="sm"
            aria-label={t('decisions.correct.openLabel', { title })}
            onClick={() => open('correct')}
          >
            {t('decisions.correct.open')}
          </Button>
        )}
        {can.putBack && (
          <span className="flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              aria-label={t('decisions.putBack.label', { title })}
              onClick={() => open('putBack')}
            >
              {t('decisions.putBack.action')}
            </Button>
            <span className="text-sm text-text-2">
              {t('decisions.putBack.until', { day: formatDay(can.putBack.until) })}
            </span>
          </span>
        )}
        {/* Asked, the answers have it where files of the admin can help. */}
        {listed && wanted && !listed.marked && sorter && !asked && !pending && (
          <Button
            size="sm"
            aria-label={t('decisions.asked.label', {
              answer: t('decisions.asked.own.action'),
              title,
            })}
            onClick={() => setLayer('own')}
          >
            {t('decisions.asked.own.action')}
          </Button>
        )}
        {listed && wanted && !listed.marked && !pending && (
          <Button
            size="sm"
            aria-label={t('albums.arrived.label', { title })}
            onClick={() => setLayer('arrived')}
          >
            {t('albums.arrived.action')}
          </Button>
        )}
        {listed?.marked && !pending && <TakeBack album={listed} />}
        <Button asChild size="sm" variant="ghost" className="-ml-1">
          <a
            href={`https://musicbrainz.org/release-group/${album.id}`}
            target="_blank"
            rel="noreferrer"
            aria-label={t('albums.musicbrainzLabel', { title })}
          >
            {t('albums.musicbrainz')}
            <ExternalLinkIcon aria-hidden />
          </a>
        </Button>
      </div>

      {seen && (
        <>
          <CorrectAlbumDialog
            album={seen}
            changed={changed}
            open={layer === 'correct'}
            onClose={close}
          />
          <PutBackDialog
            album={seen}
            changed={changed}
            open={layer === 'putBack'}
            onClose={close}
          />
        </>
      )}
      <OwnFilesDialog
        acquisitionId={acquisitionId}
        title={title}
        open={layer === 'own'}
        onClose={close}
      />
      <MarkArrivedDialog album={layer === 'arrived' ? (listed ?? null) : null} onClose={close} />
    </div>
  )
}

/** Better files are looked for, until they come or an admin has enough. */
function Searching({
  id,
  story,
  canStop,
}: {
  id: number
  story: AlbumStory
  /** For an album that is not there, it is "Mark arrived", which tells the members. */
  canStop: boolean
}) {
  const { t } = useTranslation('admin')
  const text = useDecisionText()
  const errorMessage = useApiErrorMessage()
  const stop = useMarkArrived()
  if (!story.searching) return null
  return (
    <div className="flex flex-col items-start gap-1">
      <p className="text-sm text-text-2">{text.searching(story.searching)}</p>
      {canStop && (
        <ActionButton
          size="sm"
          variant="ghost"
          busy={stop.isPending}
          className="-ml-3"
          onClick={() =>
            stop.mutate(id, {
              onSuccess: () => toast(t('decisions.searching.stopped')),
              onError: (e) => toast.error(errorMessage(e)),
            })
          }
        >
          {t('decisions.searching.stop')}
        </ActionButton>
      )}
    </div>
  )
}

const MISSED = ['not_found', 'unavailable']
const BY_A_SERVICE = [
  ...MISSED,
  'accepted',
  'searching',
  'downloading',
  'importing',
  'delivered',
  'failed',
]

/**
 * What a service brings, where the journey says something else, as of an album that is partly
 * there. What the sorter says is above, and when they look again in `NextTry`.
 */
function ServiceSaid({
  album: { report, marked },
  item: { journey, whereabouts },
}: {
  album: WishlistAlbum
  item: AdminRequestItem
}) {
  const { t } = useTranslation()
  if (!report || marked || !BY_A_SERVICE.includes(report.status)) return null
  if (journey.steps.some((s) => s.reported)) return null
  const library = journey.library ?? t('downloadStage.someLibrary')
  return (
    <div className="flex flex-col gap-1 text-sm break-words text-text-2">
      {!(MISSED.includes(report.status) && whereabouts?.nextTryAt) && (
        <p>{t(`journey.reported.${report.status}`, { library })}</p>
      )}
      {report.message && <p>{report.message}</p>}
      <time dateTime={report.at} className="text-text-3">
        {t('journey.reported.at', { when: formatDateTime(report.at) })}
      </time>
    </div>
  )
}

const isAhead = (iso: string) => new Date(iso).getTime() > Date.now()

/** Nobody had it, or not the rest of it: when they look again. */
function NextTry({
  item: { whereabouts },
  report,
}: {
  item: AdminRequestItem
  report?: WishlistReport | null
}) {
  const { t } = useTranslation('admin')
  const { station, nextTryAt } = whereabouts ?? {}
  const said = station === 'partly_there' ? report?.status : station
  if ((said !== 'not_found' && said !== 'unavailable') || !nextTryAt) return null
  return (
    <p className="text-sm text-text-2">
      {t(`decisions.nextTry.${said}`, {
        when: isAhead(nextTryAt) ? formatRelative(nextTryAt) : t('decisions.nextTry.soon'),
      })}
    </p>
  )
}

/** Take back that an album is there: Starr's own match, or an admin's word. */
function TakeBack({ album }: { album: WishlistAlbum }) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const unmark = useUnmarkArrived()
  const { title } = album
  const matched = album.matched?.automatic
  // The button is gone before all requests are read again, and a callback of `mutate` with it.
  const takeBack = async () => {
    try {
      await unmark.mutateAsync(album.id)
      toast(t(album.requests.length > 0 ? 'albums.takenBack' : 'albums.takenBackGone', { title }))
    } catch (error) {
      toast.error(errorMessage(error))
    }
  }
  return (
    <ActionButton
      size="sm"
      busy={unmark.isPending}
      aria-label={t(matched ? 'albums.matched.undoLabel' : 'albums.takeBackLabel', { title })}
      onClick={() => void takeBack()}
    >
      {t(matched ? 'albums.matched.undo' : 'albums.takeBack')}
    </ActionButton>
  )
}

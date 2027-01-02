import type { TFunction } from 'i18next'
import {
  CheckIcon,
  FolderInputIcon,
  GemIcon,
  LayersIcon,
  PackageCheckIcon,
  RefreshCwIcon,
  SearchXIcon,
  Undo2Icon,
} from 'lucide-react'
import { type ReactNode, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'

import { useAcquisitionServices } from '@/api/acquisitionServices'
import { useAttention, useDropAttentionItems } from '@/api/attention'
import { useApiErrorMessage } from '@/api/errors'
import {
  type AdminRequestItem,
  useMarkArrived,
  useUnmarkArrived,
  type WishlistAlbum,
  type WishlistReport,
} from '@/api/requests'
import type { AlbumQuestion } from '@/api/sorting'
import { outsideOf } from '@/lib/albumQuestion'
import { type AlbumStory, choices, isLookedFor, isWanted } from '@/lib/albumStory'
import { inboxLink } from '@/lib/attention'
import { formatDateTime, formatDay, formatRelative, formatReleaseDay } from '@/lib/format'

import { AlbumMatches } from '../inbox/AlbumMatches'
import { RetrySorting, SorterLink } from '../inbox/albums'
import { MarkArrivedDialog } from '../MarkArrivedDialog'
import { type Change, ChangeSomething } from '../requests/ChangeSomething'
import { StateLead } from '../requests/StateLead'
import { UnitNow, itemState } from '../requests/UnitNow'
import { OwnFilesDialog } from './AnswerDialog'
import {
  type CorrectableAlbum,
  CorrectAlbumDialog,
  type Problem,
  takenOn,
} from './CorrectAlbumDialog'
import { ListedNotes } from './ListedNotes'
import { PutBackDialog } from './PutBackDialog'
import { QuestionBlock } from './QuestionBlock'
import { useDecisionText } from './text'
import { WhatHappened } from './WhatHappened'

/**
 * One album of a request that comes from the admin's own services: where it stands, what was
 * decided about its files, what is asked, and closed, everything an admin can change about it.
 */
export function AlbumDecisions({
  acquisitionId,
  album,
  item,
  listed,
  report,
  question,
  story,
  changes = [],
  main = 'primary',
  children,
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
  /** What can be changed about the request. */
  changes?: Change[]
  /** Of the suggested answer. */
  main?: 'primary' | 'secondary'
  /** What the request itself needs first. */
  children?: ReactNode
}) {
  const { t } = useTranslation(['admin', 'common'])
  const services = useAcquisitionServices()
  const sorter = services.data?.find((s) => s.role === 'sorter')
  const text = useDecisionText()
  const [layer, setLayer] = useState<'correct' | 'putBack' | 'arrived' | 'own' | null>(null)
  const [problem, setProblem] = useState<Problem>('wrong')
  // What the admin saw on opening: a word is on those files, never on newer ones.
  const [seen, setSeen] = useState<CorrectableAlbum | null>(null)
  const drop = useDropAttentionItems()
  const stop = useStopLooking(acquisitionId)
  const takeBack = useTakeBack(listed)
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
  const correct = (next: Problem) => () => {
    setSeen(correctable)
    setProblem(next)
    setLayer('correct')
  }
  const close = () => setLayer(null)
  const { headline } = story
  // "Mark arrived" would end a word that is still to be done, without saying so.
  const pending = headline?.type === 'pending'
  // A fault of the set-up is no question; then the files can still be sent back.
  const open = wanted && headline?.type === 'question' && question ? question : undefined
  const asked = open?.code !== 'no_files' ? open : undefined
  const noFolder = open?.code === 'no_files' && open.retry ? open : undefined
  const outside = asked && outsideOf(asked)
  const isOpen = listed && wanted && !listed.marked && !pending

  const own: (Change | false | null | undefined)[] = [
    can.putBack && {
      key: 'putBack',
      icon: Undo2Icon,
      name: t('requests.change.putBack.name'),
      then: t(can.putBack.same ? 'requests.change.putBack.same' : 'requests.change.putBack.then', {
        day: formatDay(can.putBack.until),
      }),
      onClick: () => {
        setSeen(correctable)
        setLayer('putBack')
      },
    },
    // Asked, the answers have it.
    !asked &&
      can.wrong && {
        key: 'wrong',
        icon: RefreshCwIcon,
        name: t('decisions.correct.wrong.name'),
        then: t(`requests.change.wrong.${can.wrong}`),
        onClick: correct('wrong'),
      },
    !asked &&
      can.edition && {
        key: 'edition',
        icon: LayersIcon,
        name: t('decisions.correct.edition.name'),
        then: t('requests.change.edition'),
        onClick: correct('edition'),
      },
    !asked &&
      can.poor && {
        key: 'poor',
        icon: GemIcon,
        name: t('decisions.correct.poor.name'),
        then: t('requests.change.poor'),
        onClick: correct('poor'),
      },
    ...(asked ? [] : can.take).map((delivery) => ({
      key: `take-${delivery.delivery}`,
      icon: PackageCheckIcon,
      name: t('decisions.correct.take.name', { service: delivery.service }),
      then: t('requests.change.take', { when: takenOn(delivery) }),
      onClick: correct(delivery.delivery),
    })),
    // Asked, the answers have it where files of the admin can help.
    isOpen &&
      sorter &&
      !asked && {
        key: 'own',
        icon: FolderInputIcon,
        name: t('decisions.asked.own.action'),
        then: t('requests.change.own'),
        onClick: () => setLayer('own'),
      },
    isOpen && {
      key: 'arrived',
      icon: CheckIcon,
      name: t('albums.arrived.action'),
      then: t('requests.change.arrived'),
      onClick: () => setLayer('arrived'),
    },
    // For an album that is not there, it is "Mark arrived", which tells the members.
    story.searching &&
      item.state === 'available' &&
      !pending && {
        key: 'stop',
        icon: SearchXIcon,
        name: t('decisions.searching.stop'),
        then: t('requests.change.stop'),
        ...stop,
      },
    listed?.marked &&
      !pending && {
        key: 'takeBack',
        icon: Undo2Icon,
        name: t(`requests.change.takeBack.${listed.matched?.automatic ? 'matched' : 'marked'}`),
        then: t('requests.change.takeBack.then'),
        ...takeBack,
      },
  ]

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-col gap-4">
        <AlbumLead
          item={item}
          listed={wanted ? listed : undefined}
          report={report}
          asked={
            asked
              ? t(outside ? `requests.needs.${outside}` : 'requests.opened.asked')
              : wanted && headline?.type === 'question' && text.headline(headline, false)
          }
        />
        {children}
        {asked && (
          <QuestionBlock
            question={asked}
            main={main}
            onAnswered={() => drop([`album-question:${acquisitionId}`])}
          />
        )}
        {noFolder && (
          <div className="flex flex-wrap items-center gap-2">
            <RetrySorting
              question={noFolder}
              // An album of the server that may be it is asked below, in gold.
              variant={listed?.matchAsked ? 'secondary' : main}
              onResolved={() => undefined}
            />
            <SorterLink />
          </div>
        )}
        {wanted && listed?.matchAsked && !asked && <MatchQuestion id={acquisitionId} />}
        <div className="flex flex-col gap-1.5 empty:hidden">
          <WhatHappened story={story} sorter={sorter} searched={isLookedFor(item, report)} />
          {story.searching && (
            <p className="text-sm text-text-2">{text.searching(story.searching)}</p>
          )}
          {listed && <ListedNotes album={listed} />}
          {can.wait === 'atWork' && headline && !asked && (
            <p className="text-sm text-text-2">{t('decisions.pending.atWork')}</p>
          )}
        </div>
      </div>
      <ChangeSomething changes={[...own.filter((one) => !!one), ...changes]} />

      {seen && (
        <>
          <CorrectAlbumDialog
            album={seen}
            problem={problem}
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

/**
 * Where the album stands, once: what somebody has to answer or look after comes before what its
 * journey says, and when it goes on before that nothing was found.
 */
function AlbumLead({
  item,
  listed,
  report,
  asked,
}: {
  item: AdminRequestItem
  listed?: WishlistAlbum
  report?: WishlistReport
  /** What the sorter waits for. */
  asked?: string | false
}) {
  const { t } = useTranslation('admin')
  const { station, nextTryAt } = item.whereabouts ?? {}
  const missed = (station === 'not_found' || station === 'unavailable') && nextTryAt
  const { matchAsked, notRecognised, deliveredAt, scannedAt, released, releaseDate, marked } =
    listed ?? {}
  const out =
    listed && !marked && !released && releaseDate
      ? t('albums.out', { date: formatReleaseDay(releaseDate, listed.releaseDatePrecision) })
      : null
  // An album on the server that may be it says more than what to check.
  const needed =
    asked ||
    (matchAsked && t(`albums.matchAsked.${matchAsked}`)) ||
    // Not of an earlier delivery, while a service has it again.
    (item.needs === 'check_server' &&
      notRecognised &&
      deliveredAt &&
      t(scannedAt ? 'albums.notShown' : 'albums.notRecognised', {
        when: formatDateTime(deliveredAt),
      }))
  const instead = needed || (missed ? nextTry(station, missed, t) : report ? null : out)
  return (
    <div className="flex flex-col gap-1.5">
      {instead ? (
        <StateLead state={needed ? { key: 'needsYou' } : itemState(item)}>
          <p>{instead}</p>
        </StateLead>
      ) : (
        <UnitNow item={item} />
      )}
      {out && instead !== out && <p className="text-sm text-text-2">{out}</p>}
      {station === 'partly_there' && nextTryAt && isMissed(listed?.report?.status) && (
        <p className="text-sm text-text-2">{nextTry(listed?.report?.status, nextTryAt, t)}</p>
      )}
      {listed && !asked && <ServiceSaid album={listed} item={item} told={!instead} />}
    </div>
  )
}

/** Whether an album of a music server is this one, asked and answered as in the Inbox. */
function MatchQuestion({ id }: { id: number }) {
  const { t } = useTranslation('admin')
  const items = useAttention().data?.items
  const matches = items?.flatMap((i) => i.albumMatches ?? []).filter((m) => m.orderId === id) ?? []
  return matches.length > 0 ? (
    <AlbumMatches matches={matches} primary onSettled={() => undefined} />
  ) : (
    <Link
      to={inboxLink('albums-matched')}
      className="self-start font-semibold text-text underline underline-offset-4"
    >
      {t('albums.matchAsked.open')}
    </Link>
  )
}

/** Better files are looked for, until they come or an admin has enough. */
function useStopLooking(id: number): Pick<Change, 'busy' | 'onClick'> {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const stop = useMarkArrived()
  return {
    busy: stop.isPending,
    onClick: () =>
      stop.mutate(id, {
        onSuccess: () => toast(t('decisions.searching.stopped')),
        onError: (e) => toast.error(errorMessage(e)),
      }),
  }
}

const isMissed = (status?: string): status is 'not_found' | 'unavailable' =>
  status === 'not_found' || status === 'unavailable'
const BY_A_SERVICE = ['accepted', 'searching', 'downloading', 'importing', 'delivered', 'failed']

/**
 * What a service said, where the sentence above does not have it: of an album that is partly there,
 * or its own words while something else is the matter (`told`: the journey has spoken).
 */
function ServiceSaid({
  album: { report, marked },
  item: { journey, whereabouts },
  told,
}: {
  album: WishlistAlbum
  item: AdminRequestItem
  told: boolean
}) {
  const { t } = useTranslation()
  if (!report || marked) return null
  const missed = isMissed(report.status)
  if (!missed && !BY_A_SERVICE.includes(report.status)) return null
  const reported = journey.steps.some((s) => s.reported)
  if (told && reported) return null
  const library = journey.library ?? t('downloadStage.someLibrary')
  const sentence = !reported && !(missed && whereabouts?.nextTryAt)
  if (!sentence && !report.message) return null
  return (
    <div className="flex flex-col gap-1 text-sm break-words text-text-2">
      {sentence && <p>{t(`journey.reported.${report.status}`, { library })}</p>}
      {report.message && <p>{report.message}</p>}
      <time dateTime={report.at} className="text-text-3">
        {t('journey.reported.at', { when: formatDateTime(report.at) })}
      </time>
    </div>
  )
}

/** Nobody had it, or not the rest of it: when they look again. */
function nextTry(said: 'not_found' | 'unavailable', at: string, t: TFunction<'admin'>): string {
  const isAhead = new Date(at).getTime() > Date.now()
  return t(`decisions.nextTry.${said}`, {
    when: isAhead ? formatRelative(at) : t('decisions.nextTry.soon'),
  })
}

/** Take back that an album is there: Starr's own match, or an admin's word. */
function useTakeBack(album?: WishlistAlbum): Pick<Change, 'busy' | 'onClick'> {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const unmark = useUnmarkArrived()
  // The button is gone before all requests are read again, and a callback of `mutate` with it.
  const takeBack = async () => {
    if (!album) return
    const { id, title, requests } = album
    try {
      await unmark.mutateAsync(id)
      toast(t(requests.length > 0 ? 'albums.takenBack' : 'albums.takenBackGone', { title }))
    } catch (error) {
      toast.error(errorMessage(error))
    }
  }
  return { busy: unmark.isPending, onClick: () => void takeBack() }
}

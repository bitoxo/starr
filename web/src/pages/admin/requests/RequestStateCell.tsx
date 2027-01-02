import type { TFunction } from 'i18next'
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import type { AdminRequest, AdminRequestItem } from '@/api/requests'
import { ProgressBar } from '@/components/RequestStatus'
import { StateCell } from '@/components/RowCells'
import { StateChip } from '@/components/StateChip'
import { formatRelative } from '@/lib/format'
import { overQuotaOf } from '@/lib/quota'
import { cn } from '@/lib/utils'
import { focusStep, requestState, unitsState } from '@/lib/states'

import { useFailureText } from '../failureText'
import { DetailLine, retryLine } from './cells'

/** The least progress among a request's downloading items (what it waits for). */
function requestProgress(request: AdminRequest): number | null {
  const values = request.items
    .filter((i) => i.state === 'in_progress' && i.progress != null)
    .map((i) => i.progress as number)
  return values.length ? Math.min(...values) : null
}

/**
 * A request's state like the member rows': the chip from the state table on top (a plain one, the
 * journey is in the detail: one tab stop per row), then one detail line where there is one: what
 * it waits for the admin for, the download's progress, the decline or revoke reason, when Starr
 * tries again to hand it over, or that the member's quota holds it.
 */
export function RequestStateCell({
  request,
  className,
}: {
  request: AdminRequest
  className?: string
}) {
  const { t } = useTranslation(['admin', 'common'])
  const failureText = useFailureText(request.items)
  const view =
    unitsState(request.items, { admin: true }) ??
    requestState(request.state, request.stage, request.arrivingIn)
  const progress = view.key === 'downloading' && !request.stage ? requestProgress(request) : null
  let detail: ReactNode = null
  switch (view.key) {
    case 'needsYou':
      detail = needLine(request.items, failureText, t)
      break
    case 'downloading':
      if (progress != null) detail = <ProgressBar value={progress} />
      break
    case 'declined':
      if (request.rejectReason) detail = <DetailLine>{request.rejectReason}</DetailLine>
      break
    case 'revoked':
      if (request.revokeReason) detail = <DetailLine>{request.revokeReason}</DetailLine>
      break
    case 'searching':
      detail = saidLine(request.items, t)
      break
  }
  // Not handed to the source yet: when Starr tries again (the details say why).
  const nextTry = request.items
    .map((i) => focusStep(i.journey))
    .flatMap((step) => (step?.note === 'trying_again' && step.nextAt ? [step.nextAt] : []))
    .sort()[0]
  if (!detail && nextTry) detail = <DetailLine>{retryLine(nextTry, t)}</DetailLine>
  const album = detail ? null : albumLine(request.items, t)
  if (album) detail = <DetailLine whole>{album}</DetailLine>
  // Waiting because of the member's quota: say so, so the admin can decide.
  const over = detail ? null : overQuotaOf(request.items)
  if (over) {
    detail = (
      <DetailLine>
        {t('common:overQuota', { used: over.used, limit: over.limit, count: over.days })}
      </DetailLine>
    )
  }
  return (
    <StateCell className={cn('md:max-w-52', className)}>
      {/* The bar below carries the share, so the chip names the state alone. */}
      <StateChip state={progress != null ? { key: 'downloading' } : view} />
      {detail}
    </StateCell>
  )
}

/** The order in which one of several things is named. */
const NEEDS: NonNullable<AdminRequestItem['needs']>[] = [
  'submit_again',
  'check_source',
  'answer',
  'add_edition',
  'check_music_file',
  'rename_file',
  'check_folder',
  'confirm_match',
  'check_server',
  'resume_sorter',
  'resume_writes',
]

/** What an admin has to do, with the words of the source where it has some. */
function needLine(
  items: AdminRequestItem[],
  failureText: ReturnType<typeof useFailureText>,
  t: TFunction<['admin', 'common']>,
): ReactNode {
  const need = NEEDS.find((one) => items.some((i) => i.needs === one))
  const those = items.filter((i) => i.needs === need)
  switch (need) {
    case undefined:
    case 'approval':
      return null
    case 'submit_again': {
      const reason = those.find((i) => i.lastError)
      if (reason) {
        const message = failureText(reason, reason.journey.source)
        return <DetailLine>{t('requests.needs.submit_again_said', { message })}</DetailLine>
      }
      // Only what reached the source can be submitted again.
      return (
        <DetailLine whole>
          {t(
            those.some((i) => i.acquisitionId != null)
              ? 'requests.needs.submit_again'
              : 'requests.detail.failed',
          )}
        </DetailLine>
      )
    }
    case 'check_source': {
      const message = those.find((i) => i.sourceMessage)?.sourceMessage
      return message ? (
        <DetailLine>{t('requests.needs.check_source_said', { message })}</DetailLine>
      ) : (
        <DetailLine whole>{t('requests.needs.check_source')}</DetailLine>
      )
    }
    case 'resume_writes': {
      const source = those.find((i) => i.journey.source)?.journey.source
      return (
        <DetailLine whole>
          {source
            ? t('requests.needs.resume_writes_source', { source })
            : t('requests.needs.resume_writes')}
        </DetailLine>
      )
    }
    default:
      return <DetailLine whole>{t(`requests.needs.${need}`)}</DetailLine>
  }
}

/** The problem a service reported, which goes on by itself: its words, or Starr's. */
function saidLine(items: AdminRequest['items'], t: TFunction<['admin', 'common']>): ReactNode {
  const said = items
    .filter((i) => i.journey.wishlist)
    .flatMap((i) => focusStep(i.journey) ?? [])
    .find((step) => step.status === 'warning' && step.reported)
  if (!said?.reported) return null
  const { status } = said.reported
  // The sorter writes English; what it says has a sentence of Starr's.
  if (status === 'failed' && said.detail) return <DetailLine>{said.detail}</DetailLine>
  return <DetailLine whole>{t(`common:journey.reported.${status}`)}</DetailLine>
}

/**
 * Albums no download service gets: what the chip leaves open.
 * The details say it of each album.
 */
function albumLine(items: AdminRequest['items'], t: TFunction<['admin', 'common']>): string | null {
  const at = items.flatMap((i) => i.whereabouts ?? [])
  const whenNext = (iso: string) =>
    new Date(iso).getTime() > Date.now() ? formatRelative(iso) : t('decisions.nextTry.soon')
  const is = (station: string) => at.some((a) => a.station === station)
  if (is('went_wrong')) return t('requests.row.wentWrong')
  const missed = at.filter((a) => a.station === 'not_found' || a.station === 'unavailable')
  if (missed.length > 0) {
    const what = missed.some((a) => a.station === 'not_found') ? 'not_found' : 'unavailable'
    const nextTry = missed.flatMap((a) => a.nextTryAt ?? []).sort()[0]
    if (!nextTry) return t(`requests.row.${what}`)
    return t(`requests.row.${what}_next`, { when: whenNext(nextTry) })
  }
  const rest = at.flatMap((a) => (a.station === 'partly_there' && a.nextTryAt) || []).sort()[0]
  if (rest) return t('requests.row.partly_next', { when: whenNext(rest) })
  const sorting = items.filter((i) => i.whereabouts?.station === 'sorting')
  if (sorting.length > 0) {
    // Answered, but it can be undone: the sorter does nothing with these yet.
    const answered = sorting.every((i) => i.answered) && sorting[0]?.answered
    return t(answered ? `common:journey.answered.${answered}` : 'common:journey.reported.sorting')
  }
  return is('not_out_yet') ? t('requests.row.notOut') : null
}

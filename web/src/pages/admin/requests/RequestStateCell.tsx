import type { TFunction } from 'i18next'
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import type { AdminRequest } from '@/api/requests'
import { ProgressBar } from '@/components/RequestStatus'
import { StateCell } from '@/components/RowCells'
import { StateChip } from '@/components/StateChip'
import { formatRelative } from '@/lib/format'
import { overQuotaOf } from '@/lib/quota'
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
 * journey is in the detail: one tab stop per row), then one detail line where there is one: the
 * download's progress, what a held request waits for, the decline or revoke reason, the source's
 * message for a failed or stuck one, when Starr tries again to hand it over, or that the member's
 * quota holds it.
 */
export function RequestStateCell({ request }: { request: AdminRequest }) {
  const { t } = useTranslation(['admin', 'common'])
  const failureText = useFailureText(request.items)
  const view =
    unitsState(request.items, { admin: true }) ??
    requestState(request.state, request.stage, request.arrivingIn)
  const progress = view.key === 'downloading' && !request.stage ? requestProgress(request) : null
  // The same items the sheet explains: a failed one's error, a stuck download's message.
  const failed = request.items.filter((i) => i.state === 'failed')
  const reason = failed.find((i) => i.lastError)
  const sourceMessage = request.items.find(
    (i) => i.state === 'in_progress' && i.sourceMessage,
  )?.sourceMessage
  // The sheet offers "Submit again" only for an item that reached the source.
  const retryable = failed.some((i) => i.acquisitionId != null)
  let detail: ReactNode = null
  switch (view.key) {
    case 'downloading':
      if (progress != null) detail = <ProgressBar value={progress} />
      break
    case 'held':
      detail = <DetailLine>{t('requests.row.held')}</DetailLine>
      break
    case 'declined':
      if (request.rejectReason) detail = <DetailLine>{request.rejectReason}</DetailLine>
      break
    case 'revoked':
      if (request.revokeReason) detail = <DetailLine>{request.revokeReason}</DetailLine>
      break
    case 'failed':
      detail = (
        <DetailLine>
          {reason
            ? failureText(reason, reason.journey.source)
            : t(retryable ? 'requests.row.failed' : 'requests.detail.failed')}
        </DetailLine>
      )
      break
    case 'stuckAtImport':
    case 'needsAttention':
      detail = (!sourceMessage && saidLine(request.items, t)) || (
        <DetailLine>{sourceMessage ?? t('requests.row.stuck')}</DetailLine>
      )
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
    <StateCell className="max-md:items-end">
      {/* The bar below carries the share, so the chip names the state alone. */}
      <StateChip state={progress != null ? { key: 'downloading' } : view} />
      {detail}
    </StateCell>
  )
}

/** Why an album no download service gets needs somebody: the words of the service, or Starr's. */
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
 * Albums no download service gets: what the chip leaves open, the one that needs somebody first.
 * The details say it of each album.
 */
function albumLine(items: AdminRequest['items'], t: TFunction<['admin', 'common']>): string | null {
  const at = items.flatMap((i) => i.whereabouts ?? [])
  const whenNext = (iso: string) =>
    new Date(iso).getTime() > Date.now() ? formatRelative(iso) : t('decisions.nextTry.soon')
  const is = (station: string) => at.some((a) => a.station === station)
  if (is('went_wrong')) return t('requests.row.wentWrong')
  if (is('unclear')) return t('common:journey.reported.unclear')
  if (at.some((a) => a.nextStep === 'confirm_match')) return t('requests.row.matchAsked')
  if (at.some((a) => a.nextStep === 'check_server')) return t('requests.row.notRecognised')
  const missed = at.filter((a) => a.station === 'not_found' || a.station === 'unavailable')
  if (missed.length > 0) {
    const what = missed.some((a) => a.station === 'not_found') ? 'not_found' : 'unavailable'
    const nextTry = missed.flatMap((a) => a.nextTryAt ?? []).sort()[0]
    if (!nextTry) return t(`requests.row.${what}`)
    return t(`requests.row.${what}_next`, { when: whenNext(nextTry) })
  }
  const rest = at.flatMap((a) => (a.station === 'partly_there' && a.nextTryAt) || []).sort()[0]
  if (rest) return t('requests.row.partly_next', { when: whenNext(rest) })
  if (is('sorting')) return t('common:journey.reported.sorting')
  return is('not_out_yet') ? t('requests.row.notOut') : null
}

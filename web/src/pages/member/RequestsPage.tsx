import i18n from 'i18next'
import {
  CheckIcon,
  ChevronDownIcon,
  CircleMinusIcon,
  EyeIcon,
  EyeOffIcon,
  FilterXIcon,
  InboxIcon,
  PlayIcon,
  RepeatIcon,
  Undo2Icon,
  XIcon,
} from 'lucide-react'
import {
  type ComponentProps,
  type MouseEvent,
  type ReactNode,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react'
import { useTranslation } from 'react-i18next'
import { flushSync } from 'react-dom'
import { Link, type To, useSearchParams } from 'react-router'
import { toast } from 'sonner'
import { z } from 'zod'

import {
  useCancelRequest,
  useHideRequest,
  useMyRequests,
  useWithdrawRequest,
  type MyRequest,
} from '@/api/discover'
import { followCutoff, useFollows, useUnfollow, type Follow } from '@/api/follows'
import { unitsLabel } from '@/api/requests'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { PageHeader } from '@/components/AppShell'
import { Marker } from '@/components/Marker'
import { InBrowser, OpenInAnchor, useOpenTargets } from '@/components/OpenIn'
import { MissingAlbums } from '@/components/albumNotes/MissingAlbums'
import { CategoryDot } from '@/components/CategoryDot'
import { Disclosure } from '@/components/Disclosure'
import { EmptyState } from '@/components/EmptyState'
import { ErrorNotice } from '@/components/members'
import { MotionRow } from '@/components/MotionRow'
import { Cover } from '@/components/Poster'
import { QueryError } from '@/components/QueryError'
import { Skeleton } from '@/components/Skeleton'
import { ProgressBar, RequestStateChip } from '@/components/RequestStatus'
import { StateCell, ThumbSlot } from '@/components/RowCells'
import { JourneyChip, SmallBeads } from '@/components/StatusJourney'
import { StateChip } from '@/components/StateChip'
import { StatusChip } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Switch } from '@/components/ui/switch'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import type { BeadStep } from '@/lib/beads'
import { waitingForApproval } from '@/lib/detail'
import { formatDate, formatDay, formatDayMonth, formatPercent } from '@/lib/format'
import { albumTitles, onlyAlbum, useJourneyTitle } from '@/lib/journey'
import { privateToast } from '@/lib/privateGate'
import { scrollBehavior } from '@/lib/motion'
import {
  REQUEST_CATEGORIES,
  type RequestCategory,
  type RequestGroup,
  requestCategories,
  requestGroup,
  shownRequests,
} from '@/lib/requestFilters'
import { useFocusNextOnRemoval } from '@/lib/returnFocus'
import { commonMotion, type RowMotion, useRows } from '@/lib/rows'
import { requestState, type StateKey, stateLabel, type StateView, unitsState } from '@/lib/states'
import { useUrlState } from '@/lib/urlState'
import { useTitleLink } from '@/lib/useTitleSheet'
import { cn } from '@/lib/utils'

/** `?request=<id>`: the request a notification points to (a number, never a title). */
const ID = z.coerce.number().int().positive()

function Items({ request }: { request: MyRequest }) {
  const { t } = useTranslation(['member', 'common'])
  const journeyTitle = useJourneyTitle()
  // A movie, a scene or a podcast is one unit: a bar while it loads, nothing else.
  if (request.kind === 'movie' || request.kind === 'scene' || request.kind === 'podcast') {
    const progress = request.items[0]?.progress
    // A stage means nothing is left to load: the chip says it, no bar at 100%.
    return request.state === 'in_progress' && !request.stage && progress != null ? (
      <ProgressBar value={progress} />
    ) : null
  }
  // All seasons or albums where the request is: the chip above says it, list them only.
  const uniform = request.items.every((i) => i.state === request.state && i.progress == null)
  if (uniform) {
    return (
      <p className={cn('text-sm text-text-2', request.kind !== 'artist' && 'type-data')}>
        {unitsLabel(request.items)}
      </p>
    )
  }
  return (
    <ul
      aria-label={t(request.kind === 'artist' ? 'requests.albumsLabel' : 'requests.itemsLabel', {
        title: request.title,
      })}
      className="flex flex-wrap gap-x-5 gap-y-2"
    >
      {request.items.map((item) => (
        // Wraps at 320 px instead of scrolling the page sideways (WCAG 1.4.10).
        <li
          key={item.album?.id ?? item.season ?? 0}
          className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1"
        >
          {item.album ? (
            <AlbumLink album={item.album} className="text-sm text-text-2" />
          ) : (
            <span className="type-data text-sm text-text-2">
              {t('title.seasonLabel', { number: item.season ?? 0 })}
            </span>
          )}
          <JourneyChip
            title={journeyTitle(request.title, request.kind, item.season, item.album?.title)}
            units={[item]}
            openIn={item.openIn ?? request.openIn}
            listen={request.kind === 'podcast'}
          >
            <RequestStateChip
              units={[item]}
              state={item.state}
              stage={item.stage}
              arrivingIn={request.arrivingIn}
            />
          </JourneyChip>
          {item.state === 'in_progress' && !item.stage && item.progress != null && (
            <ProgressBar value={item.progress} />
          )}
        </li>
      ))}
    </ul>
  )
}

/** Text variant of a request whose albums stand on the wishlist: nothing downloads there. */
function onWishlist(request: MyRequest | null): 'wishlist' | undefined {
  return request?.items.every((i) => i.journey.wishlist) ? 'wishlist' : undefined
}

/** Confirms cancelling a request: nothing is deleted, downloading seasons stay. */
function CancelDialog({ request, onClose }: { request: MyRequest | null; onClose: () => void }) {
  const { t } = useTranslation(['member', 'common'])
  const cancel = useCancelRequest()
  const errorMessage = useApiErrorMessage()
  return (
    <Dialog
      open={request !== null}
      onOpenChange={(open) => !open && !cancel.isPending && onClose()}
    >
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>{t('requests.cancelTitle', { title: request?.title ?? '' })}</DialogTitle>
          <DialogDescription>
            {t('requests.cancelDescription', { context: onWishlist(request) })}
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button variant="ghost" disabled={cancel.isPending} onClick={onClose}>
            {t('requests.cancelKeep')}
          </Button>
          <ActionButton
            variant="primary"
            busy={cancel.isPending}
            onClick={() =>
              request &&
              cancel.mutate(request.id, {
                // A scene's toasts are private: closing the gate dismisses them.
                onSuccess: () => {
                  if (request.kind === 'scene') privateToast(t('requests.cancelled'))
                  else toast(t('requests.cancelled'))
                  onClose()
                },
                onError: (error) =>
                  request.kind === 'scene'
                    ? privateToast(errorMessage(error), {}, 'error')
                    : toast.error(errorMessage(error)),
              })
            }
          >
            {t('requests.cancelConfirm')}
          </ActionButton>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/**
 * Where a request row leads: the title's detail overlay over this page (see `useTitleLink`), or a
 * scene's page.
 */
function useDetailsTarget(
  request: Pick<MyRequest, 'kind' | 'titleId'>,
): { to: To; onClick?: (event: MouseEvent<HTMLAnchorElement>) => void } | null {
  const { kind, titleId } = request
  // Opening a detail pushes `?title=` and keeps the filters.
  const link = useTitleLink(
    titleId == null || kind === 'scene' ? null : { kind, id: titleId },
    // The highlight was for arriving from a notification, not for every later link.
    (params) => params.delete('request'),
  )
  if (titleId == null) return null
  if (kind === 'scene') return { to: `/private/scenes/${encodeURIComponent(titleId)}` }
  return link
}

/** "New on label Nordlicht Records", linked to the label's page when its ID is known. */
function LabelLink({ label, id }: { label: string; id: string | null }) {
  const { t } = useTranslation('member')
  const target = useDetailsTarget({ kind: 'label', titleId: id })
  const text = t('requests.newOnLabel', { label })
  if (!target) return text
  return (
    <Link
      to={target.to}
      onClick={target.onClick}
      className="relative underline-offset-4 after:absolute after:inset-x-0 after:-inset-y-3 transition-colors hover:text-text-2 hover:underline"
    >
      {text}
    </Link>
  )
}

/** An album of a music request, linked to its own page (where its journey is). */
function AlbumLink({
  album,
  className,
  pill = false,
}: {
  album: { id: string; title: string }
  className?: string
  /** Inside a 22 px pill: the hit area reaches 44 px around it (touch rule), the title truncates. */
  pill?: boolean
}) {
  return (
    <TitleLink
      target={{ kind: 'album', titleId: album.id }}
      title={album.title}
      className={className}
      pill={pill}
    />
  )
}

/** A title named in a row's meta line, linked to its page (an album, a request's artist). */
function TitleLink({
  target: ref,
  title,
  className,
  pill = false,
}: {
  target: Pick<MyRequest, 'kind' | 'titleId'>
  title: string
  className?: string
  pill?: boolean
}) {
  const target = useDetailsTarget(ref)
  const text = pill ? <span className="truncate">{title}</span> : title
  if (!target) return <span className={cn(pill && 'flex min-w-0', className)}>{text}</span>
  return (
    <Link
      to={target.to}
      onClick={target.onClick}
      className={cn(
        'underline decoration-text-3 underline-offset-4 transition-colors hover:text-text hover:decoration-text',
        pill && 'relative flex min-w-0 after:absolute after:-inset-x-1 after:-inset-y-3',
        className,
      )}
    >
      {text}
    </Link>
  )
}

/** "Homogenic, Vespertine": the albums of a music request, each linked to its page. */
function AlbumLinks({ items }: { items: MyRequest['items'] }) {
  const albums = items.flatMap((i) => (i.album ? [i.album] : []))
  return (
    <span>
      {albums.map((album, i) => (
        <span key={album.id}>
          {i > 0 && ', '}
          <AlbumLink album={album} />
        </span>
      ))}
    </span>
  )
}

/** "Silent Tide (1999)": the title with its year, read with brackets, shown without. */
function TitleWithYear({ title, year }: { title: string; year?: number | null }) {
  return (
    <>
      {title}
      {year != null && (
        <>
          {' '}
          <span className="type-data ml-1 text-sm font-normal text-text-3">
            <span className="sr-only">(</span>
            {year}
            <span className="sr-only">)</span>
          </span>
        </>
      )}
    </>
  )
}

/**
 * `?request=<id>`: the row a notification points to is marked, and focused once per page visit: not
 * again after a filter change remounts it, and not while the detail overlay over it is open (the
 * overlay has focus; the row gets it once the overlay closes).
 */
function useRowHighlight() {
  const [id] = useUrlState('request', ID, 0)
  const [params] = useSearchParams()
  const handled = useRef<number | null>(null)
  return {
    id,
    focusNow: (rowId: number) => rowId === id && handled.current !== id && !params.has('title'),
    focused: () => {
      handled.current = id
    },
  }
}

/** "Oct 29" this year, "Oct 29, 2025" before. */
function shortDay(iso: string): string {
  return new Date(iso).getFullYear() === new Date().getFullYear()
    ? formatDayMonth(iso)
    : formatDate(iso)
}

/**
 * When a step of one of `kinds` happened, from the first item that has one: a done step, or
 * one that ended the journey (withdrawn, cancelled).
 */
function doneAt(request: MyRequest, kinds: string[]): string | null {
  for (const item of request.items) {
    const step = item.journey.steps.find(
      (s) => kinds.includes(s.step) && (s.status === 'done' || s.status === 'ended') && s.at,
    )
    if (step?.at) return step.at
  }
  return null
}

/** The request's state as one view (the one state table). */
function viewOf(request: MyRequest): StateView {
  const view =
    unitsState(request.items) ?? requestState(request.state, request.stage, request.arrivingIn)
  // Without journey steps a single unit still has its downloaded share.
  const progress = request.items.length === 1 ? request.items[0]?.progress : null
  return view.key === 'downloading' && view.percent == null && progress != null
    ? { ...view, percent: progress }
    : view
}

/**
 * After the last row of a section went (hidden, withdrawn, cancelled): the first control of
 * the next section, else of the previous one, else the jump links.
 */
function nextSectionControl(row: HTMLElement): HTMLElement | null {
  const section = row.closest('section')
  // Not into what is fading out.
  const first = (el: Element | null) =>
    Array.from(el?.querySelectorAll<HTMLElement>('a[href], button:not([disabled])') ?? []).find(
      (control) => !control.closest('[inert]'),
    ) ?? null
  for (let s = section?.nextElementSibling; s; s = s.nextElementSibling) {
    if (s.tagName === 'SECTION' && first(s)) return first(s)
  }
  for (let s = section?.previousElementSibling; s; s = s.previousElementSibling) {
    if (s.tagName === 'SECTION' && first(s)) return first(s)
    if (s.tagName === 'NAV' && first(s)) return first(s)
  }
  return null
}

/** A ready request's state: available, or how much of it is there ("1 of 2 seasons", "11 of 12 tracks"). */
function readyView(request: MyRequest): StateView {
  if (request.state === 'available') return { key: 'available' }
  const units = request.items.length
  if (units < 2) {
    const view = unitsState(request.items)
    return view?.key === 'partlyAvailable' ? view : { key: 'partlyAvailable' }
  }
  return {
    key: 'partlyAvailable',
    have: request.items.filter((i) => i.state === 'available').length,
    total: units,
    unit: request.kind === 'artist' ? 'albums' : 'seasons',
  }
}

/** States on the way that the journey bar shows, by their step of `barSteps`. */
const BAR_STEP: Partial<Record<StateKey, number>> = {
  approved: 1,
  queued: 1,
  searching: 1,
  downloading: 2,
  importing: 2,
  arriving: 2,
}

/** Requested, approved, getting it, ready: how far a row's request is, for its string of beads. */
function barSteps({ key, percent }: StateView, current: number): BeadStep[] {
  // The state at the live dot decides how far the line ahead of it is filled.
  const live =
    key === 'downloading' || key === 'importing' || key === 'arriving' ? key : 'searching'
  return (['requested', 'approved', live, 'ready'] as const).map((step, i) => ({
    step: i === current ? live : step,
    status: i < current ? 'done' : i === current ? 'current' : 'upcoming',
    progress: i === current ? percent : null,
  }))
}

/**
 * On its way, under the state chip: a small, still string of beads (requested, approved, getting
 * it, ready), filled by the downloaded share, then the step and the share: one line like the other
 * sections' detail, wrapping only in a narrow column.
 * The chip above names the state, so the bar's name is the step and the share.
 */
function JourneyBar({ view, step }: { view: StateView; step: number }) {
  const { t } = useTranslation('member')
  const share = view.key === 'downloading' && view.percent != null ? view.percent : null
  const steps = barSteps(view, step)
  const position = t('requests.journeyStep', { step: step + 1, total: steps.length })
  return (
    <div
      role="img"
      aria-label={share != null ? `${position}, ${formatPercent(share)}` : position}
      className="flex min-h-5 flex-wrap items-center gap-x-2.5 gap-y-1 text-xs text-text-3"
    >
      <SmallBeads steps={steps} className="w-28 min-w-12 shrink" />
      <span aria-hidden className="whitespace-nowrap">
        {position}
      </span>
      {share != null && (
        <span aria-hidden className="type-data font-medium text-text-2">
          {formatPercent(share)}
        </span>
      )}
    </div>
  )
}

/**
 * Every row's grid, requests and follows alike: one 48 × 72 thumb slot, title and meta, the state
 * (chip over one detail line), and one fixed action column. Phone: the thumb beside title and
 * state, the actions in a row below them.
 */
const ROW =
  'grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-3.5 gap-y-2 border-b border-line py-4 md:grid-cols-[auto_minmax(0,1.15fr)_minmax(0,1fr)_19rem] md:gap-x-5'

/**
 * The thumb slot, 48 × 72 in every row: a 2:3 poster fills it, a square music cover sits centred in
 * it, so titles start on the same x in every section. A pointer shortcut to the row's one link,
 * hidden from assistive technology.
 */
function Thumb({
  onClick,
  clickable,
  dim = false,
  children,
}: {
  onClick: () => void
  clickable: boolean
  dim?: boolean
  children: ReactNode
}) {
  return (
    <ThumbSlot
      size="row"
      aria-hidden
      onClick={onClick}
      className={cn('row-span-2 md:row-span-1', clickable && 'cursor-pointer', dim && 'opacity-55')}
    >
      {children}
    </ThumbSlot>
  )
}

/**
 * The action column: the row's actions right-aligned, then the hide slot, reserved in every row
 * so nothing shifts between rows with and without it. Phone: a row under title and state.
 */
function RowActions({
  children,
  hide,
  empty = false,
}: {
  children?: ReactNode
  hide?: ReactNode
  /** No control at all: the phone layout leaves the row out instead of an empty strip. */
  empty?: boolean
}) {
  return (
    <div
      data-actions
      className={cn(
        'col-start-2 flex min-w-0 items-center gap-1 md:col-start-auto',
        empty && 'max-md:hidden',
      )}
    >
      {/* Two actions (rare: partly there and still cancellable) wrap instead of overflowing. */}
      <div className="-ml-1 flex min-w-0 flex-1 flex-wrap items-center gap-1 md:ml-0 md:justify-end">
        {children}
      </div>
      <div data-hide-slot className="grid size-8.5 shrink-0 place-items-center max-lg:size-11">
        {hide}
      </div>
    </div>
  )
}

/** An icon-only row action (hide, show again): a name for assistive technology and a tooltip. */
function IconAction({
  label,
  tooltip,
  ...props
}: Omit<ComponentProps<typeof ActionButton>, 'aria-label'> & { label: string; tooltip: string }) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <ActionButton
          size="icon"
          variant="ghost"
          aria-label={label}
          className="size-8.5"
          {...props}
        />
      </TooltipTrigger>
      <TooltipContent>{tooltip}</TooltipContent>
    </Tooltip>
  )
}

const ROW_ACTION = { size: 'sm', variant: 'secondary' } as const

/** A labelled row action: all of them in the same quiet style, icon and label. */
function RowAction({ className, ...props }: ComponentProps<typeof Button>) {
  return <Button {...ROW_ACTION} className={cn('min-w-0', className)} {...props} />
}

/** Partly there: one pill per season or album, the ready ones marked. */
function UnitPills({ request }: { request: MyRequest }) {
  const { t } = useTranslation('member')
  return (
    <ul
      aria-label={t(request.kind === 'artist' ? 'requests.albumsLabel' : 'requests.itemsLabel', {
        title: request.title,
      })}
      className="mt-2 flex flex-wrap gap-1"
    >
      {request.items.map((item) => {
        const view = unitsState([item]) ?? requestState(item.state, item.stage)
        const ready = view.key === 'available'
        const share = view.key === 'downloading' ? (view.percent ?? item.progress ?? null) : null
        return (
          <li
            key={item.album?.id ?? item.season ?? 0}
            className={cn(
              'type-data inline-flex h-5.5 max-w-full items-center gap-1 rounded-full px-2 text-xs font-medium',
              ready
                ? 'bg-[color-mix(in_oklab,var(--color-ok)_16%,var(--color-night-1))] text-[color-mix(in_oklab,var(--color-ok)_25%,white)]'
                : 'bg-night-2 text-text-2',
            )}
          >
            {ready && <CheckIcon aria-hidden className="size-3 text-ok" strokeWidth={2.25} />}
            {item.album ? (
              <AlbumLink album={item.album} pill />
            ) : (
              <span aria-hidden className="truncate">
                {t('requests.seasonShort', { number: item.season ?? 0 })}
              </span>
            )}
            <span className="sr-only">
              {item.album ? '' : t('title.seasonLabel', { number: item.season ?? 0 })}:{' '}
              {stateLabel(view)}
            </span>
            {!ready && (
              <span aria-hidden>· {share != null ? formatPercent(share) : stateLabel(view)}</span>
            )}
          </li>
        )
      })}
    </ul>
  )
}

/** A sentence for the member under the state: what happens next, in their words. */
function rowNote(request: MyRequest, view: StateView, group: RequestGroup): string | null {
  const t = i18n.t
  // Names the action of the row's button, and only when there is one.
  if (group === 'waiting') {
    if (waitingForApproval(request)) return t('member:requests.notes.canWithdraw')
    return request.canCancel
      ? t('member:requests.notes.canCancel', { context: onWishlist(request) })
      : null
  }
  if (view.key === 'stuckAtImport' || view.key === 'needsAttention') {
    return t('member:requests.notes.stuck')
  }
  if (view.key === 'failed')
    return t('member:requests.notes.failed', { context: onWishlist(request) })
  if (group === 'ready') {
    const at = doneAt(request, ['ready'])
    return at ? t('member:requests.notes.readySince', { date: shortDay(at) }) : null
  }
  if (view.key === 'withdrawn') {
    const at = doneAt(request, ['withdrawn', 'cancelled'])
    return at
      ? t('member:requests.notes.withdrawnOn', { date: shortDay(at) })
      : t('member:requests.notes.withdrawn')
  }
  if (view.key === 'removed') return t('member:requests.notes.removed')
  return null
}

function RequestRow({
  request,
  motion,
  group,
  onCancel,
  highlighted = false,
  focusNow = false,
  onFocused,
}: {
  request: MyRequest
  motion: RowMotion
  group: RequestGroup
  onCancel: (request: MyRequest) => void
  /** A notification pointed here (`?request=`): marked. */
  highlighted?: boolean
  /** Scroll to the row and focus its link now (once, see `useRowHighlight`). */
  focusNow?: boolean
  onFocused?: () => void
}) {
  const { t } = useTranslation(['member', 'common'])
  const withdraw = useWithdrawRequest()
  const hide = useHideRequest()
  const errorMessage = useApiErrorMessage()
  // Hiding removes the row: focus goes on to the next one.
  const {
    ref: rowRef,
    arm,
    disarm,
  } = useFocusNextOnRemoval<HTMLElement>(nextSectionControl, motion === 'leaving')
  const journeyTitle = useJourneyTitle()
  // A music request of one album is that album: named and opened as it (its journey is there).
  const album = onlyAlbum(request.items)
  const target = useDetailsTarget(album ? { kind: 'album', titleId: album.id } : request)
  const link = useRef<HTMLAnchorElement>(null)
  // A scene's toasts are private: closing the gate dismisses them.
  const notify = (message: string) =>
    request.kind === 'scene' ? privateToast(message) : toast(message)
  const notifyError = (message: string) =>
    request.kind === 'scene' ? privateToast(message, {}, 'error') : toast.error(message)

  useEffect(() => {
    if (!focusNow) return
    const el = link.current
    el?.scrollIntoView?.({ block: 'center' })
    el?.focus({ preventScroll: true })
    onFocused?.()
  }, [focusNow, onFocused])

  // Ready says what is there, even while a further season is still on its way.
  const view = group === 'ready' ? readyView(request) : viewOf(request)
  const barStep = group === 'active' ? BAR_STEP[view.key] : undefined
  const note = rowNote(request, view, group)
  const multi = request.kind !== 'movie' && request.kind !== 'scene' && request.items.length > 1
  // All units where the request is: the units line in the meta says it all.
  const uniform = request.items.every((i) => i.state === request.state && i.progress == null)
  // Where it can be watched or listened to: the request's link, else a music album's.
  const [openIn] = useOpenTargets(
    request.openIn.length > 0
      ? request.openIn
      : (request.items.find((i) => i.openIn?.length)?.openIn ?? []),
  )
  // Waiting for approval only: withdraw. Approved and not downloading: cancel (the whole request).
  const withdrawable = waitingForApproval(request)
  const hasControls =
    (group === 'ready' && openIn !== undefined) ||
    withdrawable ||
    request.canCancel ||
    request.canHide

  // The chip is the state; on its way the bar below carries the downloaded share.
  const chip =
    group === 'ready' ? (
      <StateChip state={view} />
    ) : (
      <JourneyChip
        title={journeyTitle(request.title, request.kind, null, album?.title)}
        units={request.items}
        openIn={request.openIn}
        albums={albumTitles(request.items)}
        listen={request.kind === 'podcast'}
      >
        <StateChip state={view.key === 'downloading' ? { key: 'downloading' } : view} />
      </JourneyChip>
    )

  return (
    <MotionRow
      ref={rowRef}
      motion={motion}
      data-highlighted={highlighted || undefined}
      className={cn(
        ROW,
        highlighted &&
          '-mx-3 rounded-card bg-night-1 px-3 ring-1 ring-line [--beads-ground:var(--color-night-1)]',
      )}
    >
      <Thumb
        onClick={() => link.current?.click()}
        clickable={target !== null}
        dim={group === 'closed'}
      >
        <Cover
          file={request.poster}
          title={request.title}
          sizes="48px"
          // Music shows its first album's cover: square, not an artist's circle.
          kind={request.kind === 'artist' ? 'album' : request.kind}
          category={request.category}
        />
      </Thumb>
      <div className="flex min-w-0 flex-col gap-0.5">
        <h3 className="type-display text-lg leading-snug font-bold text-text">
          {target ? (
            <Link
              ref={link}
              to={target.to}
              onClick={target.onClick}
              // The hit area reaches 44 px without moving the row (touch rule).
              className="relative underline-offset-4 after:absolute after:inset-x-0 after:-inset-y-3 hover:underline"
            >
              <TitleWithYear
                title={album ? album.title : request.title}
                year={album ? album.year : request.year}
              />
            </Link>
          ) : (
            <TitleWithYear
              title={album ? album.title : request.title}
              year={album ? album.year : request.year}
            />
          )}
        </h3>
        <p className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm text-text-3">
          <span className="flex items-center gap-1.5">
            <CategoryDot category={request.category} />
            {t(`categories.${request.category}`)}
          </span>
          {album && <TitleLink target={request} title={request.title} className="text-text-2" />}
          {multi &&
            !(group === 'ready') &&
            (request.kind === 'artist'
              ? // Albums in different states are listed with theirs below: named once.
                (uniform || group === 'closed') && <AlbumLinks items={request.items} />
              : unitsLabel(request.items) && (
                  <span className="type-data">{unitsLabel(request.items)}</span>
                ))}
          <span>{t('requests.requestedOn', { date: formatDate(request.createdAt) })}</span>
          {request.follow && (
            <span className="flex items-center gap-1.5">
              <RepeatIcon aria-hidden className="size-3.5" strokeWidth={1.75} />
              {request.followLabel ? (
                <LabelLink label={request.followLabel} id={request.followLabelId ?? null} />
              ) : request.kind === 'artist' ? (
                t('requests.followingArtist')
              ) : request.kind === 'scene' ? (
                t('requests.foundByFollow')
              ) : (
                t('requests.following')
              )}
            </span>
          )}
          {request.hidden && <StatusChip tone="neutral">{t('requests.hiddenChip')}</StatusChip>}
        </p>
      </div>
      <StateCell className="col-start-2 md:col-start-auto">
        {/* Always two lines: the chip, then one detail (the bar, a sentence, a reason). */}
        {chip}
        {barStep !== undefined && <JourneyBar view={view} step={barStep} />}
        {note && <p className="text-sm text-text-2">{note}</p>}
        {request.rejectReason && (
          <p className="max-w-prose border-l-2 border-line pl-2.5 text-sm text-text-2">
            {t('requests.rejectReason', { reason: request.rejectReason })}
          </p>
        )}
        {request.revokeReason && (
          <p className="max-w-prose border-l-2 border-bad pl-2.5 text-sm text-text-2">
            {t('requests.revokeReason', { reason: request.revokeReason })}
          </p>
        )}
        {multi && group === 'ready' ? (
          <UnitPills request={request} />
        ) : (
          multi && group !== 'closed' && !uniform && <Items request={request} />
        )}
      </StateCell>
      {/* The actions in one fixed column, never gold: rows are of equal rank. */}
      <RowActions
        empty={!hasControls}
        hide={
          request.canHide &&
          (request.hidden ? (
            <IconAction
              label={t('requests.unhideLabel', { title: request.title })}
              tooltip={t('requests.unhide')}
              busy={hide.isPending}
              onClick={() =>
                hide.mutate(
                  { id: request.id, hidden: false },
                  { onError: (error) => notifyError(errorMessage(error)) },
                )
              }
              icon={<EyeIcon aria-hidden />}
            />
          ) : (
            <IconAction
              label={t('requests.hideLabel', { title: request.title })}
              tooltip={t('requests.hideTooltip')}
              busy={hide.isPending}
              onClick={() => {
                arm()
                hide.mutateAsync({ id: request.id, hidden: true }).then(
                  () => notify(t('requests.hidden')),
                  (error: unknown) => {
                    disarm()
                    notifyError(errorMessage(error))
                  },
                )
              }}
              icon={<EyeOffIcon aria-hidden />}
            />
          ))
        }
      >
        {group === 'ready' && openIn && (
          // A long server name truncates rather than pushing the column wider.
          <RowAction asChild className="max-w-full shrink">
            <OpenInAnchor to={openIn}>
              <PlayIcon aria-hidden className="fill-current" />
              <span className="truncate">{t('title.openIn', { service: openIn.name })}</span>
            </OpenInAnchor>
          </RowAction>
        )}
        {group === 'ready' && openIn && (
          <InBrowser targets={[openIn]} className="px-2 max-lg:min-h-11" />
        )}
        {withdrawable ? (
          <ActionButton
            {...ROW_ACTION}
            className="min-w-0"
            busy={withdraw.isPending}
            doing="withdrawing"
            aria-label={t('requests.withdrawLabel', { title: request.title })}
            onClick={() => {
              // Withdrawn, the row moves to "Closed": focus goes on to the next row.
              arm()
              // Not `mutate` with callbacks: the row may be gone by then, and they with it.
              withdraw.mutateAsync(request.id).then(
                () => notify(t('requests.withdrawn')),
                (error: unknown) => {
                  disarm()
                  notifyError(errorMessage(error))
                },
              )
            }}
            icon={<Undo2Icon aria-hidden />}
          >
            {t('requests.withdraw')}
          </ActionButton>
        ) : (
          request.canCancel && (
            <RowAction
              aria-label={t('requests.cancelLabel', { title: request.title })}
              onClick={() => {
                // Cancelled, the row moves to "Closed" after the dialog gave focus back here.
                arm()
                onCancel(request)
              }}
            >
              <XIcon aria-hidden />
              {t('requests.cancel')}
            </RowAction>
          )
        )}
      </RowActions>
    </MotionRow>
  )
}

function FollowRow({ follow, motion }: { follow: Follow; motion: RowMotion }) {
  const { t } = useTranslation(['member', 'common'])
  const unfollow = useUnfollow()
  const errorMessage = useApiErrorMessage()
  const { ref, arm, disarm } = useFocusNextOnRemoval<HTMLElement>(
    () => document.getElementById('following-heading'),
    motion === 'leaving',
  )
  const cutoff = followCutoff(follow)
  const target = useDetailsTarget(follow)
  const link = useRef<HTMLAnchorElement>(null)
  // A label's year is when it was founded: not shown beside its name.
  const year = follow.kind === 'label' ? null : follow.year

  return (
    // The requests' grid, thumb slot and action column; a follow has no state of its own.
    <MotionRow ref={ref} motion={motion} className={ROW}>
      <Thumb onClick={() => link.current?.click()} clickable={target !== null}>
        <Cover
          kind={follow.kind}
          file={follow.poster}
          title={follow.title}
          sizes="48px"
          category={follow.category}
        />
      </Thumb>
      <div className="flex min-w-0 flex-col gap-0.5">
        <h3 className="type-display text-lg leading-snug font-bold text-text">
          {target ? (
            <Link
              ref={link}
              to={target.to}
              onClick={target.onClick}
              className="relative underline-offset-4 after:absolute after:inset-x-0 after:-inset-y-3 hover:underline"
            >
              <TitleWithYear title={follow.title} year={year} />
            </Link>
          ) : (
            <TitleWithYear title={follow.title} year={year} />
          )}
        </h3>
        <p className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm text-text-3">
          <span className="flex items-center gap-1.5">
            <CategoryDot category={follow.category} />
            {follow.knownThrough != null
              ? t('follows.afterDay', { date: formatDay(follow.knownThrough) })
              : cutoff === null
                ? t('follows.afterAll')
                : t('follows.after', { season: cutoff })}
          </span>
          <span>{t('follows.since', { date: formatDate(follow.createdAt) })}</span>
          {follow.weeklyCap != null && (
            <span>{t('follows.weeklyCap', { count: follow.weeklyCap })}</span>
          )}
        </p>
        {follow.cappedAlbums != null && (
          <p className="text-sm text-warn">
            {t('follows.cappedAlbums', { count: follow.cappedAlbums })}
          </p>
        )}
      </div>
      <div aria-hidden className="max-md:hidden" />
      <RowActions>
        <ActionButton
          {...ROW_ACTION}
          className="min-w-0"
          busy={unfollow.isPending}
          aria-label={t('follows.unfollowLabel', { title: follow.title })}
          onClick={() => {
            arm()
            // Not `mutate` with callbacks: the row may be gone by then, and they with it.
            unfollow.mutateAsync(follow.id).then(
              () => void toast(t('follows.unfollowed', { title: follow.title })),
              (error: unknown) => {
                disarm()
                toast.error(errorMessage(error))
              },
            )
          }}
          icon={<CircleMinusIcon aria-hidden />}
        >
          {t('follows.unfollow')}
        </ActionButton>
      </RowActions>
    </MotionRow>
  )
}

const NO_FOLLOWS: Follow[] = []

/** "Following": the member's follows of series, artists and labels, each with unfollow. */
function FollowingSection() {
  const { t } = useTranslation(['member', 'common'])
  const follows = useFollows()
  const errorMessage = useApiErrorMessage()
  const rows = useRows(follows.data ?? NO_FOLLOWS, ({ kind, titleId, id }) =>
    titleId ? `${kind}-${titleId}` : id,
  )

  return (
    <section aria-labelledby="following-heading" className="mt-12 flex flex-col gap-2">
      <div className="flex flex-col gap-0.5">
        <h2
          id="following-heading"
          className="type-display flex items-center gap-2 text-xl font-bold text-text"
        >
          <RepeatIcon aria-hidden className="size-4 text-text-3" strokeWidth={1.75} />
          {t('follows.title')}
        </h2>
        <p className="text-sm text-text-3">{t('follows.description')}</p>
      </div>
      {follows.isError && <ErrorNotice>{errorMessage(follows.error)}</ErrorNotice>}
      {follows.data && rows.length === 0 && (
        <p className="py-3 text-sm text-text-2">{t('follows.empty')}</p>
      )}
      {rows.length > 0 && (
        <ul className="mt-1 border-t border-line">
          {rows.map(({ key, item, motion }) => (
            <FollowRow key={key} follow={item} motion={motion} />
          ))}
        </ul>
      )}
    </section>
  )
}

/** A placeholder in the rows' shape while the list loads. */
function RowsSkeleton() {
  const { t } = useTranslation('common')
  return (
    <ul aria-busy aria-label={t('status.loading')} className="mt-9 border-t border-line">
      {[0, 1, 2].map((i) => (
        <li key={i} className="flex items-center gap-3.5 border-b border-line py-4 md:gap-5">
          <Skeleton className="h-18 w-12 shrink-0 rounded-card" />
          <div className="flex flex-1 flex-col gap-2.5">
            <Skeleton className="h-5 w-48 max-w-full" />
            <Skeleton className="h-4 w-64 max-w-full" />
          </div>
        </li>
      ))}
    </ul>
  )
}

/** One row of filter chips: toggle buttons in a labelled group, each with its count. */
function ChipGroup<V extends string>({
  label,
  options,
  value,
  onChange,
}: {
  label: string
  options: { value: V; label: string; count: number; dot?: RequestCategory }[]
  value: V
  onChange: (next: V) => void
}) {
  return (
    <div
      role="group"
      aria-label={label}
      data-marker-row
      className="isolate -mx-1 flex flex-wrap gap-1 px-1 py-0.5"
    >
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          aria-pressed={value === option.value}
          onClick={() => onChange(option.value)}
          className={cn(
            'relative flex h-8 shrink-0 cursor-pointer items-center gap-2 rounded-full px-3.5 text-sm font-medium whitespace-nowrap text-text-2 transition-colors hover:text-text max-lg:h-11',
            value === option.value ? 'text-text' : 'hover:bg-night-1',
          )}
        >
          {value === option.value && <Marker />}
          {option.dot && <CategoryDot category={option.dot} />}
          {option.label}
          <span className="type-data text-xs text-text-3">{option.count}</span>
        </button>
      ))}
    </div>
  )
}

/**
 * Movies, series and music the member asked for. Private requests are not here: they live in the
 * private area under `/private/requests`.
 */
export default function RequestsPage() {
  const { t } = useTranslation(['member', 'common'])
  const [showHidden, setShowHidden] = useState(false)
  const [cancelling, setCancelling] = useState<MyRequest | null>(null)
  const requests = useMyRequests(showHidden)
  const errorMessage = useApiErrorMessage()
  const toggleId = useId()

  return (
    <div className="max-w-6xl">
      <PageHeader
        variant="member"
        title={t('requests.title')}
        description={t('requests.description')}
      />
      <AllRequests
        requests={requests}
        errorMessage={errorMessage}
        showHidden={showHidden}
        onCancel={setCancelling}
        tools={
          <label
            htmlFor={toggleId}
            className="flex items-center gap-2 text-sm text-text-2 max-lg:min-h-11"
          >
            <Switch id={toggleId} checked={showHidden} onCheckedChange={setShowHidden} />
            {t('requests.showHidden')}
          </label>
        }
      />
      <CancelDialog request={cancelling} onClose={() => setCancelling(null)} />
      {/* Below the list: added once the list is there, so it never pushes it down (CLS). */}
      {!requests.isPending && (
        <>
          <MissingAlbums className="mt-12" />
          <FollowingSection />
        </>
      )}
    </div>
  )
}

/** The page's sections in order; "Closed" starts collapsed. */
const PHASES: RequestGroup[] = ['active', 'waiting', 'ready', 'closed']

const CATEGORY = z.enum(['all', ...REQUEST_CATEGORIES])

/** One phase: its heading with the count, a line on what it means, its rows. */
function PhaseSection({
  group,
  motion,
  count,
  open,
  instant = false,
  onToggle,
  children,
}: {
  group: RequestGroup
  motion: RowMotion
  count: number
  /** Closed only: whether its rows show. */
  open: boolean
  /** Not the toggle opened it, but a jump that needs its full height at once. */
  instant?: boolean
  onToggle?: () => void
  children: ReactNode
}) {
  const { t } = useTranslation('member')
  const id = `requests-${group}`
  const label = (
    <>
      {t(`requests.groups.${group}.title`)}
      <span className="sr-only">, </span>
      <span className="type-data rounded-full bg-night-2 px-2 py-0.5 text-xs font-medium text-text-2">
        {count}
      </span>
    </>
  )
  return (
    <MotionRow
      as="section"
      motion={motion}
      id={id}
      aria-labelledby={`${id}-heading`}
      className="mt-9 scroll-mt-6"
    >
      <h2
        id={`${id}-heading`}
        tabIndex={onToggle ? undefined : -1}
        className="type-display flex items-center gap-2.5 rounded-control text-xl font-extrabold text-text ring-polaris ring-offset-4 ring-offset-night-0 focus:outline-none focus-visible:ring-2"
      >
        {onToggle ? (
          <button
            type="button"
            data-jump-target
            aria-expanded={open}
            aria-controls={open ? `${id}-rows` : undefined}
            onClick={onToggle}
            className="flex cursor-pointer items-center gap-2.5 rounded-control max-lg:min-h-11"
          >
            {label}
            <ChevronDownIcon
              aria-hidden
              className={cn(
                'size-4.5 text-text-3 motion-safe:transition-transform motion-safe:duration-(--dur-2)',
                open && 'rotate-180',
              )}
            />
          </button>
        ) : (
          label
        )}
      </h2>
      <p className="mt-1 text-sm text-text-3">{t(`requests.groups.${group}.lead`)}</p>
      <Disclosure open={open} instant={instant}>
        <ul id={`${id}-rows`} className="mt-3 border-t border-line">
          {children}
        </ul>
      </Disclosure>
    </MotionRow>
  )
}

/**
 * Movies, series and music, grouped by phase: on its way, waiting for approval, ready,
 * then the closed ones collapsed; jump links with counts on top. The category lives in the URL
 * (`?category=`); `?request=` marks the row a notification points to and opens "Closed" for it.
 */
function AllRequests({
  requests,
  errorMessage,
  showHidden,
  onCancel,
  tools,
}: {
  requests: ReturnType<typeof useMyRequests>
  errorMessage: (error: unknown) => string
  showHidden: boolean
  onCancel: (request: MyRequest) => void
  /** The page's own controls (Show hidden), beside the category filter. */
  tools: ReactNode
}) {
  const { t } = useTranslation(['member', 'common'])
  const [category, setCategory] = useUrlState('category', CATEGORY, 'all')
  const highlight = useRowHighlight()
  const all = requests.data ?? []
  const shown = shownRequests(all, { state: 'all', category })
  const categories = requestCategories(all)
  const byGroup = (group: RequestGroup) => shown.filter((r) => requestGroup(r.state) === group)
  const highlightedClosed = shown.some(
    (r) => r.id === highlight.id && requestGroup(r.state) === 'closed',
  )
  // Untouched, "Closed" opens for a closed request a notification points to; then the toggle
  // decides.
  const [closedChoice, setClosedOpen] = useState<boolean | null>(null)
  const openClosed = closedChoice ?? highlightedClosed
  // The toggle was the last to change it: only then it moves.
  const [toggled, setToggled] = useState(false)
  // One that goes to another phase leaves the one and opens its place in the other.
  const rows = useRows(shown, (r) => `${requestGroup(r.state)}-${r.id}`, {
    scope: `${category} ${showHidden} ${requests.data !== undefined}`,
    opens: (r, before) => before.some(({ id }) => id === r.id),
  })
  // A jump link: open "Closed" first if needed, then scroll its section into view and move
  // focus there.
  const jumpTo = (group: RequestGroup) => {
    if (group === 'closed') {
      flushSync(() => {
        setToggled(false)
        setClosedOpen(true)
      })
    }
    const section = document.getElementById(`requests-${group}`)
    section?.scrollIntoView?.({ block: 'start', behavior: scrollBehavior() })
    section
      ?.querySelector<HTMLElement>('[data-jump-target], h2[tabindex]')
      ?.focus({ preventScroll: true })
  }

  return (
    <>
      {all.length > 0 && (
        <div className="mb-1 flex flex-wrap items-center justify-between gap-3">
          {categories.length > 1 ? (
            <ChipGroup<RequestCategory | 'all'>
              label={t('requests.filters.category')}
              value={category}
              onChange={setCategory}
              options={[
                {
                  value: 'all' as const,
                  label: t('requests.filters.allCategories'),
                  count: all.length,
                },
                ...categories.map((value) => ({
                  value,
                  label: t(`categories.${value}`),
                  count: all.filter((r) => r.category === value).length,
                  dot: value,
                })),
              ]}
            />
          ) : (
            <span />
          )}
          {tools}
        </div>
      )}
      {all.length === 0 && <div className="mb-1 flex justify-end">{tools}</div>}
      {requests.isError && (
        <QueryError
          message={errorMessage(requests.error)}
          onRetry={() => void requests.refetch()}
        />
      )}
      {requests.isPending && <RowsSkeleton />}
      {requests.data?.length === 0 && (
        <EmptyState
          icon={InboxIcon}
          title={t('requests.emptyTitle')}
          description={t('requests.emptyDescription')}
          action={
            <Button asChild>
              <Link to="/">{t('requests.toDiscover')}</Link>
            </Button>
          }
        />
      )}
      {all.length > 0 && shown.length === 0 && (
        <EmptyState
          icon={FilterXIcon}
          title={t('requests.filters.noneTitle')}
          description={t('requests.filters.noneDescription')}
          action={
            <Button onClick={() => setCategory('all')}>{t('requests.filters.showAll')}</Button>
          }
        />
      )}
      {shown.length > 0 && (
        <>
          <nav
            aria-label={t('requests.jumpLabel')}
            className="-mx-4 mt-4 flex gap-2 overflow-x-auto px-4 py-1 [scrollbar-width:none] sm:mx-0 sm:flex-wrap sm:px-0"
          >
            {PHASES.filter((g) => byGroup(g).length > 0).map((group) => (
              <a
                key={group}
                href={`#requests-${group}`}
                onClick={(event) => {
                  event.preventDefault()
                  jumpTo(group)
                }}
                className="inline-flex h-8.5 shrink-0 items-center gap-1.5 rounded-full border border-line bg-night-1 px-3.5 text-sm whitespace-nowrap text-text-2 transition-colors duration-(--dur-1) hover:border-text-3 hover:text-text max-lg:h-11"
              >
                <span className="type-data font-semibold text-text">{byGroup(group).length}</span>{' '}
                {t(`requests.groups.${group}.jump`)}
              </a>
            ))}
          </nav>
          {PHASES.map((group) => {
            const here = rows.filter(({ item }) => requestGroup(item.state) === group)
            if (here.length === 0) return null
            const motion = commonMotion(here)
            const closed = group === 'closed'
            return (
              <PhaseSection
                key={group}
                group={group}
                motion={motion}
                count={byGroup(group).length}
                open={closed ? openClosed : true}
                instant={!toggled}
                onToggle={
                  closed
                    ? () => {
                        setToggled(true)
                        setClosedOpen(!openClosed)
                      }
                    : undefined
                }
              >
                {here.map(({ key, item: request, motion: own }) => (
                  <RequestRow
                    key={key}
                    request={request}
                    // It opens with its section.
                    motion={motion === 'opening' ? 'still' : own}
                    group={group}
                    onCancel={onCancel}
                    highlighted={request.id === highlight.id}
                    focusNow={highlight.focusNow(request.id)}
                    onFocused={highlight.focused}
                  />
                ))}
              </PhaseSection>
            )
          })}
        </>
      )}
    </>
  )
}

import {
  ExternalLinkIcon,
  EyeIcon,
  EyeOffIcon,
  PlayIcon,
  RepeatIcon,
  Undo2Icon,
  XIcon,
} from 'lucide-react'
import { useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { z } from 'zod'

import {
  type MyRequest,
  useCancelRequest,
  useHideRequest,
  useWithdrawRequest,
} from '@/api/discover'
import { useApiErrorMessage } from '@/api/errors'
import { usePrivateRequests } from '@/api/private'
import { CategoryDot } from '@/components/CategoryDot'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Marker } from '@/components/Marker'
import { Cover } from '@/components/Poster'
import { PrivateFollowsSection } from '@/components/PrivateFollows'
import { QueryError } from '@/components/QueryError'
import { RowMenu, type RowMenuItem } from '@/components/RowMenu'
import { Skeleton } from '@/components/Skeleton'
import { StateChip } from '@/components/StateChip'
import { StatusChip } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { MotionRow } from '@/components/MotionRow'
import { waitingForApproval } from '@/lib/detail'
import { formatNumber } from '@/lib/format'
import { memberLines } from '@/lib/memberLine'
import { privateToast } from '@/lib/privateGate'
import { scenePath } from '@/lib/privateNav'
import {
  REQUEST_GROUPS,
  type RequestGroup,
  shownRequests,
  requestGroup,
} from '@/lib/requestFilters'
import { focusElement, useFocusNextOnRemoval } from '@/lib/returnFocus'
import { type RowMotion, useRows } from '@/lib/rows'
import { isThere, memberRequestState, stateWord, unitsState } from '@/lib/states'
import { useUrlState } from '@/lib/urlState'
import { cn } from '@/lib/utils'

/*
 * `/private/requests` and `/private/following`: the private category's requests and follows on
 * their own pages inside the area; they never appear under the general Requests. Copy is about
 * scenes, toasts are neutral and private.
 */

// The same state groups as the general Requests page: actionable first.
const FILTERS = ['all', ...REQUEST_GROUPS] as const
type Filter = 'all' | RequestGroup

function filterOf(request: MyRequest): RequestGroup {
  return requestGroup(request)
}

const ID = z.coerce.number().int().positive()

/** The private area's heading row (dot and title). */
function Heading({ title, description }: { title: string; description?: string }) {
  return (
    <div className="mb-8 flex flex-col gap-1.5">
      <h1
        tabIndex={-1}
        className="type-display flex items-center gap-3 text-3xl font-extrabold text-text outline-none sm:text-4xl"
      >
        <CategoryDot category="adult" className="size-2.5" />
        {title}
      </h1>
      {description && <p className="max-w-prose text-base text-text-2">{description}</p>}
    </div>
  )
}

/** Cancelling a scene request: scene copy, an alert dialog. */
function CancelDialog({ request, onClose }: { request: MyRequest | null; onClose: () => void }) {
  const { t } = useTranslation('member')
  const cancel = useCancelRequest()
  const errorMessage = useApiErrorMessage()
  return (
    <ConfirmDialog
      open={request !== null}
      onOpenChange={(open) => !open && !cancel.isPending && onClose()}
      title={t('privateRequests.cancelTitle')}
      description={t('privateRequests.cancelDescription')}
      confirmLabel={t('privateRequests.cancelConfirm')}
      pending={cancel.isPending}
      onConfirm={() =>
        request &&
        cancel.mutate(request.id, {
          onSuccess: () => {
            privateToast(t('privateRequests.cancelled'))
            onClose()
          },
          onError: (error) => privateToast(errorMessage(error), {}, 'error'),
        })
      }
    />
  )
}

function RequestRow({
  request,
  motion,
  onCancel,
  highlighted,
}: {
  request: MyRequest
  motion: RowMotion
  onCancel: (request: MyRequest) => void
  /** A notification pointed here (`?request=`): marked, scrolled to and focused once. */
  highlighted: boolean
}) {
  const { t } = useTranslation('member')
  const withdraw = useWithdrawRequest()
  const hide = useHideRequest()
  const errorMessage = useApiErrorMessage()
  const { ref, arm, disarm } = useFocusNextOnRemoval<HTMLElement>(undefined, motion === 'leaving')
  const path = request.titleId ? scenePath(request.titleId) : null
  const notifyError = (error: unknown) => privateToast(errorMessage(error), {}, 'error')
  const view = unitsState(request.items) ?? memberRequestState(request.state)
  const lines = memberLines(request.items, stateWord(view))
  const [opens, ...others] = isThere(view) ? request.openIn : []
  const title = useRef<HTMLAnchorElement>(null)
  useEffect(() => {
    if (!highlighted) return
    title.current?.scrollIntoView?.({ block: 'center' })
    title.current?.focus({ preventScroll: true })
  }, [highlighted])
  // Withdrawn, the row may stay as closed: the button is gone, so its title gets the focus.
  const withdrew = useRef(false)
  useEffect(() => {
    if (!withdrew.current) return
    withdrew.current = false
    disarm()
    if (document.activeElement !== document.body) return
    if (title.current) focusElement(title.current, { quiet: true })
  }, [request.state]) // eslint-disable-line react-hooks/exhaustive-deps
  const thumb = <Cover file={request.poster} title={request.title} sizes="168px" category="adult" />
  const takeBack = () => {
    arm()
    withdrew.current = true
    withdraw.mutate(request.id, {
      onSuccess: () => privateToast(t('privateRequests.withdrawn')),
      onError: (error) => {
        withdrew.current = false
        disarm()
        notifyError(error)
      },
    })
  }
  const toggleHidden = () => {
    arm()
    hide.mutate(
      { id: request.id, hidden: !request.hidden },
      {
        onSuccess: () => !request.hidden && privateToast(t('privateRequests.hidden')),
        onError: (error) => {
          disarm()
          notifyError(error)
        },
      },
    )
  }
  const menu: RowMenuItem[] = others.map((link) => ({
    label: t('private.openIn', { name: link.name }),
    icon: <ExternalLinkIcon aria-hidden />,
    href: link.url,
  }))
  if (waitingForApproval(request)) {
    menu.push({
      label: t('requests.withdraw'),
      icon: <Undo2Icon aria-hidden />,
      onSelect: takeBack,
    })
  } else if (request.canCancel) {
    menu.push({
      label: t('requests.cancel'),
      icon: <XIcon aria-hidden />,
      onSelect: () => onCancel(request),
    })
  }
  if (request.canHide) {
    menu.push({
      label: t(request.hidden ? 'requests.unhide' : 'requests.hide'),
      icon: request.hidden ? <EyeIcon aria-hidden /> : <EyeOffIcon aria-hidden />,
      onSelect: toggleHidden,
    })
  }
  return (
    <MotionRow
      ref={ref}
      motion={motion}
      data-highlighted={highlighted || undefined}
      className="grid data-[highlighted]:rounded-card data-[highlighted]:bg-night-1 data-[highlighted]:px-3 grid-cols-[7.5rem_minmax(0,1fr)_auto] items-start gap-4 py-5 sm:grid-cols-[10.5rem_minmax(0,1fr)_auto] sm:items-center sm:gap-5"
    >
      {path ? (
        <Link
          to={path}
          tabIndex={-1}
          aria-hidden
          className="block rounded-card ring-polaris ring-offset-2 ring-offset-night-0 hover:ring-2"
        >
          {thumb}
        </Link>
      ) : (
        thumb
      )}
      <div className="flex min-w-0 flex-col gap-1.5">
        <h2 className="type-display text-lg leading-snug font-bold text-text">
          {path ? (
            <Link
              ref={title}
              to={path}
              className="relative rounded-control underline-offset-4 after:absolute after:inset-x-0 after:-inset-y-3 hover:underline"
            >
              {request.title}
            </Link>
          ) : (
            request.title
          )}
        </h2>
        <p className="flex flex-wrap items-center gap-x-3 gap-y-1.5 text-sm text-text-3">
          <StateChip state={view} word />
          {request.follow && (
            <span className="flex items-center gap-1.5">
              <RepeatIcon aria-hidden className="size-3.5" strokeWidth={1.75} />
              {t('requests.foundByFollow')}
            </span>
          )}
          {request.hidden && <StatusChip tone="neutral">{t('requests.hiddenChip')}</StatusChip>}
        </p>
        {lines.map((line) => (
          <p key={line} className="text-sm text-text-2">
            {line}
          </p>
        ))}
        {request.rejectReason && (
          <p className="max-w-prose border-l-2 border-line pl-3 text-sm text-text-2">
            {t('requests.rejectReason', { reason: request.rejectReason })}
          </p>
        )}
        {request.revokeReason && (
          <p className="max-w-prose border-l-2 border-bad pl-3 text-sm text-text-2">
            {t('requests.revokeReason', { reason: request.revokeReason })}
          </p>
        )}
      </div>
      {/* Phone: the button below title and state, the menu at the right edge. */}
      <div className="flex items-center gap-1 empty:hidden max-sm:contents sm:justify-end">
        {opens && (
          <Button asChild size="sm" className="max-sm:col-start-2 max-sm:justify-self-start">
            <a
              href={opens.url}
              target="_blank"
              rel="noreferrer"
              aria-label={t('requests.openLabel', { title: request.title, service: opens.name })}
            >
              <PlayIcon aria-hidden className="fill-current" />
              {t('requests.open')}
            </a>
          </Button>
        )}
        {menu.length > 0 && (
          <div className="max-sm:col-start-3 max-sm:row-start-1 max-sm:-mr-2.5">
            <RowMenu
              label={t('requests.more', { title: request.title })}
              items={menu}
              busy={withdraw.isPending || hide.isPending}
            />
          </div>
        )}
      </div>
    </MotionRow>
  )
}

/** `/private/requests`: the member's scene requests, filtered by where they are (in the URL). */
export function PrivateRequestsPage() {
  const { t } = useTranslation(['member', 'common'])
  const [showHidden, setShowHidden] = useState(false)
  const [cancelling, setCancelling] = useState<MyRequest | null>(null)
  const [filter, setFilter] = useUrlState<Filter>('state', z.enum(FILTERS), 'all')
  const [highlight] = useUrlState('request', ID, 0)
  const requests = usePrivateRequests(showHidden)
  const errorMessage = useApiErrorMessage()
  const toggleId = useId()
  const all = requests.data ?? []
  const shown = shownRequests(all, { state: filter, category: 'all' })
  const rows = useRows(shown, ({ id }) => id, { scope: `${filter} ${showHidden}` })
  return (
    <>
      <Heading title={t('privateRequests.title')} description={t('privateRequests.description')} />
      <div className="mb-2 flex max-w-4xl flex-wrap items-center justify-between gap-3">
        <div
          role="group"
          aria-label={t('privateRequests.filterLabel')}
          data-marker-row
          className="isolate -mx-1 flex gap-1 overflow-x-auto px-1 py-1"
        >
          {FILTERS.map((value) => {
            const count =
              value === 'all' ? all.length : all.filter((r) => filterOf(r) === value).length
            return (
              <button
                key={value}
                type="button"
                aria-pressed={filter === value}
                onClick={() => setFilter(value)}
                className={cn(
                  'relative flex h-9 shrink-0 cursor-pointer items-center gap-2 rounded-full px-3.5 text-sm max-lg:h-11 font-medium whitespace-nowrap text-text-2 transition-colors duration-(--dur-1) hover:text-text',
                  filter === value ? 'text-text' : 'hover:bg-night-1',
                )}
              >
                {filter === value && <Marker />}
                {t(`requests.filters.states.${value}`)}
                {requests.data && (
                  <span className="type-data text-xs text-text-3">{formatNumber(count)}</span>
                )}
              </button>
            )
          })}
        </div>
        <label htmlFor={toggleId} className="flex items-center gap-2 text-sm text-text-2">
          <Switch id={toggleId} checked={showHidden} onCheckedChange={setShowHidden} />
          {t('requests.showHidden')}
        </label>
      </div>
      {requests.isError && (
        <QueryError
          message={errorMessage(requests.error)}
          onRetry={() => void requests.refetch()}
        />
      )}
      {requests.isPending && (
        <ul aria-busy className="flex max-w-4xl flex-col gap-5 py-5">
          {Array.from({ length: 3 }, (_, i) => (
            <li key={i} aria-hidden className="flex gap-5">
              <Skeleton className="aspect-video w-30 rounded-card sm:w-42" />
              <span className="flex flex-1 flex-col gap-2">
                <Skeleton className="h-5 w-1/2 rounded-full" />
                <Skeleton className="h-4 w-1/3 rounded-full" />
              </span>
            </li>
          ))}
        </ul>
      )}
      {requests.data && rows.length === 0 && (
        <div className="flex max-w-4xl flex-col items-start gap-4 rounded-card border border-dashed border-line px-5 py-8">
          <p className="text-base text-text-2">
            {all.length === 0 ? t('privateRequests.empty') : t('privateRequests.emptyFilter')}
          </p>
          <Button asChild variant="ghost" size="sm">
            <Link to="/private">{t('private.backToBrowsing')}</Link>
          </Button>
        </div>
      )}
      {rows.length > 0 && (
        <ul className="flex max-w-4xl flex-col divide-y divide-line">
          {rows.map(({ key, item: request, motion }) => (
            <RequestRow
              key={key}
              request={request}
              motion={motion}
              onCancel={setCancelling}
              highlighted={request.id === highlight}
            />
          ))}
        </ul>
      )}
      <CancelDialog request={cancelling} onClose={() => setCancelling(null)} />
    </>
  )
}

/** `/private/following`: performers and studios the member follows, with the weekly cap. */
export function PrivateFollowingPage() {
  const { t } = useTranslation('member')
  return (
    <>
      <Heading title={t('privateFollows.title')} description={t('privateFollows.description')} />
      <PrivateFollowsSection />
    </>
  )
}

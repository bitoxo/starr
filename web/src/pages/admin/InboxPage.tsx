import { CheckIcon, InboxIcon, RotateCwIcon, XIcon } from 'lucide-react'
import {
  type ReactNode,
  useEffect,
  useEffectEvent,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation } from 'react-router'
import { z } from 'zod'

import { useAcquisitionServices } from '@/api/acquisitionServices'
import { type AttentionItem, useAttention, useDropAttentionItems } from '@/api/attention'
import { useApiErrorMessage } from '@/api/errors'
import { type AdminRequest, refOf, useApproveRequests } from '@/api/requests'
import { ActionButton } from '@/components/ActionButton'
import { CategoryDot } from '@/components/CategoryDot'
import { Details, Disclosure } from '@/components/Disclosure'
import { EmptyState } from '@/components/EmptyState'
import { MotionRow } from '@/components/MotionRow'
import { QueryError } from '@/components/QueryError'
import { SelectionBar } from '@/components/SelectionBar'
import { Skeleton } from '@/components/Skeleton'
import { DESKTOP, useMediaQuery } from '@/components/shell/useSidebar'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { formatTime } from '@/lib/format'
import { byPlace, nextAfter, type Place, PLACES, requestKey } from '@/lib/inbox'
import { pressSubject } from '@/lib/pressGuard'
import { focusElement } from '@/lib/returnFocus'
import { commonMotion, type RowMotion, useRows } from '@/lib/rows'
import { useUrlState } from '@/lib/urlState'
import { cn } from '@/lib/utils'

import { useApprovalFeedback } from './approvals'
import { Fresh, More } from './inbox/albums'
import { ItemActions, ItemBody, ItemMore, ItemThumb, ItemWho } from './inbox/InboxItem'
import { hasDetails, ItemDetails } from './inbox/ItemDetails'
import { useCategoryLabel, useItemTitle, waitingAlbums } from './inbox/items'
import { Suggestions } from './inbox/Suggestions'
import { useActionError } from './inbox/useActionError'
import { focusRow, rowOf, useKeptFocus } from './inbox/useKeptFocus'
import { usePicks } from './inbox/usePicks'
import { LeavingLidarrLine } from './LeavingLidarr'
import { ReasonDialog } from './ReasonDialog'

/*
 * The admin Inbox, one column by what an entry wants: suggestions to accept together, what only the
 * admin knows, requests to approve, and what is stuck, paused or not set up. What is empty is not
 * there. Everything is answered in place; an arrow opens what few need, and links from the bell and
 * from mails (`?open=`) open it at their entry. The one count comes from the attention list and
 * drops at once when something is resolved; what settles itself is told below and does not count.
 */

/** Where focus goes once the page re-rendered after an action. */
type FocusTarget = { kind: 'row' | 'opened'; id: string } | { kind: 'heading' }

export default function InboxPage() {
  const { t } = useTranslation(['admin', 'common'])
  const attention = useAttention()
  const services = useAcquisitionServices()
  const errorMessage = useApiErrorMessage()
  const [linked, setLinked] = useUrlState('open', z.string(), '')
  const { key: visit } = useLocation()
  const drop = useDropAttentionItems()
  const heading = useRef<HTMLHeadingElement>(null)
  // Set by an action, used after the next render (no state: nothing to render for it).
  const pendingFocus = useRef<FocusTarget | null>(null)
  const [opened, setOpened] = useState<ReadonlySet<string>>(new Set())
  const items = attention.data?.items ?? []
  const total = attention.data?.total ?? 0
  // What Starr suggests depends on it, so the questions come with it and do not change place.
  const looks = services.data?.some((s) => s.role === 'adapter' && s.state !== 'paused') ?? true
  const pending =
    attention.isPending || (services.isPending && items.some((i) => i.albumQuestion != null))
  const picks = usePicks(pending ? undefined : attention.data?.items, looks)
  const places = byPlace(items, looks)
  const ordered = PLACES.flatMap((place) => places[place])
  const ready = !pending && !attention.isError

  useEffect(() => {
    const focus = pendingFocus.current
    if (!focus) return
    pendingFocus.current = null
    const row = focus.kind === 'heading' ? null : rowOf(focus.id)
    if (row) focusRow(row, focus.kind === 'opened' ? '[data-open-row], summary' : undefined)
    else if (heading.current) focusElement(heading.current)
  })

  useKeptFocus(places, heading)

  // A link leads to its entry, also if it is followed once more. If the entry comes later, the
  // focus stays where the admin has gone meanwhile.
  const there = ready && linked !== '' && items.some((i) => i.id === linked)
  const arrived = useRef<string | null>(null)
  const follow = useEffectEvent((now: boolean) => {
    setOpened((ids) => new Set([...ids, linked]))
    const active = document.activeElement
    if (now || !active || active === document.body || active === heading.current) {
      pendingFocus.current = { kind: 'opened', id: linked }
    }
  })
  useEffect(() => {
    if (!ready) return
    const now = arrived.current !== visit
    arrived.current = visit
    if (there) follow(now)
  }, [ready, there, visit])

  const toggle = (id: string) => {
    const open = opened.has(id)
    setOpened((ids) => {
      const next = new Set(ids)
      if (open) next.delete(id)
      else next.add(id)
      return next
    })
    if (open && id === linked) setLinked('')
  }

  const here = useRef(false)
  useLayoutEffect(() => {
    here.current = true
    return () => {
      here.current = false
    }
  }, [])

  /**
   * Items are done (one, or several together): out of the list at once. The focus moves on from
   * them; anywhere else the admin has put it there. `from`: the bar or button for several.
   */
  const resolvedMany = (ids: string[], from?: string) => {
    if (ids.length === 0) return
    const left = drop(ids)
    // Another page by now.
    if (!here.current) return
    if (ids.includes(linked)) setLinked('')
    const active = document.activeElement
    const at = active?.closest<HTMLElement>('[data-item]')?.dataset.item
    const moves =
      !active ||
      active === document.body ||
      (at !== undefined && ids.includes(at)) ||
      active.closest('[role="dialog"]') !== null ||
      (from === 'selection' && active.closest('[data-selection-bar]') !== null) ||
      (from !== undefined && active.closest(`[data-together="${from}"]`) !== null)
    if (!moves) return
    const stay = new Set(left.map(({ id }) => id))
    const gone = new Set([...ids, ...items.filter(({ id }) => !stay.has(id)).map(({ id }) => id)])
    const first = ids[0]
    const next = (first && nextAfter(ordered, first, gone)) ?? left[0]?.id
    pendingFocus.current = next ? { kind: 'row', id: next } : { kind: 'heading' }
  }

  const [refreshing, setRefreshing] = useState(false)
  const header = (
    <div className="mb-2 flex flex-wrap items-end gap-x-5 gap-y-3">
      <div className="flex flex-col gap-1">
        <h1
          ref={heading}
          tabIndex={-1}
          className="type-display text-2xl font-extrabold text-text outline-none"
        >
          {t('inbox.title')}
        </h1>
        {attention.data && (
          <p className="text-base text-text-2" aria-live="polite">
            {total > 0 ? t('inbox.summary', { count: total }) : t('inbox.summaryNone')}
          </p>
        )}
      </div>
      <span className="grow" />
      {attention.dataUpdatedAt > 0 && (
        <span className="flex items-center gap-2 text-sm text-text-3">
          <span>
            {t('inbox.updated', {
              time: formatTime(new Date(attention.dataUpdatedAt).toISOString()),
            })}
          </span>
          <ActionButton
            variant="ghost"
            size="icon"
            className="size-9"
            aria-label={t('inbox.refresh')}
            // Only when asked for: the list also reads itself anew.
            busy={refreshing}
            doing="loading"
            onClick={() => {
              setRefreshing(true)
              void attention.refetch().finally(() => setRefreshing(false))
            }}
            icon={<RotateCwIcon aria-hidden />}
          />
        </span>
      )}
    </div>
  )

  if (pending) {
    return (
      <>
        {header}
        <div aria-busy className="mt-6 flex flex-col gap-3">
          {[0, 1, 2].map((i) => (
            <Skeleton key={i} className="h-20 w-full rounded-panel" />
          ))}
        </div>
      </>
    )
  }
  if (attention.isError) {
    return (
      <>
        {header}
        <QueryError
          className="mt-6"
          message={t('inbox.loadFailed')}
          detail={errorMessage(attention.error)}
          onRetry={() => void attention.refetch()}
        />
      </>
    )
  }

  const shared = { looks, isOpen: (id: string) => opened.has(id), onToggle: toggle }
  return (
    <>
      {header}
      {linked !== '' && !items.some((i) => i.id === linked) && (
        <p role="status" className="mt-4 text-sm text-text-2">
          {t('inbox.openGone')}
        </p>
      )}
      {items.length === 0 && (
        <EmptyState
          className="mt-6"
          icon={InboxIcon}
          title={t('inbox.allClearTitle')}
          description={t('inbox.allClearDescription')}
          action={
            <Button asChild variant="ghost">
              <Link to="/admin/requests">{t('inbox.openRequests')}</Link>
            </Button>
          }
        />
      )}
      <Suggestions items={places.suggested} picks={picks} onResolved={resolvedMany} {...shared} />
      <Section
        place="yours"
        items={places.yours}
        isFresh={picks.isFresh}
        onResolved={resolvedMany}
        {...shared}
      />
      <Approvals
        items={places.approve}
        isFresh={picks.isFresh}
        onResolved={resolvedMany}
        {...shared}
      />
      <Section
        place="stuck"
        items={places.stuck}
        isFresh={picks.isFresh}
        onResolved={resolvedMany}
        {...shared}
      />
      <Section place="paused" items={places.paused} onResolved={resolvedMany} {...shared} />
      <Section place="setup" items={places.setup} onResolved={resolvedMany} {...shared} />
      {places.quiet.length > 0 && (
        <section aria-label={t('inbox.quiet')} className="mt-7 flex flex-col gap-2 px-1">
          {places.quiet.map((item) => (
            <QuietLine
              key={item.id}
              item={item}
              looks={looks}
              open={opened.has(item.id)}
              onToggle={(open) => {
                if (open !== opened.has(item.id)) toggle(item.id)
              }}
            />
          ))}
        </section>
      )}
      {attention.data.decidedThisWeek && <DecidedByStarr {...attention.data.decidedThisWeek} />}
      <LeavingLidarrLine />
    </>
  )
}

/** A fault that settles itself: one line that wants nothing, with the rest behind it. */
function QuietLine({
  item,
  looks,
  open,
  onToggle,
}: {
  item: AttentionItem
  looks: boolean
  open: boolean
  onToggle: (open: boolean) => void
}) {
  const { t } = useTranslation('admin')
  const title = useItemTitle(item)
  return (
    <div data-item={item.id}>
      <Details
        open={open}
        onToggle={onToggle}
        className="text-sm text-text-2"
        summaryClassName="w-fit max-lg:py-3 hover:text-text"
        summary={t('inbox.settles', { title })}
      >
        <div className="flex flex-col items-start gap-2 pt-2 pl-4">
          <ItemBody item={item} looks={looks} />
          <ItemMore item={item} />
          <ItemActions
            item={item}
            looks={looks}
            open={open}
            onToggle={() => onToggle(!open)}
            onResolved={() => undefined}
          />
        </div>
      </Details>
    </div>
  )
}

/** What Starr decided by itself: to look at, not to answer, so it does not count. */
function DecidedByStarr({ albums, replaced }: { albums: number; replaced: number }) {
  const { t } = useTranslation('admin')
  return (
    <section
      aria-label={t('inbox.decided.title')}
      className="mt-7 flex flex-wrap items-center gap-x-4 gap-y-1 px-1 text-sm text-text-2"
    >
      <p>
        {t('inbox.decided.text', { count: albums })}
        {replaced > 0 && ` ${t('inbox.decided.replaced', { count: replaced })}`}
      </p>
      <Button asChild size="sm" variant="ghost" className="-ml-3 sm:ml-0">
        <Link to="/admin/requests?decided=week" aria-label={t('inbox.decided.openLabel')}>
          {t('inbox.decided.open')}
        </Link>
      </Button>
    </section>
  )
}

interface Shared {
  looks: boolean
  isOpen: (id: string) => boolean
  onToggle: (id: string) => void
  onResolved: (ids: string[], from?: string) => void
}

/** The entries of one place, while there are some. */
function Section({
  place,
  items,
  isFresh,
  actions,
  above,
  select,
  onResolved,
  isOpen,
  onToggle,
  looks,
}: Shared & {
  place: Exclude<Place, 'suggested' | 'quiet'>
  items: AttentionItem[]
  isFresh?: (item: AttentionItem) => boolean
  /** For all of them, beside the heading. */
  actions?: ReactNode
  above?: ReactNode
  /** The box before a row, if it can be chosen with others. */
  select?: (item: AttentionItem) => ReactNode
}) {
  const { t } = useTranslation('admin')
  const id = `inbox-${place}`
  const rows = useRows(items, (item) => item.id)
  if (rows.length === 0) return null
  const empty = items.length === 0
  // All back again (undo while the last ones were leaving): the section opens with them.
  const returns = !empty && commonMotion(rows) === 'opening'
  return (
    <MotionRow
      as="section"
      motion={empty ? 'leaving' : returns ? 'opening' : 'still'}
      aria-labelledby={empty ? undefined : id}
      className="mt-7"
    >
      <div className="mb-2.5 flex min-h-9 flex-wrap items-center justify-between gap-x-3 gap-y-1">
        <h2
          id={empty ? undefined : id}
          className="type-display flex items-center gap-2.5 text-xl font-bold text-text"
        >
          {t(`inbox.places.${place}`)}
          <span
            aria-hidden
            className="type-data rounded-full border border-line bg-night-2 px-2 py-0.5 text-xs font-semibold text-text"
          >
            {items.length}
          </span>
          <span className="sr-only">{t('inbox.itemsCount', { count: items.length })}</span>
        </h2>
        {actions}
      </div>
      {above}
      <ul className="flex flex-col divide-y divide-line rounded-panel border border-line bg-night-1 max-md:gap-3 max-md:divide-y-0 max-md:border-0 max-md:bg-transparent">
        {rows.map(({ key, item, motion }) => (
          <Row
            key={key}
            place={place}
            item={item}
            looks={looks}
            // It opens with its section.
            motion={returns ? 'still' : motion}
            fresh={isFresh?.(item) ?? false}
            box={select?.(item)}
            open={isOpen(item.id)}
            onToggle={() => onToggle(item.id)}
            onResolved={(rid) => onResolved([rid])}
          />
        ))}
      </ul>
    </MotionRow>
  )
}

/** Requests that wait for a yes: one by one, several, or all the admin has seen. */
function Approvals({
  items,
  isFresh,
  ...shared
}: Shared & { items: AttentionItem[]; isFresh: (item: AttentionItem) => boolean }) {
  const { t } = useTranslation('admin')
  const { onResolved } = shared
  // As they were when ticked: one that a member adds to is another one.
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set())
  const approve = useApproveRequests()
  const feedback = useApprovalFeedback()
  const { error, clear, fail } = useActionError()
  // Only what the admin can see is approved together (never blind).
  const open = items.filter((i) => i.request != null && !i.request.redacted)
  const all = open.filter((i) => !isFresh(i)).slice(0, MOST)
  // The error belongs to the requests it came with.
  if (error && items.length === 0) clear()
  const approveAll = () => {
    clear()
    const requests = all.flatMap((i) => i.request ?? [])
    approve.mutateAsync(requests.map(refOf)).then(
      (result) => {
        onResolved([...result.decided, ...result.skipped].map(approvalId), 'approve')
        feedback(requests, result)
      },
      (e: unknown) => fail(e, null),
    )
  }
  return (
    <Section
      place="approve"
      items={items}
      isFresh={isFresh}
      {...shared}
      onResolved={(ids) => {
        const done = items.filter(({ id }) => ids.includes(id)).map(requestKey)
        setSelected((now) => new Set([...now].filter((key) => !done.includes(key))))
        onResolved(ids)
      }}
      actions={
        all.length > 1 && (
          <span data-together="approve" {...pressSubject(all.map(requestKey).join())}>
            <ActionButton
              size="sm"
              variant="ghost"
              busy={approve.isPending}
              onClick={approveAll}
              icon={<CheckIcon aria-hidden className="text-ok" />}
            >
              {t(all.length === items.length ? 'inbox.approveAll' : 'inbox.approveSome', {
                count: all.length,
              })}
            </ActionButton>
          </span>
        )
      }
      above={
        <>
          {error && (
            <p role="alert" className="mb-2 text-sm text-bad">
              {t('inbox.rowError', { message: error })}
            </p>
          )}
          <BulkBar
            items={open.filter((i) => selected.has(requestKey(i)))}
            onClear={() => setSelected(new Set())}
            onResolved={(ids) => {
              setSelected(new Set())
              onResolved(ids, 'selection')
            }}
          />
        </>
      }
      select={(item) =>
        open.length > 1 &&
        open.includes(item) && (
          <SelectBox
            item={item}
            selected={selected.has(requestKey(item))}
            onSelect={(on) =>
              setSelected((now) => {
                const next = new Set(now)
                if (on) next.add(requestKey(item))
                else next.delete(requestKey(item))
                return next
              })
            }
          />
        )
      }
    />
  )
}

/** What the server takes in one call. */
const MOST = 200

const approvalId = (requestId: number) => `approval:${requestId}`

function SelectBox({
  item,
  selected,
  onSelect,
}: {
  item: AttentionItem
  selected: boolean
  onSelect: (on: boolean) => void
}) {
  const { t } = useTranslation('admin')
  const title = useItemTitle(item)
  return (
    <Checkbox
      aria-label={t('inbox.select', { title })}
      checked={selected}
      onCheckedChange={(on) => onSelect(on === true)}
    />
  )
}

/** What to do with the chosen requests, while some are. */
function BulkBar({
  items,
  onClear,
  onResolved,
}: {
  items: AttentionItem[]
  onClear: () => void
  onResolved: (ids: string[]) => void
}) {
  const { t } = useTranslation('admin')
  const wide = useMediaQuery(DESKTOP)
  const approve = useApproveRequests()
  const feedback = useApprovalFeedback()
  const { error, clear, fail } = useActionError()
  const [declining, setDeclining] = useState<AdminRequest[] | null>(null)
  const requests = items.flatMap((i) => (i.request ? [i.request] : []))
  const count = items.length
  // The error belongs to the selection it came with.
  if (error && count === 0) clear()
  return (
    <>
      <SelectionBar
        open={count > 0}
        label={t('inbox.selected', { count })}
        count={count}
        clearLabel={t('inbox.clearSelection')}
        onClear={onClear}
        className="mb-3 rounded-panel"
        note={
          error && (
            <p role="alert" className="text-sm text-bad">
              {t('inbox.rowError', { message: error })}
            </p>
          )
        }
      >
        <ActionButton
          size="sm"
          variant="ghost"
          busy={approve.isPending}
          onClick={() => {
            clear()
            approve.mutateAsync(requests.map(refOf)).then(
              (result) => {
                onResolved([...result.decided, ...result.skipped].map(approvalId))
                feedback(requests, result)
              },
              (e: unknown) => fail(e, null),
            )
          }}
          icon={<CheckIcon aria-hidden className="text-ok" />}
        >
          {wide ? t('inbox.approveSelected') : t('requests.approveSelected', { count })}
        </ActionButton>
        <Button size="sm" variant="ghost" onClick={() => setDeclining(requests)}>
          <XIcon aria-hidden />
          {wide ? t('inbox.declineSelected') : t('requests.declineSelected', { count })}
        </Button>
      </SelectionBar>
      <ReasonDialog
        action="reject"
        requests={declining}
        onDone={(declined) => {
          const done = declining ?? []
          setDeclining(null)
          if (declined) onResolved(done.map((r) => approvalId(r.id)))
        }}
      />
    </>
  )
}

function Row({
  place,
  item,
  looks,
  motion,
  fresh,
  box,
  open,
  onToggle,
  onResolved,
}: {
  place: Place
  item: AttentionItem
  looks: boolean
  motion: RowMotion
  fresh: boolean
  box?: ReactNode
  open: boolean
  onToggle: () => void
  onResolved: (id: string) => void
}) {
  const title = useItemTitle(item)
  const detailsId = useId()
  // What is stuck counts, not since when: that is under the arrow.
  const dated = place === 'stuck'
  // The title of overdue checks says so itself.
  const since = dated && item.kind !== 'checks_overdue' && item.since != null
  const more = hasDetails(item) || since
  return (
    <MotionRow
      motion={motion}
      data-item={item.id}
      className={cn(
        'relative px-4 py-3.5',
        'max-md:rounded-panel max-md:border max-md:border-line max-md:bg-night-1 max-md:p-4',
      )}
    >
      <div className="flex items-center gap-2">
        {/* Thumb, who-and-when and actions are centred against the row; only the text block keeps
            its lines top-aligned inside (design README, "Rows"). */}
        <div
          className={cn(
            'flex min-w-0 flex-1 flex-wrap items-center gap-x-4 gap-y-3 md:[&>[data-actions]]:ml-auto md:[&>[data-actions]]:justify-end',
            // On phones in line with the text: what is stuck is read first.
            dated &&
              'max-md:gap-y-1 max-md:[&>[data-actions]]:ml-11 max-md:[&>[data-actions]]:flex max-md:[&>[data-actions]>*]:w-auto',
          )}
        >
          <div className="flex shrink-0 items-center gap-3">
            {box}
            <ItemThumb item={item} />
          </div>
          <div className={cn('min-w-0 flex-1 basis-48', more && 'max-md:pr-9')}>
            <ItemHeading item={item} title={title} fresh={fresh} />
            <div className="mt-1">
              <ItemBody item={item} looks={looks} />
            </div>
          </div>
          {!dated && (
            <div className="w-28 shrink-0 max-md:w-auto max-md:basis-full">
              <ItemWho item={item} />
            </div>
          )}
          <ItemActions
            item={item}
            looks={looks}
            open={open}
            onToggle={onToggle}
            onResolved={onResolved}
          />
        </div>
        {more ? (
          <More
            title={title}
            open={open}
            controls={detailsId}
            onToggle={onToggle}
            className="max-md:absolute max-md:top-2 max-md:right-2"
          />
        ) : (
          // The actions of all rows end at the same line.
          <span aria-hidden className="size-9 shrink-0 max-lg:size-11 max-md:hidden" />
        )}
      </div>
      {more && (
        <div id={detailsId}>
          <Disclosure open={open}>
            <ItemDetails
              item={item}
              looks={looks}
              dated={since}
              onResolved={() => onResolved(item.id)}
            />
          </Disclosure>
        </div>
      )}
    </MotionRow>
  )
}

function ItemHeading({
  item,
  title,
  fresh,
}: {
  item: AttentionItem
  title: string
  fresh: boolean
}) {
  const category = useCategoryLabel()
  const c = item.request?.category ?? item.acquisition?.category ?? item.category?.category
  return (
    <p className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
      <span className="font-semibold break-words text-text">
        {(item.request && waitingAlbums(item.request)) || title}
      </span>
      {fresh && <Fresh />}
      {c && (
        <span className="inline-flex items-center gap-1.5 text-sm text-text-2">
          <CategoryDot category={c} />
          {category(c)}
        </span>
      )}
    </p>
  )
}

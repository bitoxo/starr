import { useIsMutating } from '@tanstack/react-query'
import {
  ArrowLeftIcon,
  CheckIcon,
  CircleCheckIcon,
  InboxIcon,
  RotateCwIcon,
  XIcon,
} from 'lucide-react'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'
import { z } from 'zod'

import {
  type AttentionItem,
  type AttentionSection,
  useAttention,
  useDropAttentionItems,
} from '@/api/attention'
import { useDismissAnalysisHint } from '@/api/audioAnalysis'
import { useApiErrorMessage } from '@/api/errors'
import { type AdminRequest, refOf, useApproveRequests } from '@/api/requests'
import { ActionButton } from '@/components/ActionButton'
import { CategoryDot } from '@/components/CategoryDot'
import { EmptyState } from '@/components/EmptyState'
import { MotionRow } from '@/components/MotionRow'
import { QueryError } from '@/components/QueryError'
import { SelectionBar } from '@/components/SelectionBar'
import { Skeleton } from '@/components/Skeleton'
import { JourneyCard } from '@/components/StatusJourney'
import { DESKTOP, useMediaQuery, WIDE } from '@/components/shell/useSidebar'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { bySection, inboxLink, nextAfter, SECTIONS } from '@/lib/attention'
import { formatDateTime, formatTime } from '@/lib/format'
import { albumTitles, onlyAlbum, useJourneyTitle } from '@/lib/journey'
import { pressSubject } from '@/lib/pressGuard'
import { focusElement } from '@/lib/returnFocus'
import { commonMotion, type RowMotion, useRows } from '@/lib/rows'
import { useUrlState } from '@/lib/urlState'
import { cn } from '@/lib/utils'

import { AdminDocsLink } from './AdminDocsLink'
import { useApprovalFeedback } from './approvals'
import { Actions } from './inbox/Actions'
import { ItemActions, ItemBody, ItemThumb, ItemWho, KindChip } from './inbox/InboxItem'
import { itemTopic, useCategoryLabel, useItemTitle } from './inbox/items'
import { useActionError } from './inbox/useActionError'
import { ReasonDialog } from './ReasonDialog'

/*
 * The admin Inbox, rows plus a detail panel: everything that needs an admin in four sections,
 * Decide · Fix · Paused · Setup, each with its count and empty ones folded into one "nothing
 * waiting" line. Rows act in place without gold; "Open" and bell links show the item's detail panel
 * (`?open=`) with exactly one gold action. At ≥ 1280 px the panel sits beside the sections, below
 * it replaces them with "Back to inbox". The one count comes from the attention list and drops at
 * once when something is resolved.
 */

/** Where focus goes once the page re-rendered after an action. */
type FocusTarget =
  | { kind: 'row'; id: string }
  | { kind: 'open'; id: string }
  | { kind: 'panel' }
  | { kind: 'heading' }

export default function InboxPage() {
  const { t } = useTranslation(['admin', 'common'])
  const attention = useAttention()
  const errorMessage = useApiErrorMessage()
  const [open, setOpen] = useUrlState('open', z.string(), '')
  const wide = useMediaQuery(WIDE)
  const drop = useDropAttentionItems()
  const heading = useRef<HTMLHeadingElement>(null)
  // Set by an action, used after the next render (no state: nothing to render for it).
  const pendingFocus = useRef<FocusTarget | null>(null)
  // The next panel opens by itself while the admin is at something else.
  const keepFocus = useRef(false)
  const items = attention.data?.items ?? []
  // The new list comes before the answer's feedback: until then the panel stays as it is. Any
  // change under way counts, which at worst keeps a settled entry a moment longer.
  const answering = useIsMutating() > 0
  const listed = items.find((i) => i.id === open) ?? null
  const [lastOpen, setLastOpen] = useState(listed)
  if (listed && listed !== lastOpen) setLastOpen(listed)
  const openItem = listed ?? (answering && lastOpen?.id === open ? lastOpen : null)
  const total = attention.data?.total ?? 0
  // What is open when an answer comes in, not when it was given; `null`: another page.
  const openNow = useRef<string | null>(null)
  useLayoutEffect(() => {
    openNow.current = open
    return () => {
      openNow.current = null
    }
  })

  useEffect(() => {
    const focus = pendingFocus.current
    if (!focus) return
    pendingFocus.current = null
    const row = (id: string, what: string) =>
      document.querySelector<HTMLElement>(`[data-item="${CSS.escape(id)}"] ${what}`)
    const target =
      focus.kind === 'heading'
        ? heading.current
        : focus.kind === 'panel'
          ? document.getElementById('inbox-detail-heading')
          : focus.kind === 'open'
            ? row(focus.id, '[data-open]')
            : row(focus.id, ':is(button:not([disabled]), a[href], input)')
    if (target) focusElement(target)
    else if (heading.current) focusElement(heading.current)
  })

  /**
   * Items are done (one, or a bulk action's): out of the list at once, selection and focus move on
   * past all of them, unless the admin has opened something else meanwhile.
   */
  const resolvedMany = (ids: string[]) => {
    if (ids.length === 0) return
    const left = drop(ids)
    const opened = openNow.current
    if (opened === null) return
    const isOpen = ids.includes(opened)
    const gone = new Set([
      ...ids,
      ...items.filter((i) => !left.some(({ id }) => id === i.id)).map(({ id }) => id),
    ])
    const next =
      nextAfter(items, isOpen ? opened : ids[0], gone) ??
      // What came in meanwhile.
      left[0]?.id
    // The focus moves on from what is done; anywhere else the admin has put it there.
    const active = document.activeElement
    const place = active?.closest<HTMLElement>('[data-item], [data-press-subject]')
    const at = place?.dataset.item ?? place?.dataset.pressSubject
    const moves =
      !active ||
      active === document.body ||
      (at !== undefined && ids.includes(at)) ||
      active.closest('[role="dialog"], [data-selection-bar]') !== null
    if (isOpen) setOpen(next ?? '')
    if (!moves) keepFocus.current = isOpen && next !== undefined
    else if (!next) pendingFocus.current = { kind: 'heading' }
    else pendingFocus.current = isOpen ? { kind: 'panel' } : { kind: 'row', id: next }
  }
  const resolved = (id: string) => resolvedMany([id])

  const closePanel = () => {
    const id = open
    setOpen('')
    pendingFocus.current = { kind: 'open', id }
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

  if (attention.isPending) {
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

  const panel = openItem && (
    <DetailPanel
      // Nothing begun for one item carries over to the next.
      key={openItem.id}
      item={openItem}
      narrow={!wide}
      onOpened={(title) => {
        if (!keepFocus.current) focusElement(title)
        keepFocus.current = false
      }}
      onBack={closePanel}
      onResolved={resolved}
    />
  )
  const gone = open !== '' && !openItem
  const sections = (
    <div className="flex flex-col">
      {gone && (
        <p role="status" className="mt-4 text-sm text-text-2">
          {t('inbox.openGone')}
        </p>
      )}
      {items.length === 0 ? (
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
      ) : (
        <Sections items={items} openId={open} onResolved={resolved} onResolvedMany={resolvedMany} />
      )}
      {attention.data.decidedThisWeek && <DecidedByStarr {...attention.data.decidedThisWeek} />}
      {attention.data.soundAnalysisHint && (
        <SoundAnalysisHint onDismissed={() => heading.current && focusElement(heading.current)} />
      )}
    </div>
  )

  return (
    <>
      {header}
      {openItem && !wide ? (
        panel
      ) : openItem ? (
        <div className="grid grid-cols-[minmax(0,1fr)_minmax(22rem,26rem)] items-start gap-6">
          {sections}
          <div className="sticky top-[calc(var(--header-room)+--spacing(4))] mt-6">{panel}</div>
        </div>
      ) : (
        sections
      )}
    </>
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

/**
 * An invitation, below everything that needs someone: it has no state, no count and no gold, so it
 * never looks like something is broken.
 */
function SoundAnalysisHint({ onDismissed }: { onDismissed: () => void }) {
  const { t } = useTranslation('admin')
  const dismiss = useDismissAnalysisHint()
  const errorMessage = useApiErrorMessage()
  return (
    <section
      aria-labelledby="inbox-sound-analysis"
      className="mt-7 flex flex-wrap items-center gap-x-6 gap-y-3 rounded-panel border border-line px-4 py-3.5"
    >
      <div className="min-w-0 flex-1 basis-80">
        <h2 id="inbox-sound-analysis" className="text-base font-semibold text-text">
          {t('inbox.soundAnalysis.title')}
        </h2>
        <p className="mt-1 max-w-prose text-sm text-text-2">{t('inbox.soundAnalysis.text')}</p>
      </div>
      <Actions>
        <Button asChild size="sm" variant="ghost">
          <Link to="/admin/media/categories/music?section=mixes">
            {t('inbox.soundAnalysis.open')}
          </Link>
        </Button>
        <ActionButton
          size="sm"
          variant="ghost"
          busy={dismiss.isPending}
          onClick={() => {
            // Not `mutate` with callbacks: by then this hint is gone, and they with it.
            void dismiss.mutateAsync().then(
              () => {
                onDismissed()
                toast(t('inbox.soundAnalysis.dismissed'))
              },
              (error: unknown) => toast.error(errorMessage(error)),
            )
          }}
        >
          {t('inbox.soundAnalysis.dismiss')}
        </ActionButton>
      </Actions>
    </section>
  )
}

function Sections({
  items,
  openId,
  onResolved,
  onResolvedMany,
}: {
  items: AttentionItem[]
  openId: string
  onResolved: (id: string) => void
  onResolvedMany: (ids: string[]) => void
}) {
  const groups = bySection(items)
  return (
    <>
      {SECTIONS.map((section) => (
        <Section
          key={section}
          section={section}
          items={groups[section]}
          openId={openId}
          onResolved={onResolved}
          onResolvedMany={onResolvedMany}
        />
      ))}
    </>
  )
}

function Section({
  section,
  items,
  openId,
  onResolved,
  onResolvedMany,
}: {
  section: AttentionSection
  items: AttentionItem[]
  openId: string
  onResolved: (id: string) => void
  onResolvedMany: (ids: string[]) => void
}) {
  const { t } = useTranslation('admin')
  const id = `inbox-${section}`
  const [selected, setSelected] = useState<Set<string>>(new Set())
  const rows = useRows(items, (item) => item.id)
  const empty = items.length === 0
  // All back again (undo while the last ones were leaving): the section opens with them.
  const returns = !empty && commonMotion(rows) === 'opening'
  // The line takes the place of the section while its last rows go, and gives it back.
  const nothing = (empty || returns) && (
    <MotionRow
      as="section"
      motion={returns ? 'leaving' : rows.length > 0 ? 'opening' : 'still'}
      aria-labelledby={returns ? undefined : id}
      className="mt-3.5 flex flex-wrap items-center gap-x-3 gap-y-1 rounded-panel border border-dashed border-line px-4 py-2.5"
    >
      <h2
        id={returns ? undefined : id}
        className="flex items-center gap-2 text-base font-semibold text-text-2"
      >
        <CircleCheckIcon aria-hidden className="size-4 text-ok" />
        {t(`inbox.sections.${section}`)}
      </h2>
      <p className="text-sm text-text-3">{t('inbox.nothingWaiting')}</p>
    </MotionRow>
  )
  // Only approvals the admin can see are chosen together (never blind).
  const selectable = (i: AttentionItem) =>
    section === 'decide' && i.request != null && !i.request.redacted
  const chosen = items.filter((i) => selectable(i) && selected.has(i.id))
  return (
    <>
      {rows.length > 0 && (
        <MotionRow
          as="section"
          motion={empty ? 'leaving' : returns ? 'opening' : 'still'}
          aria-labelledby={empty ? undefined : id}
          className="mt-7"
        >
          <div className="mb-2.5 flex flex-wrap items-baseline gap-x-3 gap-y-1">
            <h2
              id={empty ? undefined : id}
              className="type-display flex items-center gap-2.5 text-xl font-bold text-text"
            >
              {t(`inbox.sections.${section}`)}
              <span
                aria-hidden
                className="type-data rounded-full border border-line bg-night-2 px-2 py-0.5 text-xs font-semibold text-text"
              >
                {items.length}
              </span>
              <span className="sr-only">{t('inbox.itemsCount', { count: items.length })}</span>
            </h2>
            <p className="text-sm text-text-3">{t(`inbox.sectionHint.${section}`)}</p>
          </div>
          {section === 'decide' && (
            <BulkBar
              items={chosen}
              onClear={() => setSelected(new Set())}
              onResolved={(ids) => {
                setSelected(new Set())
                onResolvedMany(ids)
              }}
            />
          )}
          <ul className="flex flex-col divide-y divide-line rounded-panel border border-line bg-night-1 max-md:gap-3 max-md:divide-y-0 max-md:border-0 max-md:bg-transparent">
            {rows.map(({ key, item, motion }) => (
              <Row
                key={key}
                item={item}
                // It opens with its section.
                motion={returns ? 'still' : motion}
                current={item.id === openId}
                selectable={selectable(item)}
                selected={selected.has(item.id)}
                onSelect={(on) =>
                  setSelected((current) => {
                    const next = new Set(current)
                    if (on) next.add(item.id)
                    else next.delete(item.id)
                    return next
                  })
                }
                onResolved={(rid) => {
                  setSelected((current) => {
                    const next = new Set(current)
                    next.delete(rid)
                    return next
                  })
                  onResolved(rid)
                }}
              />
            ))}
          </ul>
        </MotionRow>
      )}
      {nothing}
    </>
  )
}

/** What to do with the chosen Decide rows, while some are. */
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
  const idOf = (requestId: number) => `approval:${requestId}`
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
                onResolved([...result.decided, ...result.skipped].map(idOf))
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
          if (declined) onResolved(done.map((r) => idOf(r.id)))
        }}
      />
    </>
  )
}

function Row({
  item,
  motion,
  current,
  selectable,
  selected,
  onSelect,
  onResolved,
}: {
  item: AttentionItem
  motion: RowMotion
  current: boolean
  selectable: boolean
  selected: boolean
  onSelect: (on: boolean) => void
  onResolved: (id: string) => void
}) {
  const { t } = useTranslation('admin')
  const title = useItemTitle(item)
  const openLink = (
    <Button asChild size="sm" variant="ghost">
      <Link
        to={inboxLink(item.id)}
        data-open
        aria-label={t('inbox.openLabel', { title })}
        aria-current={current || undefined}
      >
        {t('inbox.open')}
      </Link>
    </Button>
  )
  return (
    <MotionRow
      motion={motion}
      data-item={item.id}
      className={cn(
        // Thumb, who-and-when and actions are centred against the row; only the text block
        // keeps its lines top-aligned inside (design README, "Rows").
        'flex flex-wrap items-center gap-x-4 gap-y-3 px-4 py-3.5 md:[&>[data-actions]]:ml-auto md:[&>[data-actions]]:min-w-80 md:[&>[data-actions]]:justify-end',
        'max-md:rounded-panel max-md:border max-md:border-line max-md:bg-night-1 max-md:p-4',
        // With its reasons open a row is tall: the answers stay beside the question.
        item.albumQuestion && 'has-[[aria-expanded=true]]:items-start',
        (current || selected) && 'bg-night-2/50',
      )}
    >
      <div className="flex shrink-0 items-center gap-3">
        {selectable && (
          <Checkbox
            aria-label={t('inbox.select', { title })}
            checked={selected}
            onCheckedChange={(on) => onSelect(on === true)}
          />
        )}
        <ItemThumb item={item} />
      </div>
      <div className="min-w-0 flex-1 basis-48">
        <ItemHeading item={item} title={title} />
        <div className="mt-1">
          <ItemBody item={item} />
        </div>
      </div>
      <div className="w-36 shrink-0 max-md:w-auto max-md:basis-full">
        <ItemWho item={item} />
      </div>
      <ItemActions item={item} onResolved={onResolved} openLink={openLink} />
    </MotionRow>
  )
}

function ItemHeading({ item, title }: { item: AttentionItem; title: string }) {
  const category = useCategoryLabel()
  const c =
    item.request?.category ??
    item.acquisition?.category ??
    item.category?.category ??
    (item.albumQuestion && 'music')
  return (
    <p className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
      <span className="font-semibold break-words text-text">{title}</span>
      {c && (
        <span className="inline-flex items-center gap-1.5 text-sm text-text-2">
          <CategoryDot category={c} />
          {category(c)}
        </span>
      )}
    </p>
  )
}

/** The detail panel of one item: context, journey, technical details, one gold action. */
function DetailPanel({
  item,
  narrow,
  onOpened,
  onBack,
  onResolved,
}: {
  item: AttentionItem
  narrow: boolean
  /** It is there, with its heading. */
  onOpened: (heading: HTMLElement) => void
  onBack: () => void
  onResolved: (id: string) => void
}) {
  const { t } = useTranslation('admin')
  const title = useItemTitle(item)
  const category = useCategoryLabel()
  const journeyTitle = useJourneyTitle()
  const ref = useRef<HTMLHeadingElement>(null)
  const request = item.request
  const topic = itemTopic(item)
  // Once per entry: the panel is a new one for each.
  const opened = useRef(onOpened)
  useEffect(() => {
    if (ref.current) opened.current(ref.current)
  }, [])
  const facts: [string, string][] = []
  if (request) {
    facts.push([t('inbox.who.requestedBy'), request.member.displayName])
    facts.push([t('inbox.who.category'), category(request.category)])
    facts.push([t('inbox.who.requested'), formatDateTime(request.createdAt)])
  } else if (item.acquisition) {
    facts.push([t('inbox.who.source'), item.acquisition.serviceName ?? '–'])
    facts.push([t('inbox.who.category'), category(item.acquisition.category)])
  } else if (item.writes) {
    facts.push([t('inbox.who.service'), item.writes.serviceName])
  } else if (item.service) {
    facts.push([t('inbox.who.service'), item.service.serviceName])
  }
  if (item.since && !request) facts.push([t('inbox.who.since'), formatDateTime(item.since)])
  return (
    <section
      aria-labelledby="inbox-detail-heading"
      {...pressSubject(item.id)}
      className={cn(
        'flex flex-col gap-4 rounded-panel border border-line bg-night-1 p-5 sm:p-6',
        narrow && 'mt-4',
      )}
      onKeyDown={(e) => {
        if (e.key === 'Escape' && narrow) {
          e.stopPropagation()
          onBack()
        }
      }}
    >
      {narrow && (
        <Button variant="ghost" size="sm" className="-ml-2 self-start" onClick={onBack}>
          <ArrowLeftIcon aria-hidden />
          {t('inbox.back')}
        </Button>
      )}
      <div>
        <KindChip kind={item.kind} />
      </div>
      <div className="flex items-start gap-4">
        <ItemThumb item={item} large />
        <h2
          id="inbox-detail-heading"
          ref={ref}
          tabIndex={-1}
          className="type-display min-w-0 text-xl font-bold break-words text-text outline-none"
        >
          {title}
        </h2>
      </div>
      {request?.redacted ? (
        <p className="text-base text-text">{t('inbox.private.lead')}</p>
      ) : (
        <ItemBody item={item} />
      )}
      {topic && <AdminDocsLink topic={topic} className="-mt-2" />}
      {facts.length > 0 && (
        <dl className="grid grid-cols-[max-content_1fr] gap-x-5 gap-y-1.5 text-sm">
          {facts.map(([label, value]) => (
            <div key={label} className="contents">
              <dt className="text-text-3">{label}</dt>
              <dd className="text-text">{value}</dd>
            </div>
          ))}
        </dl>
      )}
      {request && !request.redacted && (
        <div className="rounded-card border border-line bg-night-0 p-4">
          <JourneyCard
            title={journeyTitle(request.title, request.kind, null, onlyAlbum(request.items)?.title)}
            units={request.items}
            albums={albumTitles(request.items)}
            listen={request.kind === 'podcast'}
            admin
          />
        </div>
      )}
      <div className="flex flex-wrap items-center gap-2 border-t border-line pt-4">
        <ItemActions item={item} primary onResolved={onResolved} />
      </div>
    </section>
  )
}

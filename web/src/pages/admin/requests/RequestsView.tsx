import { BanIcon, CheckIcon, EyeOffIcon, ScaleIcon, XIcon } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useSearchParams } from 'react-router'
import { toast } from 'sonner'
import { z } from 'zod'

import { useAttention } from '@/api/attention'
import { useApiErrorMessage } from '@/api/errors'
import {
  type AdminRequest,
  type CategoryName,
  type MusicShown,
  refOf,
  REQUEST_STATES,
  type RequestState,
  type RequestTitle,
  type RequestView,
  seasonLabel,
  type TitleRequest,
  useApproveRequests,
  useRequestTitles,
} from '@/api/requests'
import type { SorterDecisionKind } from '@/api/sorting'
import { ActionButton } from '@/components/ActionButton'
import { CategoryDot } from '@/components/CategoryDot'
import { type Column, DataTable } from '@/components/DataTable'
import { PosterThumb } from '@/components/PosterThumb'
import { ThumbSlot } from '@/components/RowCells'
import { Segmented } from '@/components/Segmented'
import { Button } from '@/components/ui/button'
import { Sheet, SheetContent } from '@/components/ui/sheet'
import { outcome } from '@/lib/albumStory'
import { formatAndList, formatDateTime, formatNumber, formatRelative } from '@/lib/format'
import { requestState, stateLabel } from '@/lib/states'
import { useDebounced } from '@/lib/useDebounced'
import { useUrlSort, useUrlState } from '@/lib/urlState'

import { useApprovalFeedback } from '../approvals'
import { useCategoryLabel } from '../inbox/items'
import { OpenAlbumsExport } from '../OpenAlbumsExport'
import { ReasonDialog } from '../ReasonDialog'
import { CATEGORIES, TitleCell } from './cells'
import { OpenedRequest } from './OpenedRequest'
import { DECIDED, type Decided, type Filters, MUSIC, RequestFilters } from './RequestFilters'
import { RequestStateCell } from './RequestStateCell'
import { canDecide, type Deciding, sameForAll, titleName, toDecide } from './titles'
import { useSearchText } from './useSearchText'

/*
 * Requests (admin): one row per title with everybody who asked, in four views that say who has to
 * act. Search, order and numbers are the server's, so they count what is beyond the page too. All
 * of it is in the URL; a link with a filter and no view means everything that matches.
 */

const VIEWS = ['needs_you', 'on_the_way', 'there', 'all'] as const satisfies RequestView[]
const COUNT = {
  needs_you: 'needsYou',
  on_the_way: 'onTheWay',
  there: 'there',
  all: 'all',
} as const satisfies Record<RequestView, string>
const PAGE = 200
/** The most the server sends; music is shown whole, as an export is of everything. */
const MOST = 5_000
const SORTS = ['title', 'member', 'requested'] as const

/** Starr decided something about the files by itself: to notice, not to answer. */
function DecidedMark({ kind }: { kind: SorterDecisionKind }) {
  const { t } = useTranslation('admin')
  const what =
    kind === 'replaced_old'
      ? 'replaced'
      : kind === 'files_left'
        ? 'left'
        : outcome(kind) === 'kept'
          ? 'kept'
          : outcome(kind) === 'returned'
            ? 'returned'
            : 'edition'
  const label = t('requests.decided.label', { what: t(`requests.decided.${what}`) })
  return (
    <span title={label} className="shrink-0 text-text-3">
      <ScaleIcon aria-hidden className="size-3.5" strokeWidth={1.75} />
      <span className="sr-only">{label}</span>
    </span>
  )
}

export function RequestsView() {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const feedback = useApprovalFeedback()
  const approve = useApproveRequests()
  const [, setParams] = useSearchParams()
  const [inUrl] = useUrlState<'' | RequestView>('view', z.enum(VIEWS), '')
  const [state] = useUrlState<string>('state', z.enum(REQUEST_STATES), '')
  const [category] = useUrlState<string>('category', z.enum(CATEGORIES), '')
  const [member] = useUrlState('member', z.coerce.number().int().positive(), 0)
  const [music] = useUrlState<'' | MusicShown>('music', z.enum(MUSIC), '')
  const [onlyDecided] = useUrlState<'' | Decided>('decided', z.enum(DECIDED), '')
  const [sort, setSort] = useUrlSort()
  const [open] = useUrlState('open', z.coerce.number().int().positive(), 0)
  const [album] = useUrlState('album', z.string(), '')
  const [query, setQuery] = useSearchText()
  const search = useDebounced(query.trim(), 250)
  // One choice in the page: a link with both means the albums.
  const decided = music ? '' : onlyDecided
  const filters: Filters = { state, category, member, music, decided }
  const filtered = query !== '' || Object.values(filters).some(Boolean)

  // Where the page opened, kept for the visit: answering the last question must not take the
  // admin to another view.
  const [landed, setLanded] = useState<RequestView>()
  const view = inUrl || (filtered ? 'all' : landed)
  const [limit, setLimit] = useState(PAGE)
  const list = useRequestTitles({
    view,
    search: search || undefined,
    state: (state || undefined) as RequestState | undefined,
    category: (category || undefined) as CategoryName | undefined,
    memberId: member || undefined,
    decided: decided || undefined,
    music: music || undefined,
    sort: SORTS.find((s) => s === sort?.column),
    descending: sort?.direction === 'desc',
    limit: music ? MOST : limit,
  })
  const { data } = list
  // Not what is still shown of a link the admin came from.
  if (!landed && !view && data && !list.isPlaceholderData) setLanded(data.view)
  const shown = view ?? data?.view
  const wishlist = useAttention().data?.wishlist ?? false
  const [selected, setSelected] = useState<Set<string | number>>(new Set())
  const [revoking, setRevoking] = useState<Deciding[] | null>(null)
  const [declining, setDeclining] = useState<Deciding[] | null>(null)

  const update = (patch: Record<string, string | number | undefined>, push = false) =>
    setParams(
      (current) => {
        const next = new URLSearchParams(current)
        for (const [key, value] of Object.entries(patch)) {
          if (value) next.set(key, String(value))
          else next.delete(key)
        }
        return next
      },
      { replace: !push },
    )
  const choose = (next: RequestView) => {
    setSelected(new Set())
    setLimit(PAGE)
    update({ view: next })
  }
  // A filter narrows the view one is in.
  const filter = (patch: Partial<Filters>) => {
    setLimit(PAGE)
    // Music is picked to see, or to take along, all of it.
    update({ ...patch, view: patch.music || patch.decided ? 'all' : shown })
  }
  const openTitle = (title: RequestTitle) => {
    const first = title.requests.find((r) =>
      r.request.items.some((i) => title.because.includes(i.id)),
    )
    update({ open: (first ?? title.requests[0])?.request.id, album: title.album?.id }, true)
  }

  const columns: Column<RequestTitle>[] = [
    {
      id: 'title',
      header: t('requests.columns.title'),
      sortValue: () => null,
      className: 'min-w-48',
      cell: (title) => {
        const [first] = title.requests
        if (!first) return null
        const { request } = first
        const seasons = title.requests.flatMap((r) => r.request.items.map((i) => i.season))
        return (
          <div>
            <TitleCell
              poster={request.poster}
              title={title.album?.title ?? request.title}
              year={title.album ? title.album.year : request.year}
              category={request.category}
              extra={title.album ? request.title : seasonLabel(distinct(seasons))}
              onOpen={() => openTitle(title)}
              openLabel={t('requests.openDetails', { title: titleName(title) })}
              mark={title.decided && <DecidedMark kind={title.decided.kind} />}
            />
            {title.requests.every((r) => r.request.hidden) && (
              <span className="mt-1 flex items-center gap-1 text-xs text-text-3">
                <EyeOffIcon aria-hidden className="size-3" strokeWidth={1.75} />
                {t('requests.hidden')}
              </span>
            )}
          </div>
        )
      },
    },
    {
      id: 'member',
      header: t('requests.columns.member'),
      sortValue: () => null,
      className: 'w-56 min-w-27 wrap-anywhere',
      cell: (title) => <Members requests={title.requests} />,
    },
    {
      id: 'state',
      header: t('requests.columns.state'),
      className: 'w-64',
      cell: (title) => <TitleState title={title} />,
    },
    {
      id: 'requested',
      header: t('requests.columns.requested'),
      sortValue: () => null,
      align: 'end',
      className: 'w-36',
      cell: (title) => {
        const at = title.requests[0]?.request.createdAt
        return (
          at && (
            <time
              dateTime={at}
              title={formatDateTime(at)}
              className="type-data text-sm text-text-2"
            >
              {formatRelative(at)}
            </time>
          )
        )
      },
    },
  ]

  const counts = data?.counts
  const elsewhere = filtered && shown !== 'all' ? (counts?.all ?? 0) : 0
  return (
    <>
      <Segmented<RequestView | ''>
        label={t('requests.views.label')}
        options={VIEWS}
        value={shown ?? ''}
        onChange={(next) => next && choose(next)}
        render={(one) =>
          one && (
            // A phone has no room beside the names for numbers of three digits.
            <span className="inline-flex items-baseline gap-1.5 max-sm:flex-col max-sm:items-center max-sm:gap-0 max-sm:leading-tight">
              {t(`requests.views.${one}`)}
              {counts && (
                <span className="type-data text-xs text-text-3">
                  {formatNumber(counts[COUNT[one]])}
                </span>
              )}
            </span>
          )
        }
      />
      <DataTable<RequestTitle>
        className="mt-4"
        label={t('requests.title')}
        columns={columns}
        rows={data?.titles}
        rowKey={(title) => title.key}
        loading={list.isPending}
        error={list.isError ? errorMessage(list.error) : null}
        onRetry={() => void list.refetch()}
        sort={sort}
        onSortChange={setSort}
        served={{
          total: counts && shown ? counts[COUNT[shown]] : 0,
          onMore: music || limit >= MOST ? undefined : () => setLimit(Math.min(limit + PAGE, MOST)),
          loading: list.isPlaceholderData,
        }}
        search={{
          label: t('requests.filters.search'),
          value: query,
          onChange: (value) => {
            setLimit(PAGE)
            setQuery(value, { view: shown })
          },
        }}
        filters={<RequestFilters filters={filters} wishlist={wishlist} onChange={filter} />}
        tools={music ? (titles) => <OpenAlbumsExport titles={titles} music={music} /> : undefined}
        card={(title) => <TitleCard title={title} onOpen={() => openTitle(title)} />}
        empty={
          elsewhere > 0 ? (
            <span className="flex flex-wrap items-center gap-x-3 gap-y-2">
              {t('requests.noMatchesHere')}
              <Button size="sm" onClick={() => choose('all')}>
                {t('requests.showAll', { count: elsewhere, total: formatNumber(elsewhere) })}
              </Button>
            </span>
          ) : filtered ? (
            t('requests.noMatchesDescription')
          ) : shown && shown !== 'all' ? (
            t(`requests.empty.${shown}`)
          ) : (
            t('requests.emptyDescription')
          )
        }
        selection={{
          selected,
          onChange: setSelected,
          // Neutral private rows are never decided blind.
          isSelectable: (title) => title.requests.some((r) => canDecide(r.request)),
          rowLabel: (title) => t('requests.select', { title: titleName(title) }),
          allLabel: t('requests.selectAll'),
          clearLabel: t('requests.clearSelection'),
          note: (chosen) => {
            // An approval has no dialog that says it.
            const besides = [...new Set(toDecide(chosen, 'pending').flatMap((r) => r.besides))]
            return (
              besides.length > 0 &&
              t('requests.approvesToo', {
                count: besides.length,
                names: formatAndList(besides),
              })
            )
          },
          bar: (chosen) => {
            const waiting = toDecide(chosen, 'pending')
            const revocable = toDecide(chosen, 'revoke')
            return (
              <>
                {waiting.length > 0 && (
                  <ActionButton
                    size="sm"
                    variant="ghost"
                    busy={approve.isPending}
                    onClick={() =>
                      approve.mutate(waiting.map(refOf), {
                        onSuccess: (result) => {
                          setSelected(new Set())
                          feedback(waiting, result)
                        },
                        onError: (e) => toast.error(errorMessage(e)),
                      })
                    }
                    icon={<CheckIcon aria-hidden className="text-ok" />}
                  >
                    {t('requests.approveSelected', { count: waiting.length })}
                  </ActionButton>
                )}
                {waiting.length > 0 && (
                  <Button size="sm" variant="ghost" onClick={() => setDeclining(waiting)}>
                    <XIcon aria-hidden />
                    {t('requests.declineSelected', { count: waiting.length })}
                  </Button>
                )}
                {revocable.length > 0 && (
                  <Button size="sm" variant="ghost" onClick={() => setRevoking(revocable)}>
                    <BanIcon aria-hidden />
                    {t('requests.revokeSelectedCount', { count: revocable.length })}
                  </Button>
                )}
              </>
            )
          },
        }}
      />

      <Sheet open={open > 0} onOpenChange={(o) => !o && update({ open: 0, album: '' })}>
        <SheetContent side="right" className="w-full max-w-xl overflow-y-auto sm:max-w-xl">
          {open > 0 && (
            <OpenedRequest
              key={`${open} ${album}`}
              id={open}
              album={album || null}
              onOpen={(next, of) => update({ open: next, album: of ?? '' }, true)}
              onRevoke={(one) => setRevoking([one])}
              onDecline={(one) => setDeclining([one])}
            />
          )}
        </SheetContent>
      </Sheet>
      <ReasonDialog
        action="revoke"
        requests={revoking}
        onDone={(done) => {
          setRevoking(null)
          if (done) setSelected(new Set())
        }}
      />
      <ReasonDialog
        action="reject"
        requests={declining}
        onDone={(done) => {
          setDeclining(null)
          if (done) setSelected(new Set())
        }}
      />
    </>
  )
}

const distinct = <T,>(values: T[]): T[] => [...new Set(values)]

/** The chip and its line, of what put the title into its view: once, however many asked. */
function TitleState({ title, className }: { title: RequestTitle; className?: string }) {
  const because = title.requests
    .map(({ request }) => ({
      ...request,
      items: request.items.filter((i) => title.because.includes(i.id)),
    }))
    .filter((r) => r.items.length > 0)
  const first = because[0] ?? title.requests[0]?.request
  if (!first) return null
  const request: AdminRequest = { ...first, items: sameForAll(because.flatMap((r) => r.items)) }
  return <RequestStateCell request={request} className={className} />
}

/** A row on a phone: all of it opens the request, which has the date and the links. */
function TitleCard({ title, onOpen }: { title: RequestTitle; onOpen: () => void }) {
  const { t } = useTranslation('admin')
  const categoryLabel = useCategoryLabel()
  const request = title.requests[0]?.request
  if (!request) return null
  const [first, ...others] = whoAsked(title.requests).all
  const seasons = title.requests.flatMap((r) => r.request.items.map((i) => i.season))
  const what = title.album ? request.title : categoryLabel(request.category)
  return (
    <div className="flex gap-3">
      <ThumbSlot size="table" aria-hidden>
        <PosterThumb
          file={request.poster}
          title={title.album?.title ?? request.title}
          category={request.category}
          fill
        />
      </ThumbSlot>
      <div className="flex min-w-0 flex-1 flex-col">
        <button
          type="button"
          onClick={onOpen}
          aria-label={t('requests.openDetails', { title: titleName(title) })}
          className="line-clamp-2 cursor-pointer text-left text-base leading-tight font-semibold break-words text-text after:absolute after:inset-0 after:rounded-card"
        >
          {title.album?.title ?? request.title}
        </button>
        <p className="mt-0.5 flex min-w-0 items-center gap-1.5 text-sm text-text-2">
          <CategoryDot category={request.category} />
          {/* A long artist gives way to who asked. */}
          <span className="min-w-8 shrink-[3] truncate">
            {[what, !title.album && request.year, seasonLabel(distinct(seasons))]
              .filter(Boolean)
              .join(' ')}
          </span>
          <span aria-hidden>·</span>
          <span className="min-w-12 truncate">{first?.member.displayName}</span>
          {others.length > 0 && (
            <span className="shrink-0 text-text-3">
              <span aria-hidden>+{formatNumber(others.length)}</span>
              <span className="sr-only">{others.map((r) => r.member.displayName).join(', ')}</span>
            </span>
          )}
          {title.decided && <DecidedMark kind={title.decided.kind} />}
        </p>
        <TitleState title={title} className="mt-2 flex-row flex-wrap items-center gap-x-2" />
      </div>
    </div>
  )
}

/** So many members a row names. */
const NAMED = 3

/** Who asked, each once; of somebody who asked again, the request that counts. */
function whoAsked(requests: TitleRequest[]) {
  const members = new Map<number, AdminRequest>()
  for (const { request } of requests) {
    const before = members.get(request.member.id)
    if (!before || (!before.canRevoke && request.canRevoke)) {
      members.set(request.member.id, request)
    }
  }
  const all = [...members.values()]
  return { all, named: all.length > NAMED ? all.slice(0, NAMED - 1) : all }
}

function Members({ requests }: { requests: TitleRequest[] }) {
  const { t } = useTranslation('admin')
  const { all, named } = whoAsked(requests)
  const wanted = all.some((r) => r.canRevoke)
  return (
    <span className="flex flex-wrap items-baseline gap-x-1 max-md:justify-end">
      {named.map((request, index) => {
        const { member, redacted } = request
        const comma = index < named.length - 1 && ','
        return redacted ? (
          <span key={member.id} className="text-text-2">
            {member.displayName}
          </span>
        ) : (
          <span key={member.id} className="inline-flex items-center">
            <Link
              to={`/admin/people/members/${member.id}`}
              title={member.username}
              className="text-text hover:underline max-md:inline-flex max-md:items-center"
              aria-label={t('requests.openMember', { name: member.displayName })}
            >
              {member.displayName}
            </Link>
            {/* Beside others who still want it; alone, the chip says it. */}
            {wanted && !request.canRevoke && request.items[0] && (
              <span className="ml-1 text-text-3">
                ({stateLabel(requestState(request.items[0].state))})
              </span>
            )}
            {comma}
          </span>
        )
      })}
      {all.length > named.length && (
        <span
          className="text-text-3"
          title={all
            .slice(named.length)
            .map((r) => r.member.displayName)
            .join(', ')}
        >
          {t('decisions.why.more', { count: all.length - named.length })}
          <span className="sr-only">
            :{' '}
            {all
              .slice(named.length)
              .map((r) => r.member.displayName)
              .join(', ')}
          </span>
        </span>
      )}
    </span>
  )
}

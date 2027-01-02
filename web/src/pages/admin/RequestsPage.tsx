import { RotateCwIcon } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation } from 'react-router'
import { toast } from 'sonner'
import { z } from 'zod'

import type { MediaKind } from '@/api/discover'
import { useApiErrorMessage } from '@/api/errors'
import {
  ACQUISITION_STATES,
  seasonLabel,
  useAcquisitions,
  useRetryAcquisition,
  type Acquisition,
  type AcquisitionState,
} from '@/api/requests'
import { ActionButton } from '@/components/ActionButton'
import { PageHeader } from '@/components/AppShell'
import { type Column, DataTable } from '@/components/DataTable'
import { PosterThumb } from '@/components/PosterThumb'
import { AcquisitionStateChip, ProgressBar } from '@/components/RequestStatus'
import { Segmented } from '@/components/Segmented'
import { JourneyCard } from '@/components/StatusJourney'
import { Sheet, SheetContent, SheetDescription, SheetTitle } from '@/components/ui/sheet'
import { useStackedTable } from '@/components/useStackedTable'
import { inboxLink } from '@/lib/attention'
import { formatDateTime, formatRelative } from '@/lib/format'
import { useJourneyTitle } from '@/lib/journey'
import { acquisitionState, focusStep, stateLabel } from '@/lib/states'
import { useUrlSort, useUrlState } from '@/lib/urlState'

import { useFailureText, useTranslatedFailures } from './failureText'
import {
  Fact,
  FilterSelect,
  fullTitle,
  Reason,
  retryLine,
  Section,
  TitleCell,
} from './requests/cells'
import { RequestsView } from './requests/RequestsView'
import { useSearchText } from './requests/useSearchText'

/*
 * Requests and Downloads, two routes of one page. Requests are in `requests/`; Downloads is here,
 * on the shared DataTable with search, filters, sort and the count in the URL. Search text is kept
 * in the URL only while the private category is locked, so no private term lands in a URL outside
 * `/private`.
 */

/** What an acquisition's title is: the movie, the season's series or the album's artist. */
function acquisitionKind(acquisition: Acquisition): MediaKind {
  if (acquisition.category === 'podcasts') return 'podcast'
  if (acquisition.album) return 'artist'
  return acquisition.season != null ? 'series' : 'movie'
}

export default function RequestsPage() {
  const { t } = useTranslation(['admin', 'common'])
  // Requests and Downloads are two routes of the same page.
  const downloads = useLocation().pathname === '/admin/downloads'
  return (
    <>
      <PageHeader
        variant="admin"
        title={downloads ? t('requests.downloadsTitle') : t('requests.title')}
        description={downloads ? t('requests.downloadsDescription') : t('requests.description')}
      />
      {downloads ? <AcquisitionsView /> : <RequestsView />}
    </>
  )
}

/** Downloads that need someone: held at a paused source, failed, stuck, or not found for a week. */
const SHOW = ['all', 'attention', 'held', 'failed', 'stuck', 'not_found'] as const
type Show = (typeof SHOW)[number]

function isStuck(a: Acquisition): boolean {
  return a.sourceMessage != null && (a.state === 'downloading' || a.state === 'submitted')
}

/** An album nothing was found for so far: how often and when it is searched. */
function notFoundOf(a: Acquisition) {
  return focusStep(a.journey)?.notFound
}

function shows(a: Acquisition, show: Show): boolean {
  switch (show) {
    case 'all':
      return true
    case 'held':
      return a.held
    case 'failed':
      return a.state === 'failed'
    case 'stuck':
      return isStuck(a)
    case 'attention':
      return a.held || a.state === 'failed' || isStuck(a) || notFoundOf(a)?.overdue === true
    case 'not_found':
      return notFoundOf(a)?.overdue === true
  }
}

function AcquisitionsView() {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const [state, setState] = useUrlState<string>('state', z.enum(ACQUISITION_STATES), '')
  const [show, setShow] = useUrlState<Show>('show', z.enum(SHOW), 'all')
  const [sort, setSort] = useUrlSort()
  const [open, setOpen] = useUrlState('open', z.coerce.number().int().positive(), 0)
  const [query, setQuery] = useSearchText()
  const acquisitions = useAcquisitions((state || undefined) as AcquisitionState | undefined)
  const list = acquisitions.data?.filter((a) => shows(a, show))
  const selected = acquisitions.data?.find((a) => a.id === open) ?? null

  const stacked = useStackedTable()
  const sourceOf = (a: Acquisition) => a.serviceName ?? t('acquisitions.sourceRemoved')
  const columns: Column<Acquisition>[] = [
    {
      id: 'title',
      header: t('acquisitions.columns.title'),
      sortValue: (a) => a.title,
      className: 'min-w-48',
      cell: (a) => (
        <TitleCell
          poster={a.poster}
          title={a.title}
          year={a.year}
          category={a.category}
          extra={a.album?.title ?? seasonLabel([a.season])}
          below={stacked && `${sourceOf(a)} · ${t('acquisitions.shared', { count: a.requests })}`}
          onOpen={() => setOpen(a.id, { push: true })}
          openLabel={t('acquisitions.openDetails', {
            title: fullTitle(a.title, a.album?.title ?? seasonLabel([a.season])),
          })}
        />
      ),
    },
    {
      id: 'source',
      stacked,
      header: t('acquisitions.columns.source'),
      sortValue: (a) => a.serviceName ?? '',
      className: 'w-40 min-w-32 wrap-anywhere',
      cell: (a) => (
        <span className="text-sm text-text-2">
          {sourceOf(a)}
          <span className="type-data block text-xs text-text-3">
            {t('acquisitions.shared', { count: a.requests })}
          </span>
        </span>
      ),
    },
    {
      id: 'state',
      header: t('acquisitions.columns.state'),
      className: 'w-56',
      cell: (a) => (
        <div className="flex flex-wrap items-center gap-2 md:max-w-52">
          <AcquisitionStateChip
            units={[a]}
            state={a.state}
            held={a.held}
            stage={a.stage}
            source={a.serviceName}
            arrivingIn={a.arrivingIn}
          />
          {a.state === 'downloading' && !a.stage && a.progress != null && (
            <ProgressBar value={a.progress} />
          )}
        </div>
      ),
    },
    {
      id: 'note',
      header: t('acquisitions.columns.note'),
      className: 'max-w-72 min-w-32 wrap-anywhere',
      cell: (a) => <AcquisitionNote acquisition={a} />,
    },
    {
      id: 'updated',
      header: t('acquisitions.columns.updated'),
      sortValue: (a) => a.updatedAt,
      align: 'end',
      className: 'w-32',
      cell: (a) => (
        <time
          dateTime={a.updatedAt}
          title={formatDateTime(a.updatedAt)}
          className="type-data text-sm text-text-2"
        >
          {formatRelative(a.updatedAt)}
        </time>
      ),
    },
  ]

  return (
    <>
      <DataTable<Acquisition>
        label={t('requests.downloadsTitle')}
        columns={columns}
        rows={list}
        rowKey={(a) => a.id}
        loading={acquisitions.isPending}
        error={acquisitions.isError ? errorMessage(acquisitions.error) : null}
        onRetry={() => void acquisitions.refetch()}
        sort={sort}
        onSortChange={setSort}
        search={{
          label: t('acquisitions.filters.search'),
          value: query,
          onChange: setQuery,
          matches: (a, q) => {
            const needle = q.toLowerCase()
            return [a.title, a.album?.title ?? '', a.serviceName ?? ''].some((v) =>
              v.toLowerCase().includes(needle),
            )
          },
        }}
        filters={
          <>
            <Segmented<Show>
              label={t('acquisitions.filters.attention')}
              options={SHOW}
              value={show}
              onChange={setShow}
              render={(s) => t(`acquisitions.filters.${s}`)}
            />
            <FilterSelect label={t('requests.filters.state')} value={state} onChange={setState}>
              <option value="">{t('requests.filters.allStates')}</option>
              {ACQUISITION_STATES.map((s) => (
                <option key={s} value={s}>
                  {stateLabel(acquisitionState(s))}
                </option>
              ))}
            </FilterSelect>
          </>
        }
        empty={
          show !== 'all' || state || query
            ? t('requests.noMatchesDescription')
            : t('acquisitions.emptyDescription')
        }
      />

      <Sheet open={selected !== null} onOpenChange={(o) => !o && setOpen(0)}>
        <SheetContent side="right" className="w-full max-w-xl overflow-y-auto sm:max-w-xl">
          {selected && <AcquisitionDetailPanel acquisition={selected} />}
        </SheetContent>
      </Sheet>
    </>
  )
}

/** The one line that explains an acquisition's situation, if any. */
function AcquisitionNote({ acquisition }: { acquisition: Acquisition }) {
  const { t } = useTranslation(['admin', 'common'])
  const failureText = useFailureText([acquisition])
  const source = acquisition.serviceName ?? '–'
  if (acquisition.stopPending) {
    return (
      <span className="line-clamp-2 text-warn">
        {t(acquisition.stopHeld ? 'acquisitions.stopHeld' : 'acquisitions.stopPending', {
          name: source,
        })}
      </span>
    )
  }
  if (acquisition.unwanted) {
    return <span className="line-clamp-2 text-text-2">{t('acquisitions.unwanted')}</span>
  }
  if (acquisition.held) {
    return (
      <span className="line-clamp-2 text-warn">
        {t('acquisitions.held', { name: acquisition.serviceName ?? '–' })}
      </span>
    )
  }
  if (acquisition.state === 'failed' && acquisition.lastError) {
    return <span className="line-clamp-2 text-bad">{failureText(acquisition, source)}</span>
  }
  if (acquisition.state === 'pending' && acquisition.metadataWaitDay != null) {
    return (
      <span className="line-clamp-2 text-text-2">
        {t('acquisitions.awaitingMetadata', { name: source, day: acquisition.metadataWaitDay })}
      </span>
    )
  }
  if (acquisition.state === 'pending' && acquisition.lastError && acquisition.nextAttemptAt) {
    return <span className="line-clamp-2 text-warn">{retryLine(acquisition.nextAttemptAt, t)}</span>
  }
  if (acquisition.sourceMessage) {
    return <span className="line-clamp-2 text-warn">{acquisition.sourceMessage}</span>
  }
  const notFound = notFoundOf(acquisition)
  if (notFound) {
    return (
      <span className="line-clamp-2 text-text-2">
        {t('acquisitions.notFound', { count: notFound.searches })}
      </span>
    )
  }
  return <span className="text-text-3">—</span>
}

function AcquisitionDetailPanel({ acquisition }: { acquisition: Acquisition }) {
  const { t } = useTranslation(['admin', 'common'])
  const failureText = useFailureText([acquisition])
  const translated = useTranslatedFailures()
  const journeyTitle = useJourneyTitle()
  const retry = useRetryAcquisition()
  const errorMessage = useApiErrorMessage()
  const [error, setError] = useState<string | null>(null)
  const optional = (iso?: string | null) => (iso ? formatDateTime(iso) : '—')

  return (
    <div className="flex flex-col gap-6 p-6 pr-12">
      <div className="flex items-start gap-4">
        <PosterThumb
          file={acquisition.poster}
          title={acquisition.title}
          category={acquisition.category}
        />
        <div className="flex flex-col gap-2">
          <SheetTitle className="type-display text-xl font-bold">
            {acquisition.title}
            {acquisition.season != null && (
              <span className="type-data ml-2 text-base font-normal text-text-3">
                {seasonLabel([acquisition.season])}
              </span>
            )}
            {acquisition.album && (
              <span className="ml-2 text-base font-normal text-text-2">
                {acquisition.album.title}
              </span>
            )}
          </SheetTitle>
          <SheetDescription asChild>
            <div className="flex items-center gap-2">
              <AcquisitionStateChip
                units={[acquisition]}
                state={acquisition.state}
                held={acquisition.held}
                stage={acquisition.stage}
                source={acquisition.serviceName}
                arrivingIn={acquisition.arrivingIn}
              />
              {acquisition.state === 'downloading' &&
                !acquisition.stage &&
                acquisition.progress != null && <ProgressBar value={acquisition.progress} />}
            </div>
          </SheetDescription>
        </div>
      </div>

      {acquisition.state === 'failed' && (
        <Section title={t('acquisitions.detail.failure')}>
          <Reason tone="bad">{failureText(acquisition, acquisition.serviceName)}</Reason>
          {acquisition.errorCode && <p className="text-xs text-text-3">{acquisition.errorCode}</p>}
          <div>
            <ActionButton
              variant="primary"
              busy={retry.isPending}
              onClick={() => {
                setError(null)
                retry.mutate(acquisition.id, {
                  onSuccess: () => toast(t('acquisitions.retried')),
                  onError: (e) => setError(errorMessage(e)),
                })
              }}
              icon={<RotateCwIcon aria-hidden />}
            >
              {t('acquisitions.retry')}
            </ActionButton>
          </div>
          {error && (
            <p role="alert" className="text-sm text-bad">
              {t('inbox.rowError', { message: error })}
            </p>
          )}
        </Section>
      )}
      {(acquisition.unwanted || acquisition.stopPending || acquisition.stoppedAt) && (
        <Section title={t('acquisitions.detail.unwanted')}>
          {acquisition.unwanted && (
            <p className="text-sm text-text-2">{t('acquisitions.unwanted')}</p>
          )}
          {acquisition.stopPending && (
            <Reason tone="warn">
              {t(acquisition.stopHeld ? 'acquisitions.stopHeld' : 'acquisitions.stopPending', {
                name: acquisition.serviceName ?? '–',
              })}
            </Reason>
          )}
          {acquisition.stoppedAt && (
            <p className="text-sm text-text-2">
              {t('acquisitions.stopped', { when: formatRelative(acquisition.stoppedAt) })}
            </p>
          )}
        </Section>
      )}
      {acquisition.held && (
        <Section title={t('acquisitions.detail.held')}>
          <Reason tone="warn">
            {t('acquisitions.held', { name: acquisition.serviceName ?? '–' })}
          </Reason>
          {acquisition.serviceId != null && (
            <Link
              to={inboxLink(`held:${acquisition.serviceId}`)}
              className="self-start text-sm font-semibold text-text underline underline-offset-4"
            >
              {t('requests.detail.heldOpen')}
            </Link>
          )}
        </Section>
      )}
      {acquisition.sourceMessage && (
        <Section title={t('acquisitions.detail.sourceMessage')}>
          <Reason tone="warn">{acquisition.sourceMessage}</Reason>
        </Section>
      )}

      <dl className="grid grid-cols-[max-content_1fr] gap-x-6 gap-y-2 text-sm">
        <Fact label={t('acquisitions.columns.source')}>
          {acquisition.serviceName ?? t('acquisitions.sourceRemoved')}
        </Fact>
        <Fact label={t('acquisitions.detail.shared')}>
          {t('acquisitions.shared', { count: acquisition.requests })}
        </Fact>
        <Fact label={t('acquisitions.detail.attempts')}>
          <span className="type-data">{acquisition.submitAttempts}</span>
        </Fact>
        {acquisition.state === 'pending' && acquisition.nextAttemptAt && (
          <Fact label={t('acquisitions.detail.nextAttempt')}>
            {formatDateTime(acquisition.nextAttemptAt)}
          </Fact>
        )}
        <Fact label={t('acquisitions.detail.created')}>
          {formatDateTime(acquisition.createdAt)}
        </Fact>
        <Fact label={t('acquisitions.detail.submitted')}>{optional(acquisition.submittedAt)}</Fact>
        <Fact label={t('acquisitions.detail.synced')}>{optional(acquisition.syncedAt)}</Fact>
        <Fact label={t('acquisitions.detail.available')}>{optional(acquisition.availableAt)}</Fact>
      </dl>

      {!acquisition.redacted && (
        <div className="rounded-card border border-line p-4 [--beads-ground:var(--color-night-1)]">
          <JourneyCard
            title={journeyTitle(
              acquisition.title,
              acquisitionKind(acquisition),
              acquisition.season,
              acquisition.album?.title,
            )}
            units={translated([acquisition])}
            listen={acquisition.category === 'podcasts'}
            admin
          />
        </div>
      )}
    </div>
  )
}

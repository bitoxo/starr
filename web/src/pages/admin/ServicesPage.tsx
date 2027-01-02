import {
  PencilIcon,
  PlusIcon,
  RefreshCwIcon,
  ServerIcon,
  Trash2Icon,
  TriangleAlertIcon,
} from 'lucide-react'
import { type ReactNode, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useJobRun } from '@/api/runs'
import { useApiErrorMessage } from '@/api/errors'
import {
  type Service,
  useCheckService,
  useDiscardCandidate,
  useServiceTypes,
  useServices,
} from '@/api/services'
import { UnderWay } from '@/components/Spinner'
import { ActionButton } from '@/components/ActionButton'
import { PageHeader } from '@/components/AppShell'
import { type Column, DataTable } from '@/components/DataTable'
import { EmptyState } from '@/components/EmptyState'
import { useMediaQuery } from '@/components/shell/useSidebar'
import {
  ServiceNotices,
  ServiceStatusChip,
  ServiceStatusDetail,
} from '@/components/ServiceStatusChip'
import { StatusChip } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from '@/components/ui/tooltip'
import { serviceErrorTopic } from '@/lib/docs/admin'
import { focusElement } from '@/lib/returnFocus'
import { serviceErrorKey, serviceStatus } from '@/lib/services'
import { useUrlSort } from '@/lib/urlState'
import { useNow } from '@/lib/useNow'
import { cn } from '@/lib/utils'

import { AddServiceWizard } from './AddServiceWizard'
import { AdminDocsLink } from './AdminDocsLink'
import { LibraryCheck } from './LibraryCheck'
import { DeleteServiceDialog, ServiceFormDialog } from './ServiceDialogs'
import { OwnMusic } from './OwnMusic'
import { WritesControl } from './WritesControl'

/** From here all six columns fit beside the expanded sidebar; below `md` the rows are cards. */
const ALL_COLUMNS = '(min-width: 85rem)'
const TABLE = '(min-width: 48rem)'

export default function ServicesPage() {
  const { t } = useTranslation(['admin', 'common'])
  const services = useServices()
  const types = useServiceTypes()
  const check = useCheckService()
  const [dialog, setDialog] = useState<{ open: boolean; service?: Service }>({ open: false })
  const [adding, setAdding] = useState(false)
  const [deleting, setDeleting] = useState<Service | null>(null)
  const [sort, setSort] = useUrlSort()
  const allColumns = useMediaQuery(ALL_COLUMNS)
  // Between the two, address and version stand below the name instead of in columns of their own.
  const stacked = useMediaQuery(TABLE) && !allColumns
  // Checks queued from the table: service id → job id, until the run finished.
  const [checking, setChecking] = useState<Record<number, number>>({})
  const finishCheck = (serviceId: number) => {
    setChecking((current) => {
      const next = { ...current }
      delete next[serviceId]
      return next
    })
    void services.refetch()
  }

  const type = (id: string) => types.data?.find((ty) => ty.typeId === id)
  const typeName = (id: string) => type(id)?.displayName ?? id
  const addButton = (
    <Button variant="primary" onClick={() => setAdding(true)}>
      <PlusIcon aria-hidden />
      {t('services.add')}
    </Button>
  )

  // Fixed widths so an error sentence never reflows the table; long names and addresses break
  // anywhere, so they never widen it either.
  const every: Column<Service>[] = [
    {
      id: 'name',
      header: t('services.columns.name'),
      className: cn('wrap-anywhere md:max-lg:px-3', stacked ? 'w-72 min-w-32' : 'w-40 min-w-40'),
      sortValue: (s) => s.name,
      cell: (service) => (
        <div className="min-w-0">
          <button
            type="button"
            onClick={() => setDialog({ open: true, service })}
            className="cursor-pointer text-left font-semibold text-text hover:underline"
          >
            {service.name}
          </button>
          <div className="text-sm text-text-3">
            {typeName(service.adapterType)}
            {stacked && service.detectedVersion && (
              <span className="type-data"> · {service.detectedVersion}</span>
            )}
          </div>
          {stacked && <div className="text-sm text-text-2">{service.baseUrl}</div>}
        </div>
      ),
    },
    {
      id: 'url',
      header: t('services.columns.url'),
      className: 'w-40 max-w-40',
      cell: (service) => (
        <span className="block truncate text-sm text-text-2" title={service.baseUrl}>
          {service.baseUrl}
        </span>
      ),
    },
    {
      id: 'version',
      header: t('services.columns.version'),
      className: 'w-24',
      cell: (service) => (
        <span className="type-data text-sm text-text">
          {service.detectedVersion ?? <span className="text-text-3">–</span>}
        </span>
      ),
    },
    {
      id: 'status',
      header: t('services.columns.status'),
      className: 'w-48 min-w-48 wrap-anywhere md:max-lg:px-3',
      sortValue: (s) => serviceStatus(s),
      cell: (service) => (
        <div className="flex flex-col items-start gap-1">
          {checking[service.id] ? (
            <StatusChip tone="info">{t('services.status.pending')}</StatusChip>
          ) : (
            <>
              <ServiceStatusChip service={service} />
              <ServiceStatusDetail service={service} />
              <ServiceNotices service={service} />
              <CandidateNote service={service} />
            </>
          )}
          {/* Keeps its own check, and what came of it, during the one above. */}
          <LibraryCheck serviceId={service.id} />
        </div>
      ),
    },
    {
      id: 'writes',
      header: t('services.columns.writes'),
      className: 'w-48 min-w-46 wrap-anywhere md:max-lg:px-3',
      cell: (service) => <WritesControl service={service} />,
    },
    {
      id: 'actions',
      header: t('services.columns.actions'),
      align: 'end',
      className: 'w-32 md:max-lg:px-3',
      cell: (service) => (
        <div className="flex justify-end gap-0.5">
          <IconAction
            label={t('services.actions.check')}
            name={service.name}
            busy={
              checking[service.id] !== undefined ||
              (check.isPending && check.variables === service.id)
            }
            onClick={async () => {
              try {
                const jobId = await check.mutateAsync(service.id)
                setChecking((c) => ({ ...c, [service.id]: jobId }))
                toast(t('services.actions.checkQueued', { name: service.name }))
              } catch {
                toast.error(t('services.errors.unavailable'))
              }
            }}
          >
            <RefreshCwIcon aria-hidden />
          </IconAction>
          <IconAction
            label={t('services.actions.edit')}
            name={service.name}
            onClick={() => setDialog({ open: true, service })}
          >
            <PencilIcon aria-hidden />
          </IconAction>
          <IconAction
            label={t('services.actions.delete')}
            name={service.name}
            className="hover:text-bad"
            onClick={() => setDeleting(service)}
          >
            <Trash2Icon aria-hidden />
          </IconAction>
        </div>
      ),
    },
  ]
  const columns = stacked ? every.filter((c) => c.id !== 'url' && c.id !== 'version') : every

  return (
    <>
      <PageHeader
        variant="admin"
        title={t('services.title')}
        description={t('services.description')}
        actions={services.data?.length ? addButton : undefined}
      />

      <OwnMusic />
      {services.isSuccess && services.data.length === 0 ? (
        <EmptyState
          icon={ServerIcon}
          title={t('services.emptyTitle')}
          description={t('services.emptyDescription')}
          action={addButton}
        />
      ) : (
        <>
          <h2 className="type-display mb-3 text-lg font-bold text-text">
            {t('services.connected')}
          </h2>
          <StaleHint services={services.data ?? []} />
          <TroubleHelp services={services.data ?? []} />
          <DataTable
            label={t('services.title')}
            columns={columns}
            rows={services.data}
            rowKey={(s) => s.id}
            sort={sort}
            onSortChange={setSort}
            loading={services.isPending}
            error={services.isError ? t('services.errors.unavailable') : null}
            onRetry={() => void services.refetch()}
          />
        </>
      )}

      {Object.entries(checking).map(([serviceId, jobId]) => (
        <JobWatcher key={jobId} jobId={jobId} onDone={() => finishCheck(Number(serviceId))} />
      ))}
      {adding && <AddServiceWizard onClosed={() => setAdding(false)} />}
      <ServiceFormDialog
        service={dialog.service}
        open={dialog.open}
        onOpenChange={(open) => setDialog((d) => ({ ...d, open }))}
      />
      <DeleteServiceDialog service={deleting} onOpenChange={(open) => !open && setDeleting(null)} />
    </>
  )
}

/** Why services may show "Not checked", once for all of them. */
function StaleHint({ services }: { services: Service[] }) {
  const { t } = useTranslation('admin')
  const now = useNow()
  if (!services.some((s) => serviceStatus(s, now) === 'stale')) return null
  return (
    <p role="status" className="mb-4 flex items-start gap-1.5 text-sm text-warn">
      <TriangleAlertIcon aria-hidden className="mt-0.5 size-3.5 shrink-0" />
      {t('services.staleHint')}
    </p>
  )
}

/** Where to read what helps with the errors in the table, once for all of them. */
function TroubleHelp({ services }: { services: Service[] }) {
  const now = useNow()
  const topics = services
    // An old error is not shown either.
    .filter((s) => serviceStatus(s, now) !== 'stale')
    .flatMap((s) => serviceErrorTopic(s.lastError) ?? [])
  if (topics.length === 0) return null
  return (
    <div className="mb-4 flex flex-wrap gap-x-6 gap-y-1">
      {[...new Set(topics)].map((topic) => (
        <AdminDocsLink key={topic} topic={topic} />
      ))}
    </div>
  )
}

/**
 * A changed URL or key that is not in use: while its check runs, and after it failed (the dialog
 * was closed) with the reason. It can be dropped in both states. The current settings keep
 * serving either way.
 */
function CandidateNote({ service }: { service: Service }) {
  const { t } = useTranslation('admin')
  const discard = useDiscardCandidate()
  const errorMessage = useApiErrorMessage()
  const ref = useRef<HTMLDivElement>(null)
  const candidate = service.candidate
  if (!candidate) return null
  return (
    <div
      ref={ref}
      // Capped so a long URL truncates instead of widening the column.
      className={cn(
        'mt-1 flex w-full max-w-48 md:max-w-44 flex-col items-start gap-1 border-l-2 pl-3',
        candidate.error == null ? 'border-info/60' : 'border-warn/60',
      )}
    >
      {candidate.error == null ? (
        <p className="text-sm text-text-2">
          <UnderWay>{t('services.candidate.checking')}</UnderWay>
        </p>
      ) : (
        <>
          <p className="flex items-center gap-1.5 text-sm font-medium text-warn">
            <TriangleAlertIcon aria-hidden className="size-3.5 shrink-0" />
            {t('services.candidate.notApplied')}
          </p>
          <p className="text-sm text-text-3">
            {t(serviceErrorKey(candidate.error), { defaultValue: t('services.errors.unknown') })}
          </p>
        </>
      )}
      {candidate.baseUrl && (
        <p className="w-full truncate text-xs text-text-3" title={candidate.baseUrl}>
          {t('services.candidate.newUrl', { url: candidate.baseUrl })}
        </p>
      )}
      {!candidate.baseUrl && candidate.credential && (
        <p className="text-xs text-text-3">{t('services.candidate.newCredential')}</p>
      )}
      <ActionButton
        size="sm"
        variant="secondary"
        className="mt-1"
        aria-label={t('services.candidate.discardLabel', { name: service.name })}
        busy={discard.isPending}
        onClick={async () => {
          // The button goes with the change: focus moves to the row's name.
          const row = ref.current?.closest('tr')
          try {
            await discard.mutateAsync(service.id)
            toast(t('services.candidate.discarded', { name: service.name }))
            const name = row?.querySelector<HTMLElement>('button')
            if (name) focusElement(name)
          } catch (err) {
            toast.error(errorMessage(err))
          }
        }}
      >
        {t('services.candidate.discard')}
      </ActionButton>
    </div>
  )
}

/** An icon button with a visible tooltip on hover and focus; named per service. */
function IconAction({
  label,
  name,
  className,
  busy = false,
  onClick,
  children,
}: {
  label: string
  name: string
  className?: string
  busy?: boolean
  onClick: () => void
  children: ReactNode
}) {
  return (
    <TooltipProvider>
      <Tooltip>
        <TooltipTrigger asChild>
          <ActionButton
            variant="ghost"
            size="icon"
            aria-label={`${label}: ${name}`}
            className={className}
            busy={busy}
            doing="checking"
            onClick={onClick}
            icon={children}
          />
        </TooltipTrigger>
        <TooltipContent>{label}</TooltipContent>
      </Tooltip>
    </TooltipProvider>
  )
}

/** Renders nothing; calls `onDone` once the job's run finished. */
function JobWatcher({ jobId, onDone }: { jobId: number; onDone: () => void }) {
  const run = useJobRun(jobId).data
  const finished = run != null && run.state !== 'running'
  useEffect(() => {
    if (finished) onDone()
    // onDone changes every render; the transition to finished is what matters.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [finished])
  return null
}

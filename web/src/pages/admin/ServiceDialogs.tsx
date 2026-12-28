import { zodResolver } from '@hookform/resolvers/zod'
import { Trash2Icon, TriangleAlertIcon } from 'lucide-react'
import { useState } from 'react'
import { useForm } from 'react-hook-form'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useCategories } from '@/api/categories'
import { ApiError, ConfirmRequired, type Effect } from '@/api/errors'
import {
  type Service,
  type ServiceType,
  type UpdateServiceInput,
  useDeleteService,
  useDiscardCandidate,
  useServiceRemoval,
  useServiceTypes,
  useUpdateService,
} from '@/api/services'
import { ActionButton } from '@/components/ActionButton'
import { ConfirmDialog, EffectList } from '@/components/ConfirmDialog'
import { LastMusicServerNote } from '@/components/LastMusicServerNote'
import {
  ServiceNotices,
  ServiceStatusChip,
  ServiceStatusDetail,
} from '@/components/ServiceStatusChip'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { ElevationCancelled, useElevation } from '@/lib/elevation'
import { formatDateTime } from '@/lib/format'
import { sameOrigin, serviceDependencies } from '@/lib/services'
import { cn } from '@/lib/utils'

import { LibraryScans } from './LibraryScans'
import { OpenAtService, StopsAtService } from './OpenAtService'
import { CheckResult, useCheckOutcome } from './ServiceCheck'
import {
  ConnectionFields,
  type ConnectionValues,
  editConnectionSchema,
  ErrorBanner,
  hasLibraries,
  takesKey,
  takesLogin,
} from './ServiceFields'
import { WritesControl } from './WritesControl'

type Phase =
  | { kind: 'form' }
  // The job checks the changed URL or key, applied only if the check passes.
  | { kind: 'check'; jobId: number }
  // The server named consequences of the change; nothing is saved yet.
  | { kind: 'confirm'; effects: Effect[]; body: UpdateServiceInput }

/**
 * Edit a service (adding one is the wizard, `AddServiceWizard`). After saving a connection change
 * the dialog follows the queued check until it finished and shows the result. An edited
 * URL or key is applied only if its check passes; otherwise the dialog offers
 * to edit it again or discard it (closed, the row keeps offering the discard).
 */
export function ServiceFormDialog({
  service,
  open,
  onOpenChange,
}: {
  service: Service | undefined
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const types = useServiceTypes()
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-lg lg:max-w-3xl">
        {/* Mounted per opening, so every opening starts from fresh state. */}
        {open && service && types.data && (
          <ServiceForm
            key={service.id}
            service={service}
            type={types.data.find((ty) => ty.typeId === service.adapterType)}
            onClose={() => onOpenChange(false)}
          />
        )}
      </DialogContent>
    </Dialog>
  )
}

function ServiceForm({
  service,
  type,
  onClose,
}: {
  service: Service
  type: ServiceType | undefined
  onClose: () => void
}) {
  const { t } = useTranslation('admin')
  // As last saved.
  const [target, setTarget] = useState<Service>(service)
  const [phase, setPhase] = useState<Phase>({ kind: 'form' })
  const [failure, setFailure] = useState<string | null>(null)
  const [removing, setRemoving] = useState(false)
  const update = useUpdateService()
  const discard = useDiscardCandidate()
  // A new URL or credential needs a fresh re-authentication (the server asks for it).
  const elevation = useElevation()

  const form = useForm<ConnectionValues>({
    resolver: zodResolver(editConnectionSchema),
    defaultValues: formDefaults(target),
  })

  const onSubmit = form.handleSubmit(async (values) => {
    setFailure(null)
    const login = takesLogin(type)
    const key = takesKey(type)
    // Another server (scheme, host or port): the stored key or login is not sent there.
    const toNewServer = !sameOrigin(values.baseUrl, target.baseUrl)
    if (toNewServer && key && values.apiKey === '') {
      form.setError('apiKey', { type: 'required', message: 'newServer' })
      return
    }
    // A login is sent whole: both fields to change it.
    const loginGiven = values.username !== '' || values.password !== ''
    if (login && (loginGiven || toNewServer)) {
      const message = loginGiven ? 'required' : 'newServer'
      const missing = (['username', 'password'] as const).filter((field) => values[field] === '')
      for (const field of missing) form.setError(field, { type: 'required', message })
      if (missing.length > 0) return
    }
    try {
      await save(target, {
        name: values.name,
        baseUrl: values.baseUrl,
        apiKey: values.apiKey === '' || !key ? undefined : values.apiKey,
        ...(login && loginGiven ? { username: values.username, password: values.password } : {}),
        publicUrl: hasLibraries(type)
          ? values.publicUrl === ''
            ? null
            : values.publicUrl
          : undefined,
      })
    } catch (error) {
      setFailure(error instanceof ApiError ? error.code : 'unavailable')
    }
  })

  /** Save a change; one with consequences asks first and is sent again with `confirm`. */
  const save = async (service: Service, body: UpdateServiceInput) => {
    try {
      const res = await elevation.run(() => update.mutateAsync({ id: service.id, body }))
      setTarget(res.service)
      if (res.jobId != null) {
        setPhase({ kind: 'check', jobId: res.jobId })
      } else {
        onClose()
      }
    } catch (error) {
      // The admin closed the re-authentication: nothing was saved, the form stays.
      if (error instanceof ElevationCancelled) return
      if (!(error instanceof ConfirmRequired)) throw error
      setPhase({ kind: 'confirm', effects: error.effects, body })
    }
  }

  const typeName = type?.displayName ?? target.adapterType

  return (
    <>
      <DialogHeader>
        <DialogTitle>{t('services.form.editTitle', { name: target.name })}</DialogTitle>
        <DialogDescription>{t('services.form.editDescription')}</DialogDescription>
      </DialogHeader>

      {phase.kind === 'confirm' ? (
        <>
          <DialogBody>
            <div className="flex flex-col gap-3">
              <p className="flex items-start gap-2 text-base font-medium text-text">
                <TriangleAlertIcon aria-hidden className="mt-1 size-4 shrink-0 text-warn" />
                {t('services.confirmAddress.lead', { name: target.name })}
              </p>
              <EffectList effects={phase.effects} service={target.name} />
            </div>
            {failure && <ErrorBanner code={failure} />}
          </DialogBody>
          <DialogFooter>
            <Button variant="ghost" autoFocus onClick={() => setPhase({ kind: 'form' })}>
              {t('services.confirmAddress.back')}
            </Button>
            <ActionButton
              className="border-bad/60 text-bad hover:border-bad"
              busy={update.isPending}
              doing="saving"
              onClick={() => {
                setFailure(null)
                save(target, { ...phase.body, confirm: true }).catch((error: unknown) =>
                  setFailure(error instanceof ApiError ? error.code : 'unavailable'),
                )
              }}
            >
              {t('services.confirmAddress.confirm')}
            </ActionButton>
          </DialogFooter>
        </>
      ) : phase.kind === 'check' ? (
        <CheckPhase
          key={phase.jobId}
          service={target}
          jobId={phase.jobId}
          typeName={typeName}
          failure={failure}
          discarding={discard.isPending}
          onEdit={() => setPhase({ kind: 'form' })}
          onBack={() => {
            form.reset(formDefaults(target))
            setPhase({ kind: 'form' })
          }}
          onDiscard={async () => {
            setFailure(null)
            try {
              await discard.mutateAsync(target.id)
              toast(t('services.candidate.discarded', { name: target.name }))
              onClose()
            } catch (error) {
              setFailure(error instanceof ApiError ? error.code : 'unavailable')
            }
          }}
          onClose={onClose}
        />
      ) : (
        <form onSubmit={onSubmit} noValidate className="flex flex-col gap-5">
          {/* Two columns once the dialog is wide enough (editing at ≥ 1024 px): the facts
              beside the connection fields. They come first for screen readers either way. */}
          <DialogBody className="@container">
            <div className="flex flex-col gap-5 @2xl:grid @2xl:grid-cols-[minmax(0,1fr)_minmax(0,20rem)] @2xl:items-start">
              <ServiceFacts
                service={target}
                type={type}
                className="@2xl:sticky @2xl:top-0 @2xl:col-start-2 @2xl:row-start-1"
              />
              <div className="flex flex-col gap-5 @2xl:col-start-1 @2xl:row-start-1">
                {failure && <ErrorBanner code={failure} />}
                <ConnectionFields
                  form={form}
                  typeId={target.adapterType}
                  type={type}
                  service={target}
                />
                <LibraryScans service={target} />
              </div>
            </div>
          </DialogBody>
          <DialogFooter>
            <Button
              type="button"
              variant="ghost"
              className="text-bad sm:mr-auto"
              onClick={() => setRemoving(true)}
            >
              <Trash2Icon aria-hidden />
              {t('services.form.remove')}
            </Button>
            <Button type="button" variant="ghost" onClick={onClose}>
              {t('services.form.cancel')}
            </Button>
            <ActionButton
              type="submit"
              variant="primary"
              busy={form.formState.isSubmitting}
              doing="checking"
            >
              {t('services.form.submitSave')}
            </ActionButton>
          </DialogFooter>
        </form>
      )}
      {elevation.dialog}
      <DeleteServiceDialog
        service={removing ? target : null}
        onOpenChange={(open) => !open && setRemoving(false)}
        onRemoved={onClose}
      />
    </>
  )
}

function formDefaults(service: Service): ConnectionValues {
  return {
    name: service.name,
    // A change waiting for (or failed by) its check is what the admin edits on.
    baseUrl: service.candidate?.baseUrl ?? service.baseUrl,
    apiKey: '',
    username: '',
    password: '',
    publicUrl: service.publicUrl ?? '',
    termsAccepted: false,
  }
}

/** What Starr knows about a service from its last check. */
function ServiceFacts({
  service,
  type,
  className,
}: {
  service: Service
  type?: ServiceType
  className?: string
}) {
  const { t } = useTranslation('admin')
  return (
    <dl
      className={cn(
        'grid grid-cols-[max-content_1fr] items-center gap-x-6 gap-y-2 rounded-card border border-line bg-night-1 px-4 py-3 text-sm',
        className,
      )}
    >
      <dt className="type-label text-xs text-text-3">{t('services.form.type')}</dt>
      <dd className="text-text">{type?.displayName ?? service.adapterType}</dd>
      <dt className="type-label text-xs text-text-3">{t('services.columns.status')}</dt>
      <dd>
        <ServiceStatusChip service={service} />
        <ServiceStatusDetail service={service} />
      </dd>
      <dt className="type-label text-xs text-text-3">{t('services.columns.version')}</dt>
      <dd className="type-data text-text">
        {service.detectedVersion ?? '–'}
        {type && (
          <span className="block text-xs text-text-3">
            {t('services.detail.minVersion', { min: type.minVersion })}
          </span>
        )}
        <ServiceNotices service={service} className="mt-1" />
      </dd>
      <dt className="type-label text-xs text-text-3">{t('services.detail.capabilities')}</dt>
      <dd className="text-text">
        {service.capabilities.length > 0
          ? service.capabilities
              .map((c) =>
                t(
                  `services.capability.${c as 'metadata' | 'requests' | 'accounts' | 'libraries'}`,
                  {
                    defaultValue: c,
                  },
                ),
              )
              .join(', ')
          : t('services.detail.noCapabilities')}
      </dd>
      <dt className="type-label text-xs text-text-3">{t('services.detail.writes')}</dt>
      <dd className="text-text">
        <WritesControl service={service} action={false} />
      </dd>
      <dt className="type-label text-xs text-text-3">{t('services.detail.created')}</dt>
      <dd className="type-data text-text-2">{formatDateTime(service.createdAt)}</dd>
    </dl>
  )
}

/** The check phase of the dialog: the job's outcome and what to do next. */
function CheckPhase({
  service,
  jobId,
  typeName,
  failure,
  discarding,
  onEdit,
  onBack,
  onDiscard,
  onClose,
}: {
  service: Service
  jobId: number
  typeName: string
  failure: string | null
  discarding: boolean
  /** Back to the form with what was entered (to correct a change that was not applied). */
  onEdit: () => void
  /** Back to the form with the stored settings. */
  onBack: () => void
  onDiscard: () => void
  onClose: () => void
}) {
  const { t } = useTranslation('admin')
  const outcome = useCheckOutcome({ serviceId: service.id, jobId, typeName, candidate: true })
  return (
    <>
      <DialogBody>
        {failure && <ErrorBanner code={failure} />}
        <CheckResult outcome={outcome} />
      </DialogBody>
      <DialogFooter>
        {outcome.notApplied ? (
          <>
            <Button variant="ghost" disabled={discarding} onClick={onDiscard}>
              {t('services.check.discard')}
            </Button>
            <Button variant="primary" autoFocus onClick={onEdit}>
              {t('services.check.edit')}
            </Button>
          </>
        ) : (
          <>
            <Button variant="ghost" onClick={onBack}>
              {t('services.form.back')}
            </Button>
            <Button onClick={onClose}>{t('services.form.done')}</Button>
          </>
        )}
      </DialogFooter>
    </>
  )
}

/**
 * Removing a service: says which requests are still open there and names every category role it
 * plays; with either, it asks for its name to be typed.
 */
export function DeleteServiceDialog({
  service,
  onOpenChange,
  onRemoved,
}: {
  service: Service | null
  onOpenChange: (open: boolean) => void
  /** After the service is gone (e.g. to close the edit dialog it was opened from). */
  onRemoved?: () => void
}) {
  const { t } = useTranslation(['admin', 'common'])
  const remove = useDeleteService()
  const categories = useCategories()
  const removal = useServiceRemoval(service?.id)
  const open = removal.data?.open ?? []
  const stopTotal = removal.data?.stopTotal ?? 0
  const [failure, setFailure] = useState<string | null>(null)
  const dependencies = service ? serviceDependencies(categories.data ?? [], service.id) : []
  // Music needs a MusicBrainz service (there is one at most), catalog of music or not.
  const musicNeedsIt =
    service?.adapterType === 'musicbrainz' &&
    (categories.data ?? []).some((c) => c.category === 'music' && c.catalogs.length > 0)
  const inUse = dependencies.length > 0 || musicNeedsIt

  const close = (next: boolean) => {
    if (!next) setFailure(null)
    onOpenChange(next)
  }

  return (
    <ConfirmDialog
      open={service !== null}
      onOpenChange={close}
      title={t('services.delete.title', { name: service?.name ?? '' })}
      description={t('services.delete.description')}
      confirmLabel={t('services.delete.confirm')}
      // What could not be read (categories, open requests) counts as "in use".
      confirmPhrase={
        inUse || open.length > 0 || stopTotal > 0 || categories.isError || removal.isError
          ? service?.name
          : undefined
      }
      pending={remove.isPending || categories.isPending || removal.isPending}
      onConfirm={async () => {
        if (!service) return
        try {
          await remove.mutateAsync(service.id)
          close(false)
          onRemoved?.()
          toast(t('services.delete.done', { name: service.name }))
        } catch (error) {
          setFailure(error instanceof ApiError ? error.code : 'unavailable')
        }
      }}
    >
      <OpenAtService open={open} service={service?.name ?? ''} onLeave={() => close(false)} />
      <StopsAtService
        total={stopTotal}
        stops={removal.data?.stops ?? []}
        service={service?.name ?? ''}
      />
      {removal.isError && !removal.data && (
        <p className="text-sm text-text-2">{t('services.delete.open.unknown')}</p>
      )}
      {inUse && (
        <div className="flex flex-col gap-2">
          <p className="text-sm font-medium text-text">{t('services.delete.inUse')}</p>
          <ul className="flex list-disc flex-col gap-1 pl-5 text-sm text-text-2 marker:text-text-3">
            {dependencies.map((d) => (
              <li key={`${d.category}-${d.role}`}>
                {t(`services.delete.role.${d.role}`, {
                  category: t(`common:categories.${d.category}`),
                })}
              </li>
            ))}
            {musicNeedsIt && <li>{t('services.delete.musicNeedsIt')}</li>}
          </ul>
          <LastMusicServerNote serviceId={service?.id} />
        </div>
      )}
      {categories.isError && (
        <p className="text-sm text-text-2">{t('services.delete.unknownUse')}</p>
      )}
      {failure && <ErrorBanner code={failure} />}
    </ConfirmDialog>
  )
}

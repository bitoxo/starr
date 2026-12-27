import { zodResolver } from '@hookform/resolvers/zod'
import { useQueryClient } from '@tanstack/react-query'
import { ExternalLinkIcon } from 'lucide-react'
import { type ReactNode, useEffect, useRef, useState } from 'react'
import { useForm } from 'react-hook-form'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { toast } from 'sonner'

import type { CategoryName } from '@/api/categories'
import { ApiError, errorCode } from '@/api/errors'
import {
  type Service,
  type ServiceType,
  useCheckService,
  useCreateService,
  useDeleteService,
  useServices,
  useServiceTypes,
} from '@/api/services'
import { StatusChip } from '@/components/StatusChip'
import { Wizard, type WizardStep } from '@/components/Wizard'
import { formatAndList } from '@/lib/format'
import { oneIsEnough, SERVICE_GROUPS, serviceGroup } from '@/lib/services'
import { cn } from '@/lib/utils'

import { useLibrariesStep } from './AddServiceLibraries'
import { AdminDocsLink } from './AdminDocsLink'
import { CheckResult, useCheckOutcome } from './ServiceCheck'
import {
  addConnectionSchema,
  ConnectionFields,
  type ConnectionValues,
  ErrorBanner,
  hasLibraries,
  takesKey,
  takesLogin,
} from './ServiceFields'

type Step = 'choose' | 'connect' | 'check' | 'libraries'

/** Where the key or login comes from, per product. */
const HOW = {
  radarr: 'servarr',
  sonarr: 'servarr',
  lidarr: 'servarr',
  whisparr: 'servarr',
  jellyfin: 'jellyfin',
  emby: 'emby',
  navidrome: 'navidrome',
  audiobookshelf: 'audiobookshelf',
  tmdb: 'tmdb',
  stashdb: 'stashdb',
  musicbrainz: 'musicbrainz',
} as const

const TMDB_API_PAGE = 'https://www.themoviedb.org/settings/api'

function defaults(type: ServiceType | undefined): ConnectionValues {
  return {
    name: type?.displayName ?? '',
    baseUrl: type?.defaultBaseUrl ?? '',
    apiKey: '',
    username: '',
    password: '',
    publicUrl: '',
    termsAccepted: false,
  }
}

/**
 * Adding a service: choose the type, connect, see the check, sort its libraries. Rendered from its
 * opening until it has closed (`onClosed`). The server stores a service before it checks it, so an
 * attempt whose check fails is removed again here: either the service is connected, or nothing is
 * saved and the input is kept.
 */
export function AddServiceWizard({ onClosed }: { onClosed: () => void }) {
  const { t } = useTranslation(['admin', 'common'])
  const navigate = useNavigate()
  const client = useQueryClient()
  const types = useServiceTypes()
  const services = useServices()
  const create = useCreateService()
  const remove = useDeleteService()
  const check = useCheckService()

  const [step, setStep] = useState<Step>('choose')
  const [picked, setPicked] = useState<string | null>(null)
  /** The type the form is filled in for: the input stays until another one is taken. */
  const [formType, setFormType] = useState<string | null>(null)
  /** Why the server did not take it; `unclear`: it may have saved it all the same. */
  const [failure, setFailure] = useState<{ code: string; unclear: boolean } | null>(null)
  const [saved, setSaved] = useState<{ service: Service; jobId: number | null } | null>(null)
  /** What became of an attempt whose check failed. */
  const [cleanup, setCleanup] = useState<'removed' | 'left' | null>(null)

  const type = types.data?.find((ty) => ty.typeId === picked)
  const form = useForm<ConnectionValues>({
    resolver: zodResolver(addConnectionSchema(type)),
    defaultValues: defaults(undefined),
  })
  const { isDirty, isSubmitting } = form.formState

  const outcome = useCheckOutcome({
    serviceId: saved?.service.id ?? null,
    jobId: saved?.jobId ?? null,
    typeName: type?.displayName ?? '',
    candidate: false,
  })
  // No verdict on the address or key: the service put the check off (Navidrome after a login or
  // two), or the check broke off.
  const putOff = saved !== null && (outcome.code === 'throttled' || outcome.unfinished)
  const failed = saved !== null && !putOff && outcome.tone === 'bad'
  const connected = saved !== null && !putOff && (outcome.tone === 'ok' || outcome.tone === 'warn')
  const name = saved?.service.name ?? type?.displayName ?? ''

  const removeAttempt = async (id: number) => {
    try {
      await remove.mutateAsync(id)
    } catch (error) {
      if (errorCode(error) !== 'services.not_found') throw error
    }
  }
  const cleaned = useRef<typeof saved>(null)
  const attempt = failed ? saved : null
  useEffect(() => {
    if (attempt === null || cleaned.current === attempt) return
    cleaned.current = attempt
    removeAttempt(attempt.service.id).then(
      () => setCleanup('removed'),
      () => setCleanup('left'),
    )
    // Once per failed attempt, whatever else changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [attempt])
  // Connected: the key or login has no business in this tab any more.
  const resetForm = form.reset
  useEffect(() => {
    if (connected) resetForm(defaults(undefined))
  }, [connected, resetForm])

  // Left while the service is being created: what comes back then is not wanted any more.
  const left = useRef(false)
  const [open, setOpen] = useState(true)
  const onClose = () => {
    left.current = true
    setOpen(false)
  }
  useEffect(() => {
    left.current = false
    return () => {
      left.current = true
    }
  }, [])

  const connect = form.handleSubmit(async (values) => {
    if (!type) return
    setFailure(null)
    try {
      // The attempt before could not be removed: now, or the new one would be a second.
      if (saved && cleanup === 'left') {
        await removeAttempt(saved.service.id)
        setCleanup('removed')
      }
      const res = await create.mutateAsync({
        adapterType: type.typeId,
        name: values.name,
        baseUrl: values.baseUrl,
        apiKey: takesKey(type) ? values.apiKey : undefined,
        ...(takesLogin(type) ? { username: values.username, password: values.password } : {}),
        publicUrl: hasLibraries(type) && values.publicUrl !== '' ? values.publicUrl : undefined,
        termsAccepted: type.termsUrl ? values.termsAccepted : undefined,
      })
      if (left.current) {
        await removeAttempt(res.service.id)
        return
      }
      setCleanup(null)
      forgetCheck(res.jobId)
      setSaved({ service: res.service, jobId: res.jobId ?? null })
      setStep('check')
    } catch (error) {
      const unclear = !(error instanceof ApiError) || error.status >= 500
      setFailure({ code: errorCode(error), unclear })
      setStep('connect')
    } finally {
      // Lets go of the call, which remembers the key it sent.
      create.reset()
    }
  })

  // A check that waits for its second try is answered with the same job: its first run is no result.
  const forgetCheck = (jobId: number | null | undefined) => {
    void client.resetQueries({ queryKey: ['runs', 'job', jobId] })
    void client.resetQueries({ queryKey: ['service-check', jobId] })
  }

  const checkAgain = async () => {
    if (!saved) return
    try {
      const jobId = await check.mutateAsync(saved.service.id)
      forgetCheck(jobId)
      setSaved({ ...saved, jobId })
    } catch {
      toast.error(t('services.errors.unavailable'))
    }
  }

  const libraries = useLibrariesStep({
    service: connected ? saved.service : null,
    type,
    onClose,
  })

  const choose: Omit<WizardStep, 'id' | 'label'> = {
    heading: t('services.wizard.choose.heading'),
    content: types.isError ? (
      <p role="alert" className="text-base text-bad">
        {t('services.wizard.choose.unavailable')}
      </p>
    ) : types.isPending ? (
      <p role="status" className="text-base text-text-2">
        {t('common:status.loading')}
      </p>
    ) : (
      <TypeChoice
        types={types.data ?? []}
        added={new Set(services.data?.map((s) => s.adapterType))}
        value={picked}
        onChange={setPicked}
      />
    ),
    next: t(types.isError ? 'services.wizard.check.again' : 'services.wizard.choose.next'),
    ready: types.isError || type !== undefined,
  }

  const how = type && type.typeId in HOW ? HOW[type.typeId as keyof typeof HOW] : null
  const connection: Omit<WizardStep, 'id' | 'label'> = {
    heading: t('services.wizard.connect.heading', { name: type?.displayName }),
    content: type && (
      <>
        {failure && <ErrorBanner key={failure.code} code={failure.code} />}
        {failure?.unclear && (
          <p className="text-base text-text-2">{t('services.wizard.connect.unclear')}</p>
        )}
        {(how || !type.needsCredential) && (
          <p className="text-base text-text-2">
            {t(`services.wizard.connect.how.${how ?? 'open'}`, { name: type.displayName })}
            {type.typeId === 'tmdb' && (
              <>
                {' '}
                <a
                  href={TMDB_API_PAGE}
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex items-center gap-1 rounded-control text-text underline underline-offset-4 transition-colors hover:text-text-2"
                >
                  {t('services.wizard.connect.tmdbLink')}
                  <ExternalLinkIcon aria-hidden className="size-3.5" />
                  <span className="sr-only">{t('common:wizard.newTab')}</span>
                </a>
              </>
            )}
          </p>
        )}
        {/* TMDB's own page is linked above, and a public service needs nothing. */}
        {type.needsCredential && type.typeId !== 'tmdb' && (
          <AdminDocsLink topic="addressAndKey" className="-mt-3" />
        )}
        <ConnectionFields form={form} typeId={type.typeId} type={type} />
      </>
    ),
    next: t('services.wizard.connect.next'),
  }

  const steps: WizardStep[] = [
    { id: 'choose', label: t('services.wizard.steps.choose'), ...choose },
    { id: 'connect', label: t('services.wizard.steps.connect'), ...connection },
    { id: 'check', label: t('services.wizard.steps.check'), ...checkStep() },
  ]
  // Before the choice every step shows; a type without libraries ends with the check.
  if (!type || hasLibraries(type)) {
    const { onNext: _, pending: __, dirty: ___, ...content } = libraries
    steps.push({ id: 'libraries', label: t('services.wizard.steps.libraries'), ...content })
  }

  function checkStep(): Omit<WizardStep, 'id' | 'label'> {
    const text = (content: ReactNode) => <p className="text-base text-text-2">{content}</p>
    if (failed) {
      const login = outcome.code === 'credentials_invalid' && takesLogin(type)
      return {
        heading: t('services.wizard.check.failed', { name }),
        content: (
          <>
            <CheckResult
              outcome={login ? { ...outcome, message: t('services.wizard.check.login') } : outcome}
            />
            {text(
              cleanup === null
                ? t('services.wizard.check.cleaning')
                : t(
                    cleanup === 'removed'
                      ? 'services.wizard.check.nothingSaved'
                      : 'services.wizard.check.leftover',
                    { name },
                  ),
            )}
          </>
        ),
        next: t('services.wizard.check.correct'),
        other: { label: t('services.wizard.check.again'), onClick: () => void connect() },
      }
    }
    if (putOff) {
      return {
        heading: t('services.wizard.check.putOff', { name }),
        content: (
          <>
            <CheckResult
              outcome={
                outcome.unfinished
                  ? outcome
                  : { ...outcome, message: t('services.wizard.check.putOffReason') }
              }
            />
            {text(t('services.wizard.check.putOffText', { name }))}
          </>
        ),
        next: t('services.wizard.check.checkAgain'),
        other: { label: t('services.wizard.later'), onClick: onClose },
      }
    }
    if (!connected) {
      return {
        heading: t('services.wizard.check.checking', { name }),
        content: (
          <>
            <CheckResult outcome={outcome} />
            {text(t('services.wizard.check.checkingText', { name }))}
          </>
        ),
        close: t('services.wizard.close'),
      }
    }
    const warning = outcome.tone === 'warn'
    const common = {
      heading: t(warning ? 'services.wizard.check.warning' : 'services.wizard.check.ok', { name }),
      other: { label: t('services.wizard.done'), onClick: onClose },
    }
    const result = (
      <>
        <CheckResult outcome={outcome} />
        {warning && text(t('services.wizard.check.warningText', { name }))}
      </>
    )
    if (hasLibraries(type)) {
      return { ...common, content: result, next: t('services.wizard.check.libraries') }
    }
    const [first] = type?.categories ?? []
    if (!type || !first) {
      return {
        heading: common.heading,
        content: result,
        close: t('services.wizard.done'),
      }
    }
    return {
      ...common,
      content: (
        <>
          {result}
          {text(
            t(
              type.capabilities.includes('requests')
                ? 'services.wizard.check.nextSource'
                : 'services.wizard.check.nextCatalog',
              {
                name,
                categories: formatAndList(
                  type.categories.map((c: CategoryName) => t(`common:categories.${c}`)),
                ),
              },
            ),
          )}
        </>
      ),
      next: t('services.wizard.check.setUp', { category: t(`common:categories.${first}`) }),
    }
  }

  const next = () => {
    if (step === 'choose') {
      if (types.isError) void types.refetch()
      if (!type) return
      if (formType !== type.typeId) {
        form.reset(defaults(type))
        setFormType(type.typeId)
        setFailure(null)
      }
      setStep('connect')
    } else if (step === 'connect') {
      void connect()
    } else if (step === 'libraries') {
      libraries.onNext()
    } else if (failed) {
      setStep('connect')
    } else if (putOff) {
      void checkAgain()
    } else if (hasLibraries(type)) {
      setStep('libraries')
    } else if (type?.categories[0]) {
      void navigate(`/admin/media/categories/${type.categories[0]}`)
    }
  }

  return (
    <Wizard
      open={open}
      title={t('services.add')}
      steps={steps}
      current={step}
      onNext={next}
      onBack={step === 'connect' ? () => setStep('choose') : undefined}
      onClose={onClose}
      onClosed={onClosed}
      dirty={step === 'libraries' ? libraries.dirty : isDirty && (saved === null || failed)}
      pending={isSubmitting || check.isPending || (failed && cleanup === null) || libraries.pending}
    />
  )
}

/** The types as cards, grouped by what they are for; one choice across all groups. */
function TypeChoice({
  types,
  added,
  value,
  onChange,
}: {
  types: ServiceType[]
  added: Set<string>
  value: string | null
  onChange: (typeId: string) => void
}) {
  const { t } = useTranslation(['admin', 'common'])
  return SERVICE_GROUPS.map((group) => {
    const members = types.filter((type) => serviceGroup(type) === group)
    if (members.length === 0) return null
    return (
      <fieldset key={group} className="min-w-0">
        <legend className="mb-2 text-sm font-semibold text-text">
          {group === 'private'
            ? t('common:categories.adult')
            : t(`services.wizard.choose.groups.${group}`)}
        </legend>
        <div className="grid gap-2 sm:grid-cols-2">
          {members.map((type) => {
            const there = added.has(type.typeId)
            const full = there && oneIsEnough(type.typeId)
            return (
              <label
                key={type.typeId}
                className={cn(
                  'flex cursor-pointer items-start gap-3 rounded-card border border-line bg-night-1 px-4 py-3 transition-colors',
                  'has-checked:border-text has-disabled:cursor-not-allowed has-focus-visible:outline-2 has-focus-visible:outline-polaris',
                )}
              >
                <input
                  type="radio"
                  name="service-type"
                  checked={value === type.typeId}
                  disabled={full}
                  onChange={() => onChange(type.typeId)}
                  className="mt-1 size-4 shrink-0 accent-text outline-none"
                />
                <span className="flex min-w-0 flex-1 flex-col gap-1">
                  <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <span
                      className={cn('text-base font-semibold', full ? 'text-text-2' : 'text-text')}
                    >
                      {type.displayName}
                    </span>{' '}
                    {there && !full && (
                      <StatusChip tone="neutral">{t('services.wizard.choose.added')}</StatusChip>
                    )}
                  </span>{' '}
                  <span className="text-sm text-text-2">
                    {full
                      ? t('services.wizard.choose.oneOnly')
                      : t(`services.wizard.types.${type.typeId as 'radarr'}`, { defaultValue: '' })}
                  </span>
                </span>
              </label>
            )
          })}
        </div>
      </fieldset>
    )
  })
}

import { LoaderCircleIcon, TriangleAlertIcon } from 'lucide-react'
import { type ReactNode, useId, useState } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Link, useNavigate } from 'react-router'

import { type CategoryName, useAddConsumer, useCategories } from '@/api/categories'
import { ApiError, useApiErrorMessage } from '@/api/errors'
import {
  type Library,
  useRescanLibraries,
  useServiceLibraries,
  useSetLibraryIgnored,
  useSetRoleLibraries,
} from '@/api/libraries'
import type { Service, ServiceType } from '@/api/services'
import { CategoryDot } from '@/components/CategoryDot'
import { ErrorNotice } from '@/components/members'
import { Checkbox } from '@/components/ui/checkbox'
import { NativeSelect } from '@/components/ui/native-select'
import type { WizardStep } from '@/components/Wizard'
import { formatAndList } from '@/lib/format'
import { libraryAllowed, libraryFits } from '@/lib/libraries'
import { serviceErrorKey } from '@/lib/services'

/** A library's place: a category, none at all, or '' while that is open. */
type Place = CategoryName | 'none' | ''

/** The one chosen category that fits a library for certain. The private one is never guessed. */
function suggestion(library: Library, categories: CategoryName[]): Place {
  if (library.content === 'other') return ''
  const fitting = categories.filter((c) => c !== 'adult' && libraryFits(c, library.content))
  return fitting.length === 1 && fitting[0] ? fitting[0] : ''
}

/**
 * The last step of adding a media server: what it is used for, then which of its libraries belongs
 * where. Starr reads the libraries of a server only once a category uses it, so that comes first.
 */
export function useLibrariesStep({
  service,
  type,
  onClose,
}: {
  /** The connected service; null until then. */
  service: Service | null
  type: ServiceType | undefined
  onClose: () => void
}): Omit<WizardStep, 'id' | 'label'> & { onNext: () => void; pending: boolean; dirty: boolean } {
  const { t } = useTranslation(['admin', 'common'])
  const navigate = useNavigate()
  const errorMessage = useApiErrorMessage()
  const categories = useCategories()
  const settings = categories.data ?? []
  const addConsumer = useAddConsumer()
  const setLibraries = useSetRoleLibraries()
  const setIgnored = useSetLibraryIgnored()
  const rescan = useRescanLibraries()

  const [stage, setStage] = useState<'ask' | 'read' | 'end'>('ask')
  const [picked, setPicked] = useState<CategoryName[]>([])
  const [places, setPlaces] = useState<Record<string, Place>>({})
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState<string | null>(null)
  /** When the listing that failed was made: the next one is newer. */
  const [failedAt, setFailedAt] = useState<string | null>(null)

  const serviceId = service?.id ?? null
  const reading = stage === 'read'
  const [polling, setPolling] = useState(true)
  const listing = useServiceLibraries(stage === 'ask' ? null : serviceId, reading && polling).data
  const listed = listing?.listedAt != null && listing.listedAt !== failedAt
  if (reading && polling === listed) setPolling(!listed)

  const name = service?.name ?? ''
  const label = (category: CategoryName) => t(`common:categories.${category}`)
  // The private category only where the admin has opened it.
  const offered = (type?.categories ?? []).filter(
    (c) => c !== 'adult' || settings.some((s) => s.category === c && s.enabled),
  )
  const only = offered.length === 1 ? offered[0] : undefined
  const chosen = only ? [only] : offered.filter((c) => picked.includes(c))
  const libraries = listing?.libraries ?? []
  const placeOf = (library: Library) => places[library.id] ?? suggestion(library, chosen)

  /** Run the calls of one button; a failure is said in the step, which stays. */
  const run = async (work: () => Promise<void>) => {
    setFailure(null)
    setBusy(true)
    try {
      await work()
    } catch (error) {
      setFailure(errorMessage(error))
    } finally {
      setBusy(false)
    }
  }
  const read = (id: number) =>
    run(async () => {
      for (const category of chosen) {
        const entry = settings.find((s) => s.category === category)
        // Already there from a try that got only half way.
        if (entry?.consumers.some((c) => c.serviceId === id)) continue
        await addConsumer.mutateAsync({ category, serviceId: id })
      }
      setStage('read')
    })
  const readAgain = (id: number) =>
    run(async () => {
      await rescan.mutateAsync({
        serviceId: id,
        withAccounts: type?.capabilities.includes('accounts') ?? true,
      })
      setFailedAt(listing?.listedAt ?? null)
    })
  const save = (id: number) =>
    run(async () => {
      const roles = chosen.map((category) => {
        const role = settings
          .find((s) => s.category === category)
          ?.consumers.find((c) => c.serviceId === id)
        if (!role) throw new ApiError('unavailable', 0)
        return {
          category,
          roleId: role.id,
          now: role.libraries.map((l) => l.id),
          wanted: libraries.filter((l) => placeOf(l) === category).map((l) => l.id),
        }
      })
      // A save that got only half way may have put a library elsewhere: the server takes it for one
      // category at a time, so first out, then in.
      for (const { category, roleId, now, wanted } of roles) {
        const kept = now.filter((l) => wanted.includes(l))
        if (kept.length < now.length) {
          await setLibraries.mutateAsync({ category, roleId, libraryIds: kept })
        }
      }
      for (const { category, roleId, now, wanted } of roles) {
        if (wanted.some((l) => !now.includes(l))) {
          await setLibraries.mutateAsync({ category, roleId, libraryIds: wanted })
        }
      }
      for (const library of libraries) {
        const ignored = placeOf(library) === 'none'
        if (ignored === (library.ignoredAt != null)) continue
        await setIgnored.mutateAsync({ serviceId: id, libraryId: library.id, ignored })
      }
      setStage('end')
    })

  const text = (content: ReactNode) => <p className="text-base text-text-2">{content}</p>
  const notice = failure && <ErrorNotice>{failure}</ErrorNotice>
  const later = { label: t('services.wizard.later'), onClick: onClose }
  const done = { label: t('services.wizard.done'), onClick: onClose }
  const setUp = (category: CategoryName | undefined) =>
    category && {
      next: t('services.wizard.check.setUp', { category: label(category) }),
      onNext: () => void navigate(`/admin/media/categories/${category}`),
    }
  const base = { pending: busy, dirty: false, onNext: () => {} }

  if (serviceId === null) return { ...base, heading: '', content: null }

  // What is there already decides what is sent: nothing goes on without it.
  if (!categories.data) {
    return {
      ...base,
      heading: t('services.wizard.libraries.askHeading', { name }),
      content: categories.isError ? (
        <ErrorNotice>{errorMessage(categories.error)}</ErrorNotice>
      ) : (
        <p role="status" className="text-base text-text-2">
          {t('common:status.loading')}
        </p>
      ),
      next: t('services.wizard.check.again'),
      ready: categories.isError,
      onNext: () => void categories.refetch(),
      other: later,
    }
  }

  if (stage === 'ask') {
    return {
      ...base,
      heading: t('services.wizard.libraries.askHeading', { name }),
      content: (
        <>
          {notice}
          {only
            ? text(t('services.wizard.libraries.askOne', { name, category: label(only) }))
            : text(t('services.wizard.libraries.askText', { name }))}
          {!only && (
            <fieldset className="grid gap-2 sm:grid-cols-2">
              <legend className="sr-only">{t('services.wizard.libraries.askLabel')}</legend>
              {offered.map((category) => (
                <CategoryChoice
                  key={category}
                  category={category}
                  checked={picked.includes(category)}
                  onChange={(on) =>
                    setPicked((now) =>
                      on ? [...now, category] : now.filter((c) => c !== category),
                    )
                  }
                />
              ))}
            </fieldset>
          )}
        </>
      ),
      next: t('services.wizard.libraries.read'),
      ready: chosen.length > 0,
      onNext: () => void read(serviceId),
      other: later,
    }
  }

  if (stage === 'end') {
    const off = chosen.filter((c) => !settings.find((s) => s.category === c)?.enabled)
    const undecided = libraries.some((l) => placeOf(l) === '')
    // A server that also takes requests, in a category that has no source yet.
    const source = type?.capabilities.includes('requests')
      ? chosen.find((c) => settings.some((s) => s.category === c && s.sourceFlow && !s.source))
      : undefined
    const todo = setUp(off[0] ?? source)
    const link = (to: string) => (
      <Link
        to={to}
        className="rounded-control text-text underline underline-offset-4 transition-colors hover:text-text-2"
      />
    )
    return {
      ...base,
      heading: t('services.wizard.libraries.endHeading', { name }),
      content: (
        <>
          {off.length > 0 &&
            text(
              t('services.wizard.libraries.endOff', { categories: formatAndList(off.map(label)) }),
            )}
          {source && text(t('services.wizard.libraries.endSource', { name }))}
          {undecided &&
            text(
              <Trans
                t={t}
                i18nKey="services.wizard.libraries.endUndecided"
                components={{ inbox: link('/admin/inbox') }}
              />,
            )}
          {type?.capabilities.includes('accounts') &&
            text(
              <Trans
                t={t}
                i18nKey="services.wizard.libraries.endAccounts"
                values={{ name }}
                components={{ accounts: link(`/admin/media/accounts?service=${serviceId}`) }}
              />,
            )}
        </>
      ),
      ...(todo ? { ...todo, other: done } : { close: t('services.wizard.done') }),
    }
  }

  if (!listed) {
    return {
      ...base,
      heading: t('services.wizard.libraries.readingHeading'),
      content: (
        <>
          <p role="status" className="flex items-center gap-2.5 text-base text-text">
            <LoaderCircleIcon
              aria-hidden
              className="size-4 shrink-0 text-info motion-safe:animate-spin"
            />
            {name}
          </p>
          {text(t('services.wizard.libraries.readingText'))}
        </>
      ),
      close: t('services.wizard.close'),
    }
  }

  if (listing.error) {
    return {
      ...base,
      heading: t('services.wizard.libraries.failedHeading'),
      content: (
        <>
          <ErrorNotice>
            {failure ??
              t(serviceErrorKey(listing.error), { defaultValue: t('services.errors.unknown') })}
          </ErrorNotice>
          {text(t('services.wizard.libraries.failedText', { name }))}
        </>
      ),
      next: t('services.wizard.check.again'),
      onNext: () => void readAgain(serviceId),
      other: later,
    }
  }

  if (libraries.length === 0) {
    return {
      ...base,
      heading: t('services.wizard.libraries.emptyHeading', { name }),
      content: text(t('services.wizard.libraries.emptyText', { name })),
      close: t('services.wizard.done'),
    }
  }

  return {
    ...base,
    dirty: Object.keys(places).length > 0,
    heading: t('services.wizard.libraries.mapHeading'),
    content: (
      <>
        {notice}
        {text(t('services.wizard.libraries.mapText'))}
        <ul className="flex flex-col divide-y divide-line rounded-card border border-line bg-night-0">
          {libraries.map((library) => (
            <LibraryRow
              key={library.id}
              library={library}
              categories={chosen.filter((c) => libraryAllowed(c, library.content))}
              value={placeOf(library)}
              onChange={(place) => setPlaces((now) => ({ ...now, [library.id]: place }))}
            />
          ))}
        </ul>
      </>
    ),
    next: t('services.wizard.libraries.save'),
    onNext: () => void save(serviceId),
    other: later,
  }
}

function CategoryChoice({
  category,
  checked,
  onChange,
}: {
  category: CategoryName
  checked: boolean
  onChange: (on: boolean) => void
}) {
  const { t } = useTranslation()
  const id = useId()
  return (
    <label
      htmlFor={id}
      className="flex min-h-14 cursor-pointer items-center gap-3 rounded-card border border-line bg-night-1 px-4 py-3 text-base font-semibold text-text transition-colors has-data-[state=checked]:border-text"
    >
      <Checkbox id={id} checked={checked} onCheckedChange={(on) => onChange(on === true)} />
      <CategoryDot category={category} />
      {t(`categories.${category}`)}
    </label>
  )
}

function LibraryRow({
  library,
  categories,
  value,
  onChange,
}: {
  library: Library
  categories: CategoryName[]
  value: Place
  onChange: (place: Place) => void
}) {
  const { t } = useTranslation(['admin', 'common'])
  const id = useId()
  const mismatch = value !== '' && value !== 'none' && !libraryFits(value, library.content)
  return (
    <li className="flex flex-col gap-2 px-4 py-3 sm:flex-row sm:items-center sm:justify-between sm:gap-4">
      <div className="flex min-w-0 flex-1 flex-col leading-tight">
        <label htmlFor={id} className="truncate text-base font-medium text-text">
          {library.name}
        </label>
        <span className="text-sm text-text-3">
          {t(`categories.libraries.content.${library.content}`)}
        </span>
        {mismatch && (
          <span className="mt-1 flex items-center gap-1.5 text-sm text-warn">
            <TriangleAlertIcon aria-hidden className="size-3.5 shrink-0" />
            {t('categories.libraries.mismatch', {
              content: t(`categories.libraries.content.${library.content}`),
              category: t(`common:categories.${value}`),
            })}
          </span>
        )}
      </div>
      <div className="grid sm:w-56">
        <NativeSelect
          id={id}
          value={value}
          onChange={(event) => onChange(event.target.value as Place)}
        >
          <option value="">{t('services.wizard.libraries.undecided')}</option>
          {categories.map((category) => (
            <option key={category} value={category}>
              {t(`common:categories.${category}`)}
            </option>
          ))}
          <option value="none">{t('services.wizard.libraries.none')}</option>
        </NativeSelect>
      </div>
    </li>
  )
}

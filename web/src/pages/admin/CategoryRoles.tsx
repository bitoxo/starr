import {
  ArrowLeftRightIcon,
  ArrowUpIcon,
  PlusIcon,
  StarIcon,
  Trash2Icon,
  TriangleAlertIcon,
} from 'lucide-react'
import { type ReactNode, useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'

import {
  type CategoryName,
  type CategorySettings,
  type RoleKind,
  type SourceSwitchPreview,
  fetchSourceSwitchPreview,
  useAddRole,
  useChooseWishlist,
  useRemoveRole,
  useSetDefaultCatalog,
  useSetSource,
} from '@/api/categories'
import { ConfirmRequired, type Effect, useApiErrorMessage } from '@/api/errors'
import { useLeavingLidarr } from '@/api/leavingLidarr'
import { type Service, type ServiceType, useServiceTypes, useServices } from '@/api/services'
import { ActionButton } from '@/components/ActionButton'
import { ConfirmDialog, EffectList } from '@/components/ConfirmDialog'
import { LastMusicServerNote } from '@/components/LastMusicServerNote'
import { SelectField } from '@/components/MultiSelect'
import { StatusChip } from '@/components/StatusChip'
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
import { withoutRole } from '@/lib/accountChanges'
import { useAnchor } from '@/lib/anchor'
import { OPEN_MUSIC } from '@/lib/attention'
import { formatOrList } from '@/lib/format'
import { MUSIC_SERVER, onWishlist } from '@/lib/services'
import { cn } from '@/lib/utils'

import { AddedServerChanges, CategoryAccountChanges } from './AccountChanges'
import { AdminDocsLink } from './AdminDocsLink'
import { useLeaving } from './LeavingLidarr'
import { RoleLibraries } from './LibraryPicker'
import { WritesControl } from './WritesControl'

const CAPABILITY: Record<RoleKind, string> = {
  catalog: 'metadata',
  source: 'requests',
  consume: 'libraries',
}

/** Services that may take `kind` in `category`, not already in that role. */
function candidates(
  services: Service[],
  types: ServiceType[],
  category: CategoryName,
  kind: RoleKind,
  taken: number[],
) {
  return services.filter((s) => {
    const type = types.find((ty) => ty.typeId === s.adapterType)
    return (
      type !== undefined &&
      type.capabilities.includes(CAPABILITY[kind]) &&
      type.categories.includes(category) &&
      !taken.includes(s.id)
    )
  })
}

/** The catalogs of a category and where members open it; between them its `source`, if it stands here. */
export function RolesEditor({
  settings,
  source,
}: {
  settings: CategorySettings
  source?: ReactNode
}) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const services = useServices().data ?? []
  const types = useServiceTypes().data ?? []
  const category = settings.category
  const addRole = useAddRole(category)
  const removeRole = useRemoveRole(category)
  const setDefault = useSetDefaultCatalog(category)
  // A catalog or a server to watch in: settings that go with it are named first.
  const [roleRemoval, setRoleRemoval] = useState<{
    id: number
    name: string
    kind: 'catalog' | 'consume'
    serviceId?: number
  } | null>(null)
  const categoryName = t(`common:categories.${category}`)
  const typeName = (id: string) => types.find((ty) => ty.typeId === id)?.displayName ?? id
  const run = async (action: () => Promise<unknown>) => {
    try {
      await action()
    } catch (err) {
      toast.error(errorMessage(err))
    }
  }
  const pick = (kind: RoleKind, taken: number[]) =>
    candidates(services, types, category, kind, taken)
  // The kinds of service members could watch or listen in for this category.
  const consumeTypes = types
    .filter(
      (ty) => ty.capabilities.includes(CAPABILITY.consume) && ty.categories.includes(category),
    )
    .map((ty) => ty.displayName)
  // Music's catalogs in their priority: the default first.
  const music = category === 'music'
  // Priorities only mean something with both music catalogs.
  const twoMusic = music && settings.catalogs.length > 1
  const catalogs = music
    ? [...settings.catalogs].sort((a, b) => Number(b.isDefault) - Number(a.isDefault))
    : settings.catalogs
  const serviceOf = (id: number) => services.find((s) => s.id === id)
  return (
    <div className="flex flex-col divide-y divide-line">
      {settings.catalogFlow && (
        <RoleRow
          label={t('categories.roles.catalog')}
          hint={t(
            twoMusic
              ? 'categories.roles.priorityHint'
              : music
                ? 'categories.roles.catalogHintMusic'
                : 'categories.roles.catalogHint',
          )}
        >
          {catalogs.map((c, index) => (
            <RoleItem
              key={c.id}
              name={c.serviceName}
              type={typeName(c.adapterType)}
              badge={
                twoMusic ? (
                  // Music's catalogs go by priority: the default is priority 1.
                  <>
                    <StatusChip tone="neutral">
                      {t('categories.roles.priority', { rank: index + 1 })}
                    </StatusChip>
                    {!c.isDefault && (
                      <ActionButton
                        variant="ghost"
                        size="sm"
                        busy={setDefault.isPending && setDefault.variables === c.id}
                        blocked={setDefault.isPending}
                        icon={<ArrowUpIcon aria-hidden />}
                        onClick={() => run(() => setDefault.mutateAsync(c.id))}
                      >
                        {t('categories.roles.makeFirst')}
                      </ActionButton>
                    )}
                  </>
                ) : c.isDefault ? (
                  <StatusChip tone="neutral">{t('categories.roles.default')}</StatusChip>
                ) : (
                  <ActionButton
                    variant="ghost"
                    size="sm"
                    busy={setDefault.isPending && setDefault.variables === c.id}
                    blocked={setDefault.isPending}
                    icon={<StarIcon aria-hidden />}
                    onClick={() => run(() => setDefault.mutateAsync(c.id))}
                  >
                    {t('categories.roles.makeDefault')}
                  </ActionButton>
                )
              }
              onRemove={() => setRoleRemoval({ id: c.id, name: c.serviceName, kind: 'catalog' })}
            />
          ))}
          <AddRole
            kind="catalog"
            hasItems={settings.catalogs.length > 0}
            options={pick(
              'catalog',
              settings.catalogs.map((c) => c.serviceId),
            )}
            onAdd={(serviceId) => run(() => addRole.mutateAsync({ kind: 'catalog', serviceId }))}
          />
        </RoleRow>
      )}
      {source}
      <RoleRow
        id="open-in"
        label={t('categories.roles.consume')}
        hint={t('categories.roles.consumeHint')}
      >
        {settings.consumers.map((c) => (
          <RoleItem
            key={c.id}
            name={c.serviceName}
            type={typeName(c.adapterType)}
            note={
              <div className="flex flex-col gap-2">
                <ConsumerWrites service={serviceOf(c.serviceId)} />
                <RoleLibraries category={category} consumer={c} />
                {services.some((s) => s.id === c.serviceId && !s.publicUrl) && (
                  <p role="note" className="flex items-start gap-2 text-sm text-warn">
                    <TriangleAlertIcon aria-hidden className="mt-0.5 size-4 shrink-0" />
                    {t('categories.roles.noPublicUrl')}
                  </p>
                )}
              </div>
            }
            onRemove={() =>
              setRoleRemoval({
                id: c.id,
                name: c.serviceName,
                kind: 'consume',
                serviceId: c.serviceId,
              })
            }
          />
        ))}
        <AddRole
          kind="consume"
          empty={
            types.length === 0
              ? undefined
              : consumeTypes.length === 0
                ? t('categories.roles.noCandidates.notServedYet', { category: categoryName })
                : t('categories.roles.noCandidates.consumeOf', {
                    types: formatOrList(consumeTypes),
                  })
          }
          hasItems={settings.consumers.length > 0}
          options={pick(
            'consume',
            settings.consumers.map((c) => c.serviceId),
          )}
          onAdd={(serviceId) => run(() => addRole.mutateAsync({ kind: 'consume', serviceId }))}
          note={(service) => <AddedServerChanges service={service} category={category} />}
        />
      </RoleRow>
      <ConfirmDialog
        open={roleRemoval !== null}
        onOpenChange={(open) => !open && setRoleRemoval(null)}
        title={
          roleRemoval
            ? t(`categories.removeRole.title_${roleRemoval.kind}`, {
                name: roleRemoval.name,
                category: categoryName,
              })
            : ''
        }
        confirmLabel={t('categories.removeRole.confirm')}
        pending={removeRole.isPending}
        onConfirm={() =>
          roleRemoval &&
          run(async () => {
            await removeRole.mutateAsync({ id: roleRemoval.id })
            toast(
              t('categories.removeRole.done', { name: roleRemoval.name, category: categoryName }),
            )
            setRoleRemoval(null)
          })
        }
      >
        {roleRemoval?.kind === 'catalog' && (
          <>
            <p className="text-sm text-text-2">{t('categories.removeRole.catalogSettings')}</p>
            <p className="text-sm text-text-2">
              {settings.catalogs.length === 1
                ? t('categories.removeRole.lastCatalog', { category: categoryName })
                : t('categories.removeRole.otherCatalogs')}
            </p>
          </>
        )}
        {roleRemoval?.kind === 'consume' && (
          <>
            <p className="text-sm text-text-2">
              {t('categories.removeRole.consume', {
                name: roleRemoval.name,
                category: categoryName,
              })}
            </p>
            {category === 'music' && <LastMusicServerNote serviceId={roleRemoval.serviceId} />}
            <CategoryAccountChanges after={(all) => withoutRole(all, roleRemoval.id)} />
          </>
        )}
      </ConfirmDialog>
    </div>
  )
}

/** Where approved requests of a category go: one service, or for music Lidarr or Starr. */
export function SourceEditor({ settings }: { settings: CategorySettings }) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const services = useServices().data ?? []
  const types = useServiceTypes().data ?? []
  const category = settings.category
  const addRole = useAddRole(category)
  const removeRole = useRemoveRole(category)
  const [switching, setSwitching] = useState(false)
  // Removing the source asks first, naming what the server says happens.
  const [removal, setRemoval] = useState<Effect[] | null>(null)
  const run = async (action: () => Promise<unknown>) => {
    try {
      await action()
    } catch (err) {
      toast.error(errorMessage(err))
    }
  }
  const pick = (taken: number[]) => candidates(services, types, category, 'source', taken)
  const music = category === 'music'
  const source = settings.source
  const sourceService = services.find((s) => s.id === source?.serviceId)
  const sourceType = types.find((ty) => ty.typeId === source?.adapterType)
  const wishlist = onWishlist(settings)
  // Starr is no service with a name to show.
  const sourceName = wishlist ? t('categories.wishlist.name') : (source?.serviceName ?? '')
  const context = wishlist ? 'wishlist' : undefined
  const removeSource = () =>
    source &&
    run(async () => {
      try {
        await removeRole.mutateAsync({ id: source.id })
        toast(t('categories.removeSource.done', { name: sourceName, context }))
      } catch (error) {
        if (!(error instanceof ConfirmRequired)) throw error
        setRemoval(error.effects)
      }
    })
  const sourceItem = source ? (
    <RoleItem
      name={source.serviceName}
      type={sourceType?.displayName ?? source.adapterType}
      badge={
        <>
          {/* Nothing to switch to: disabled, with the reason. */}
          <Button
            variant="ghost"
            size="sm"
            disabled={pick([source.serviceId]).length === 0}
            title={
              pick([source.serviceId]).length === 0
                ? t('categories.roles.noCandidates.source')
                : undefined
            }
            onClick={() => setSwitching(true)}
          >
            <ArrowLeftRightIcon aria-hidden />
            {t('categories.roles.switch')}
          </Button>
        </>
      }
      note={sourceService && <WritesControl service={sourceService} />}
      onRemove={removeSource}
    />
  ) : (
    <AddRole
      kind="source"
      empty={music ? t('categories.lidarr.missing') : undefined}
      options={pick([])}
      onAdd={(serviceId) => run(() => addRole.mutateAsync({ kind: 'source', serviceId }))}
    />
  )

  return (
    <>
      {music ? (
        <MusicSource
          settings={settings}
          lidarr={sourceItem}
          hasLidarr={pick([]).length > 0}
          onUseLidarr={() => setSwitching(true)}
          onRemove={removeSource}
        />
      ) : (
        sourceItem
      )}
      <ConfirmDialog
        open={source != null && removal !== null}
        onOpenChange={(open) => !open && setRemoval(null)}
        title={t('categories.removeSource.title', {
          name: sourceName,
          category: t(`common:categories.${category}`),
        })}
        confirmLabel={t('categories.removeSource.confirm')}
        pending={removeRole.isPending}
        onConfirm={() =>
          source &&
          run(async () => {
            await removeRole.mutateAsync({ id: source.id, confirm: true })
            setRemoval(null)
            toast(t('categories.removeSource.done', { name: sourceName, context }))
          })
        }
      >
        <EffectList effects={removal ?? []} service={sourceName} wishlist={wishlist} />
        <p className="text-sm text-text-3">
          {t('categories.removeSource.switchHint', { context })}
        </p>
      </ConfirmDialog>
      {source && (
        <SwitchSourceDialog
          open={switching}
          onOpenChange={setSwitching}
          category={category}
          from={sourceName}
          options={pick([source.serviceId])}
        />
      )}
    </>
  )
}

/**
 * Where approved albums go: Lidarr fetches them, or Starr takes them over, and the admin's own
 * services or the admin bring the files. Each says in one sentence what it means.
 */
function MusicSource({
  settings,
  lidarr,
  hasLidarr,
  onUseLidarr,
  onRemove,
}: {
  settings: CategorySettings
  /** Lidarr as the source, or the way to set it; shown unless Starr is chosen. */
  lidarr: ReactNode
  hasLidarr: boolean
  onUseLidarr: () => void
  onRemove: () => void
}) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const choose = useChooseWishlist()
  // Replacing Lidarr asks first, naming what the server says happens.
  const [effects, setEffects] = useState<Effect[] | null>(null)
  const missingId = useId()
  const wishlist = onWishlist(settings)
  const noServer = settings.consumers.length === 0
  const name = t('categories.wishlist.name')
  // On the way out of Lidarr the card above can have this button; known first, so it never jumps.
  const placeKnown = !useLeavingLidarr().isPending
  const isNextStep = useLeaving()?.next.step.step === 'first_album'
  const use = async (confirm?: boolean) => {
    try {
      await choose.mutateAsync({ confirm })
      setEffects(null)
      toast(t('categories.wishlist.chosen'))
    } catch (error) {
      if (error instanceof ConfirmRequired) setEffects(error.effects)
      else toast.error(errorMessage(error))
    }
  }

  return (
    <>
      <SourceOption
        name={t('categories.lidarr.name')}
        text={t('categories.lidarr.text')}
        used={settings.source != null && !wishlist}
      >
        {!wishlist ? (
          lidarr
        ) : hasLidarr ? (
          <Button className="self-start" onClick={onUseLidarr}>
            {t('categories.lidarr.use')}
          </Button>
        ) : (
          <p className="text-sm text-text-3">{t('categories.lidarr.missing')}</p>
        )}
      </SourceOption>
      <SourceOption name={name} text={t('categories.wishlist.text')} used={wishlist}>
        <AdminDocsLink topic="withoutLidarr" className="-mt-2" />
        {wishlist ? (
          <div className="flex flex-wrap items-center gap-2">
            {placeKnown && !isNextStep && (
              <Button asChild>
                <Link to={OPEN_MUSIC}>{t('categories.wishlist.open')}</Link>
              </Button>
            )}
            <Button
              variant="ghost"
              size="icon"
              aria-label={t('categories.roles.remove', { name })}
              title={t('categories.roles.removeShort')}
              className="ml-auto hover:text-bad"
              onClick={onRemove}
            >
              <Trash2Icon aria-hidden />
            </Button>
          </div>
        ) : (
          <>
            <ActionButton
              className="self-start"
              busy={choose.isPending}
              disabled={noServer}
              aria-describedby={noServer ? missingId : undefined}
              onClick={() => void use()}
            >
              {t('categories.wishlist.use')}
            </ActionButton>
            {noServer && (
              <p id={missingId} className="flex items-start gap-2 text-sm text-warn">
                <TriangleAlertIcon aria-hidden className="mt-0.5 size-4 shrink-0" />
                <span>
                  {t('categories.wishlist.needsServer')}{' '}
                  <Link to={MUSIC_SERVER} className="underline underline-offset-2">
                    {t('musicSettings.chooseServer')}
                  </Link>
                </span>
              </p>
            )}
          </>
        )}
      </SourceOption>
      <p className="text-sm text-text-3">{t('categories.wishlist.switching')}</p>
      <ConfirmDialog
        open={effects !== null}
        onOpenChange={(open) => !open && setEffects(null)}
        title={t('categories.wishlist.confirmTitle')}
        confirmLabel={t('categories.wishlist.use')}
        tone="primary"
        pending={choose.isPending}
        onConfirm={() => void use(true)}
      >
        <EffectList effects={effects ?? []} service={settings.source?.serviceName ?? ''} />
      </ConfirmDialog>
    </>
  )
}

/** One way to get music: its name, what it means, and what to do about it. */
function SourceOption({
  name,
  text,
  used,
  children,
}: {
  name: string
  text: string
  used: boolean
  children: ReactNode
}) {
  const { t } = useTranslation('admin')
  return (
    <section
      aria-label={name}
      className={cn(
        'flex flex-col gap-3 rounded-card border px-4 py-3',
        used ? 'border-text-3' : 'border-line',
      )}
    >
      <div>
        <div className="flex flex-wrap items-center gap-2">
          <h3 className="font-medium text-text">{name}</h3>
          {used && <StatusChip tone="ok">{t('categories.roles.inUse')}</StatusChip>}
        </div>
        <p className="max-w-prose text-sm text-text-2">{text}</p>
      </div>
      {children}
    </section>
  )
}

export function RoleRow({
  id,
  label,
  hint,
  children,
}: {
  id?: string
  label: string
  hint: string
  children: ReactNode
}) {
  const block = useAnchor<HTMLDivElement>(MUSIC_SERVER.hash, id === MUSIC_SERVER.hash.slice(1))
  return (
    <div
      ref={block}
      id={id}
      className="grid gap-3 py-4 first:pt-0 last:pb-0 md:grid-cols-[12rem_minmax(0,1fr)]"
    >
      <div>
        <h3 className="text-base font-semibold text-text">{label}</h3>
        <p className="text-sm text-text-3">{hint}</p>
      </div>
      <div className="flex min-w-0 flex-col gap-2">{children}</div>
    </div>
  )
}

/** Account writes of a media server the category watches in; nothing for one without accounts. */
function ConsumerWrites({ service }: { service: Service | undefined }) {
  if (service?.writes.kind !== 'accounts') return null
  return <WritesControl service={service} />
}

function RoleItem({
  name,
  type,
  badge,
  note,
  onRemove,
}: {
  name: string
  type: string
  badge?: ReactNode
  /** Shown under the row, e.g. a missing setting. */
  note?: ReactNode
  onRemove: () => void
}) {
  const { t } = useTranslation('admin')
  return (
    <div className="flex flex-wrap items-center gap-3 rounded-card border border-line bg-night-0 px-3 py-2">
      <div className="min-w-0">
        <span className="font-medium text-text">{name}</span>
        <span className="ml-2 text-sm text-text-3">{type}</span>
      </div>
      <div className="ml-auto flex flex-wrap items-center justify-end gap-1">
        {badge}
        <Button
          variant="ghost"
          size="icon"
          aria-label={t('categories.roles.remove', { name })}
          title={t('categories.roles.removeShort')}
          className="hover:text-bad"
          onClick={onRemove}
        >
          <Trash2Icon aria-hidden />
        </Button>
      </div>
      {note && <div className="basis-full">{note}</div>}
    </div>
  )
}

function AddRole({
  kind,
  options,
  onAdd,
  hasItems = false,
  empty,
  note,
}: {
  kind: RoleKind
  options: Service[]
  onAdd: (serviceId: number) => void
  /** The role already has services: "none connected" would contradict them. */
  hasItems?: boolean
  /** Replaces the "none connected" text where no kind of service fits yet. */
  empty?: string
  /** What adding the chosen service does, said before. */
  note?: (service: Service) => ReactNode
}) {
  const { t } = useTranslation('admin')
  const [choice, setChoice] = useState('')
  const chosen = options.find((s) => String(s.id) === choice)
  if (options.length === 0) {
    return hasItems ? null : (
      <p className="text-sm text-text-3">{empty ?? t(`categories.roles.noCandidates.${kind}`)}</p>
    )
  }
  return (
    <div>
      <div className="flex flex-wrap items-end gap-2">
        <div className="min-w-56 flex-1">
          <SelectField
            label={t(`categories.roles.add.${kind}`)}
            value={choice}
            onChange={setChoice}
          >
            <option value="">{t('categories.roles.choose')}</option>
            {options.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </SelectField>
        </div>
        <Button
          disabled={choice === ''}
          onClick={() => {
            onAdd(Number(choice))
            setChoice('')
          }}
        >
          <PlusIcon aria-hidden />
          {t('categories.roles.addButton')}
        </Button>
      </div>
      {/* Read out when a choice brings it. */}
      {note && <div aria-live="polite">{chosen && note(chosen)}</div>}
    </div>
  )
}

/** Pick another source, see what switching does, confirm. */
function SwitchSourceDialog({
  open,
  onOpenChange,
  category,
  from,
  options,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  category: CategoryName
  /** What the category uses now. */
  from: string
  options: Service[]
}) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const setSource = useSetSource(category)
  const [choice, setChoice] = useState('')
  const [preview, setPreview] = useState<SourceSwitchPreview | null>(null)
  const [failure, setFailure] = useState<string | null>(null)
  const close = (next: boolean) => {
    if (!next) {
      setChoice('')
      setPreview(null)
      setFailure(null)
    }
    onOpenChange(next)
  }
  const choose = async (value: string) => {
    setChoice(value)
    setPreview(null)
    setFailure(null)
    if (!value) return
    try {
      setPreview(await fetchSourceSwitchPreview(category, Number(value)))
    } catch (err) {
      setFailure(errorMessage(err))
    }
  }
  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle>{t('categories.switch.title')}</DialogTitle>
          <DialogDescription>{t('categories.switch.description')}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          {options.length === 0 ? (
            <p className="text-text-3">{t('categories.roles.noCandidates.source')}</p>
          ) : (
            <SelectField label={t('categories.switch.to')} value={choice} onChange={choose}>
              <option value="">{t('categories.roles.choose')}</option>
              {options.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </SelectField>
          )}
          {preview && (
            <div className="rounded-card border border-line bg-night-0 px-4 py-3 text-sm text-text-2">
              <p>
                {t('categories.switch.summary', {
                  from,
                  to: preview.nextServiceName,
                })}
              </p>
              <p className="mt-1 text-text-3">
                {preview.affectedRequests.length === 0
                  ? t('categories.switch.noOpenRequests')
                  : t('categories.switch.openRequests', { count: preview.affectedRequests.length })}
              </p>
            </div>
          )}
          {failure && (
            <p role="alert" className="text-sm text-bad">
              {failure}
            </p>
          )}
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" onClick={() => close(false)}>
            {t('categories.switch.cancel')}
          </Button>
          <ActionButton
            variant="primary"
            busy={setSource.isPending}
            disabled={!preview}
            onClick={async () => {
              try {
                await setSource.mutateAsync(Number(choice))
                close(false)
              } catch (err) {
                setFailure(errorMessage(err))
              }
            }}
          >
            {t('categories.switch.confirm')}
          </ActionButton>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

import {
  ArrowLeftRightIcon,
  ArrowUpIcon,
  PlusIcon,
  StarIcon,
  Trash2Icon,
  TriangleAlertIcon,
} from 'lucide-react'
import { type ReactNode, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigate, useParams } from 'react-router'
import { toast } from 'sonner'
import { z } from 'zod'

import {
  type CategoryName,
  type CategorySettings,
  type RoleKind,
  type SourceSwitchPreview,
  fetchSourceSwitchPreview,
  mediaKindOf,
  useAddRole,
  useCategories,
  useChooseWishlist,
  useContentLanguage,
  useTrailerPlayer,
  useRemoveRole,
  useSetCategoryEnabled,
  useSetDefaultCatalog,
  useSetSource,
} from '@/api/categories'
import { ConfirmRequired, type Effect, useApiErrorMessage } from '@/api/errors'
import { type Service, type ServiceType, useServiceTypes, useServices } from '@/api/services'
import { ActionButton } from '@/components/ActionButton'
import { PageHeader } from '@/components/AppShell'
import { CategoryDot } from '@/components/CategoryDot'
import { ConfirmDialog, EffectList } from '@/components/ConfirmDialog'
import { LastMusicServerNote } from '@/components/LastMusicServerNote'
import { Marker } from '@/components/Marker'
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
import { Switch } from '@/components/ui/switch'
import { OPEN_MUSIC } from '@/lib/attention'
import { formatDateTime, formatOrList } from '@/lib/format'
import { KEEP_PLACE } from '@/lib/scrollPlaces'
import { useUrlState } from '@/lib/urlState'
import { cn } from '@/lib/utils'
import { withoutCategory, withoutRole } from '@/lib/accountChanges'

import { AddedServerChanges, CategoryAccountChanges } from './AccountChanges'
import { AdminDocsLink } from './AdminDocsLink'
import {
  CategoryQuotaForm,
  ContentLanguageForm,
  TrailerPlayerSwitch,
  FollowCapForm,
  MusicRelevanceEditor,
  PodcastRelevanceEditor,
  RelevanceEditor,
  SourceSettingsForm,
} from './CategoryForms'
import { LeavingLidarr } from './LeavingLidarr'
import { RoleLibraries } from './LibraryPicker'
import { MixesSection } from './MixesSection'
import { MoveOpenAlbums } from './MoveOpenAlbums'
import { OwnService } from './OwnService'
import { Sorter } from './Sorter'
import { WritesControl } from './WritesControl'

const SECTIONS = ['services', 'discover', 'source', 'quota', 'follows', 'mixes'] as const
type Section = (typeof SECTIONS)[number]

/** Starr itself as the source of music: built in, without a service behind it. */
function onWishlist(settings: CategorySettings): boolean {
  return settings.source?.adapterType === 'wishlist'
}

const CAPABILITY: Record<RoleKind, string> = {
  catalog: 'metadata',
  source: 'requests',
  consume: 'libraries',
}

export default function CategoriesPage() {
  const { t } = useTranslation(['admin', 'common'])
  const categories = useCategories()
  const navigate = useNavigate()
  const list = categories.data ?? []
  // The category is part of the path: /admin/media/categories/:category.
  const current = (useParams().category as CategoryName | undefined) ?? 'movies'
  const selected = list.find((c) => c.category === current) ?? list[0]

  return (
    <>
      <PageHeader
        variant="admin"
        title={t('categories.title')}
        description={t('categories.description')}
      />
      {categories.isPending && <p className="text-text-3">{t('common:status.loading')}</p>}
      {categories.isError && (
        <p role="alert" className="text-bad">
          {t('categories.errors.unavailable')}
        </p>
      )}
      {list.length > 0 && (
        <div
          role="tablist"
          aria-label={t('categories.tabs')}
          data-marker-row
          className="isolate mb-6 inline-flex flex-wrap rounded-full border border-line bg-night-1 p-0.5"
        >
          {list.map((c) => (
            <button
              key={c.category}
              type="button"
              role="tab"
              aria-selected={c.category === selected?.category}
              onClick={() =>
                navigate(`/admin/media/categories/${c.category}`, {
                  replace: true,
                  state: KEEP_PLACE,
                })
              }
              className={cn(
                'relative inline-flex cursor-pointer items-center gap-2 rounded-full px-3.5 py-1 text-sm text-text-2 transition-colors hover:text-text max-lg:min-h-11',
                c.category === selected?.category && 'text-text',
              )}
            >
              {c.category === selected?.category && <Marker />}
              <CategoryDot category={c.category} />
              {t(`common:categories.${c.category}`)}
            </button>
          ))}
        </div>
      )}
      {selected && <CategoryPanel key={selected.category} settings={selected} />}
    </>
  )
}

function CategoryPanel({ settings }: { settings: CategorySettings }) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const category = settings.category
  const kind = mediaKindOf(category)
  const setEnabled = useSetCategoryEnabled(category)
  const defaultCatalog = settings.catalogs.find((c) => c.isDefault)
  const name = t(`common:categories.${category}`)
  // Adult switches on only with the operator statement.
  const [statement, setStatement] = useState(false)
  const [turningOff, setTurningOff] = useState(false)
  const sections = SECTIONS.filter(
    (value) =>
      value === 'services' ||
      (value === 'discover' && Boolean(kind)) ||
      // Starr has nothing to set as a source.
      (value === 'source' && settings.sourceFlow && !onWishlist(settings)) ||
      (value === 'quota' && settings.requestFlow) ||
      (value === 'follows' && defaultCatalog?.followCapPerWeek != null) ||
      (value === 'mixes' && category === 'music'),
  )
  const [chosen, setSection] = useUrlState<Section>('section', z.enum(SECTIONS), 'services')
  const section = sections.includes(chosen) ? chosen : 'services'
  const switcher = useRef<HTMLDivElement>(null)
  const statementMissing = category === 'adult' && settings.enabled && !settings.operatorStatement
  const switchTo = async (enabled: boolean, operatorStatement = false) => {
    try {
      await setEnabled.mutateAsync({ enabled, operatorStatement })
      setStatement(false)
    } catch (err) {
      toast.error(errorMessage(err))
    }
  }

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-center gap-x-6 gap-y-3 rounded-panel border border-line bg-night-1 px-5 py-4">
        <label className="flex cursor-pointer items-center gap-3 text-base font-medium text-text">
          <Switch
            checked={settings.enabled}
            busy={setEnabled.isPending}
            onCheckedChange={(enabled) => {
              if (enabled && category === 'adult') setStatement(true)
              else if (enabled) void switchTo(true)
              // Switching off closes the category for everybody: ask first.
              else setTurningOff(true)
            }}
          />
          {t('categories.enabled', { name })}
        </label>
        <div className="flex flex-wrap items-center gap-2">
          <DiscoverState settings={settings} />
          {requestsClosed(settings) && (
            <StatusChip tone="warn">{t('categories.requests.closed')}</StatusChip>
          )}
          {statementMissing && (
            <StatusChip tone="warn">{t('categories.statement.missing')}</StatusChip>
          )}
        </div>
        <WhyClosed settings={settings} />
        {category === 'adult' && (
          <div className="flex basis-full flex-col gap-1">
            <p className="text-sm text-text-3">{t('categories.adultOptIn')}</p>
            <AdminDocsLink topic="privateCategory" />
          </div>
        )}
        {settings.musicbrainzNeeded && (
          <div role="note" className="flex basis-full flex-wrap items-center gap-3">
            <p className="max-w-prose text-sm text-text-2">
              {t('categories.musicbrainz.neededHint')}
            </p>
            <Button asChild size="sm">
              <Link to="/admin/media/services">{t('categories.musicbrainz.toServices')}</Link>
            </Button>
          </div>
        )}
        {statementMissing && (
          <div className="flex basis-full flex-wrap items-center gap-3">
            <p className="text-sm text-text-2">{t('categories.statement.missingHint')}</p>
            <Button size="sm" onClick={() => setStatement(true)}>
              {t('categories.statement.confirmNow')}
            </Button>
          </div>
        )}
        {category === 'adult' && settings.operatorStatement && (
          <p className="basis-full text-xs text-text-3">
            {t('categories.statement.given', {
              by: settings.operatorStatement.by,
              at: formatDateTime(settings.operatorStatement.at),
            })}
          </p>
        )}
      </div>
      <ConfirmDialog
        open={turningOff}
        onOpenChange={setTurningOff}
        title={t('categories.offConfirm.title', { name })}
        description={t(
          category === 'adult' ? 'categories.offConfirm.textAdult' : 'categories.offConfirm.text',
          { name },
        )}
        confirmLabel={t('categories.offConfirm.confirm')}
        pending={setEnabled.isPending}
        onConfirm={() => {
          setTurningOff(false)
          void switchTo(false)
        }}
      >
        <CategoryAccountChanges after={(all) => withoutCategory(all, category)} />
      </ConfirmDialog>
      {category === 'adult' && (
        <OperatorStatementDialog
          open={statement}
          pending={setEnabled.isPending}
          onOpenChange={setStatement}
          onConfirm={() => void switchTo(true, true)}
        />
      )}

      {category === 'music' && settings.requestFlow && !onWishlist(settings) && (
        <p role="note" className="text-sm text-text-3">
          {t('categories.musicAvailability')}
        </p>
      )}

      {/* One section at a time instead of one long page; no switcher for a single one. */}
      {sections.length > 1 && (
        <div
          ref={switcher}
          role="tablist"
          aria-label={t('categories.sections.label', { name })}
          data-marker-row
          className="isolate inline-flex flex-wrap self-start rounded-full border border-line bg-night-1 p-0.5"
        >
          {sections.map((value) => (
            <button
              key={value}
              type="button"
              role="tab"
              aria-selected={section === value}
              onClick={() => setSection(value)}
              className={cn(
                'relative cursor-pointer rounded-full px-3.5 py-1 text-sm text-text-2 transition-colors hover:text-text max-lg:min-h-11',
                section === value && 'text-text',
              )}
            >
              {section === value && <Marker />}
              {t(`categories.sections.${value}`)}
            </button>
          ))}
        </div>
      )}
      {section === 'services' && (
        <Panel title={t('categories.roles.title')} description={t('categories.roles.description')}>
          <RolesEditor settings={settings} />
        </Panel>
      )}

      {section === 'discover' && kind && (
        <Panel
          title={t('categories.relevance.title')}
          description={t('categories.relevance.description')}
        >
          {defaultCatalog?.adapterType === 'musicbrainz' ||
          defaultCatalog?.adapterType === 'deezer' ? (
            <MusicRelevanceEditor
              key={defaultCatalog.id}
              category={category}
              catalog={defaultCatalog}
              defaults={settings.defaultRelevance}
            />
          ) : defaultCatalog?.adapterType === 'itunes' ? (
            <PodcastRelevanceEditor
              key={defaultCatalog.id}
              category={category}
              catalog={defaultCatalog}
              defaults={settings.defaultRelevance}
            />
          ) : defaultCatalog ? (
            <RelevanceEditor
              key={defaultCatalog.id}
              category={category}
              kind={kind}
              catalog={defaultCatalog}
              defaults={settings.defaultRelevance}
            />
          ) : (
            <p className="text-text-3">{t('categories.relevance.needsCatalog')}</p>
          )}
        </Panel>
      )}

      {section === 'discover' && (category === 'movies' || category === 'series') && (
        <>
          <ContentLanguagePanel />
          <TrailerPlayerPanel />
        </>
      )}

      {section === 'quota' && settings.requestFlow && (
        <Panel title={t('categories.quota.title')} description={t('categories.quota.description')}>
          <CategoryQuotaForm key={JSON.stringify(settings.quota)} settings={settings} />
        </Panel>
      )}

      {section === 'follows' && defaultCatalog?.followCapPerWeek != null && (
        <Panel
          title={t('categories.followCap.title')}
          description={t('categories.followCap.description', {
            context: category === 'music' ? 'music' : undefined,
          })}
        >
          <FollowCapForm
            key={`${defaultCatalog.id}-${defaultCatalog.followCapPerWeek}`}
            category={category}
            catalog={{ ...defaultCatalog, followCapPerWeek: defaultCatalog.followCapPerWeek }}
          />
        </Panel>
      )}

      {section === 'mixes' && (
        <MixesSection
          settings={settings}
          // The link goes with its section: focus moves to the tab it opens, the first one.
          onOpenServices={() =>
            switcher.current?.querySelector<HTMLElement>('[role="tab"]')?.focus()
          }
        />
      )}

      {section === 'source' && settings.sourceFlow && (
        <Panel
          title={t('categories.source.settingsTitle')}
          description={t('categories.source.settingsDescription')}
        >
          {settings.source ? (
            <SourceSettingsForm
              key={settings.source.id}
              category={category}
              source={settings.source}
              requestFlow={settings.requestFlow}
              requestsReady={settings.requestsReady || sourceSaved(settings)}
            />
          ) : (
            <p className="text-text-3">{t('categories.source.needsSource')}</p>
          )}
        </Panel>
      )}
    </div>
  )
}

/** The instance's content language, shown with movies and series (it applies to both). */
function ContentLanguagePanel() {
  const { t } = useTranslation(['admin', 'common'])
  const contentLanguage = useContentLanguage()
  return (
    <Panel
      title={t('categories.contentLanguage.title')}
      description={t('categories.contentLanguage.description')}
    >
      {contentLanguage.isError ? (
        <p role="alert" className="text-bad">
          {t('categories.contentLanguage.unavailable')}
        </p>
      ) : contentLanguage.data ? (
        <ContentLanguageForm key={contentLanguage.data.language} settings={contentLanguage.data} />
      ) : (
        <p className="text-text-3">{t('common:status.loading')}</p>
      )}
    </Panel>
  )
}

/** Whether trailers play in the detail view; like the content language, for movies and series. */
function TrailerPlayerPanel() {
  const { t } = useTranslation(['admin', 'common'])
  const trailerPlayer = useTrailerPlayer()
  return (
    <Panel
      title={t('categories.trailers.title')}
      description={t('categories.trailers.description')}
    >
      {trailerPlayer.isError ? (
        <p role="alert" className="text-bad">
          {t('categories.trailers.unavailable')}
        </p>
      ) : trailerPlayer.data ? (
        <TrailerPlayerSwitch on={trailerPlayer.data.on} />
      ) : (
        <p className="text-text-3">{t('common:status.loading')}</p>
      )}
    </Panel>
  )
}

/**
 * Music without MusicBrainz keeps requests closed whatever its source: the notice above says why,
 * so the source form only asks for settings that are actually missing.
 */
function sourceSaved(settings: CategorySettings) {
  const saved = settings.source?.settings
  return (
    settings.musicbrainzNeeded &&
    saved?.qualityProfileId != null &&
    Boolean(saved.rootFolderPath) &&
    saved.metadataProfileId != null
  )
}

function requestsClosed(settings: CategorySettings) {
  return settings.requestFlow && settings.enabled && !settings.requestsReady
}

/** Where to read what is missing. Nothing while the category is off: the switch is right there. */
function WhyClosed({ settings }: { settings: CategorySettings }) {
  const discover = settings.catalogFlow && settings.enabled && !settings.discoverReady
  const requests = requestsClosed(settings)
  if (!discover && !requests) return null
  return (
    <div className="flex basis-full flex-wrap gap-x-6 gap-y-1">
      {discover && <AdminDocsLink topic="discoverClosed" />}
      {requests && <AdminDocsLink topic="requestsClosed" />}
    </div>
  )
}

function DiscoverState({ settings }: { settings: CategorySettings }) {
  const { t } = useTranslation('admin')
  if (!settings.catalogFlow) return null
  if (settings.discoverReady) {
    return <StatusChip tone="ok">{t('categories.discover.ready')}</StatusChip>
  }
  const missing = !settings.enabled
    ? t('categories.discover.off')
    : settings.musicbrainzNeeded
      ? t('categories.musicbrainz.needed')
      : settings.catalogs.length === 0
        ? t('categories.discover.noCatalog')
        : t('categories.discover.noRelevance')
  return <StatusChip tone="warn">{missing}</StatusChip>
}

function Panel({
  title,
  description,
  children,
}: {
  title: string
  description: string
  children: ReactNode
}) {
  return (
    <section className="rounded-panel border border-line bg-night-1">
      <header className="border-b border-line px-5 py-4">
        <h2 className="type-display text-lg font-bold text-text">{title}</h2>
        <p className="mt-0.5 text-sm text-text-2">{description}</p>
      </header>
      <div className="px-5 py-5">{children}</div>
    </section>
  )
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

function RolesEditor({ settings }: { settings: CategorySettings }) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const services = useServices().data ?? []
  const types = useServiceTypes().data ?? []
  const category = settings.category
  const addRole = useAddRole(category)
  const removeRole = useRemoveRole(category)
  const setDefault = useSetDefaultCatalog(category)
  const [switching, setSwitching] = useState(false)
  // Removing the source asks first, naming what the server says happens.
  const [removal, setRemoval] = useState<Effect[] | null>(null)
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
  const source = settings.source
  // Music's catalogs in their priority: the default first.
  const music = category === 'music'
  // Priorities only mean something with both music catalogs.
  const twoMusic = music && settings.catalogs.length > 1
  const catalogs = music
    ? [...settings.catalogs].sort((a, b) => Number(b.isDefault) - Number(a.isDefault))
    : settings.catalogs
  const serviceOf = (id: number) => services.find((s) => s.id === id)
  const sourceService = source ? serviceOf(source.serviceId) : undefined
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
      type={typeName(source.adapterType)}
      badge={
        <>
          {/* Nothing to switch to: disabled, with the reason. */}
          <Button
            variant="ghost"
            size="sm"
            disabled={pick('source', [source.serviceId]).length === 0}
            title={
              pick('source', [source.serviceId]).length === 0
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
      options={pick('source', [])}
      onAdd={(serviceId) => run(() => addRole.mutateAsync({ kind: 'source', serviceId }))}
    />
  )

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
      {settings.sourceFlow && (
        <RoleRow
          label={t('categories.roles.source')}
          // A source without requests in its category: nothing goes there so far.
          hint={t(
            music
              ? 'categories.roles.sourceHintMusic'
              : settings.requestFlow
                ? 'categories.roles.sourceHint'
                : 'categories.roles.sourceHintLater',
          )}
        >
          {music ? (
            <MusicSource
              settings={settings}
              lidarr={sourceItem}
              hasLidarr={pick('source', []).length > 0}
              onUseLidarr={() => setSwitching(true)}
              onRemove={removeSource}
            />
          ) : (
            sourceItem
          )}
        </RoleRow>
      )}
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
          options={pick('source', [source.serviceId])}
        />
      )}
    </div>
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
      <SourceOption id="starr" name={name} text={t('categories.wishlist.text')} used={wishlist}>
        <AdminDocsLink topic="withoutLidarr" className="-mt-2" />
        {wishlist ? (
          <div className="flex flex-wrap items-center gap-2">
            <Button asChild>
              <Link to={OPEN_MUSIC}>{t('categories.wishlist.open')}</Link>
            </Button>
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
                {t('categories.wishlist.needsServer')}
              </p>
            )}
          </>
        )}
        <Sorter wishlist={wishlist} />
        <OwnService wishlist={wishlist} />
      </SourceOption>
      <p className="text-sm text-text-3">{t('categories.wishlist.switching')}</p>
      <MoveOpenAlbums />
      <LeavingLidarr wishlist={wishlist} />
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
  id,
  name,
  text,
  used,
  children,
}: {
  id?: string
  name: string
  text: string
  used: boolean
  children: ReactNode
}) {
  const { t } = useTranslation('admin')
  return (
    <section
      id={id}
      aria-label={name}
      className={cn(
        'flex flex-col gap-3 rounded-card border px-4 py-3',
        used ? 'border-text-3' : 'border-line',
      )}
    >
      <div>
        <div className="flex flex-wrap items-center gap-2">
          <h4 className="font-medium text-text">{name}</h4>
          {used && <StatusChip tone="ok">{t('categories.roles.inUse')}</StatusChip>}
        </div>
        <p className="max-w-prose text-sm text-text-2">{text}</p>
      </div>
      {children}
    </section>
  )
}

function RoleRow({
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
  return (
    <div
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

/**
 * The operator statement: asked once when adult is switched on, again after every switch-off.
 * Members are never asked.
 */
export function OperatorStatementDialog({
  open,
  pending,
  onOpenChange,
  onConfirm,
}: {
  open: boolean
  pending: boolean
  onOpenChange: (open: boolean) => void
  onConfirm: () => void
}) {
  const { t } = useTranslation('admin')
  const [agreed, setAgreed] = useState(false)
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) setAgreed(false)
        onOpenChange(next)
      }}
    >
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle>{t('categories.statement.title')}</DialogTitle>
          <DialogDescription>{t('categories.statement.description')}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          <ul className="flex list-disc flex-col gap-1.5 pl-5 text-sm text-text-2">
            <li>{t('categories.statement.legal')}</li>
            <li>{t('categories.statement.adults')}</li>
            <li>{t('categories.statement.responsible')}</li>
          </ul>
          <label className="flex cursor-pointer items-start gap-3 text-sm text-text">
            <input
              type="checkbox"
              checked={agreed}
              onChange={(e) => setAgreed(e.target.checked)}
              className="mt-0.5 size-4 accent-polaris"
            />
            {t('categories.statement.agree')}
          </label>
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {t('categories.statement.cancel')}
          </Button>
          <ActionButton variant="primary" busy={pending} disabled={!agreed} onClick={onConfirm}>
            {t('categories.statement.confirm')}
          </ActionButton>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'

import { type CategorySettings, mediaKindOf, useSetCategoryEnabled } from '@/api/categories'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { ConfirmDialog } from '@/components/ConfirmDialog'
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
import { withoutCategory } from '@/lib/accountChanges'
import { formatDateTime } from '@/lib/format'
import { cn } from '@/lib/utils'

import { CategoryAccountChanges } from './AccountChanges'
import { AdminDocsLink } from './AdminDocsLink'
import {
  FollowCapForm,
  MusicRelevanceEditor,
  PodcastRelevanceEditor,
  RelevanceEditor,
  SourceSettingsForm,
} from './CategoryForms'

/* What the page of a category is made of, whatever its order (`CategoriesPage`, `MusicSettings`). */

export function Panel({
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

/** Whether members have the category, and what is missing for it. */
export function CategorySwitch({
  settings,
  className,
}: {
  settings: CategorySettings
  className?: string
}) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const category = settings.category
  const setEnabled = useSetCategoryEnabled(category)
  const name = t(`common:categories.${category}`)
  // Adult switches on only with the operator statement.
  const [statement, setStatement] = useState(false)
  const [turningOff, setTurningOff] = useState(false)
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
    <>
      <div className={cn('flex flex-wrap items-center gap-x-6 gap-y-3', className)}>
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
    </>
  )
}

/** The catalog members discover with. */
export const defaultCatalogOf = (settings: CategorySettings) =>
  settings.catalogs.find((c) => c.isDefault)

/** Which titles Discover shows. */
export function RelevanceSettings({ settings }: { settings: CategorySettings }) {
  const { t } = useTranslation('admin')
  const category = settings.category
  const kind = mediaKindOf(category)
  const defaultCatalog = defaultCatalogOf(settings)
  if (!kind) return null
  return (
    <>
      {defaultCatalog?.adapterType === 'musicbrainz' || defaultCatalog?.adapterType === 'deezer' ? (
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
    </>
  )
}

/** How many follows a week the default catalog may bring; nothing for one without such a limit. */
export function FollowCapSettings({ settings }: { settings: CategorySettings }) {
  const catalog = defaultCatalogOf(settings)
  if (catalog?.followCapPerWeek == null) return null
  return (
    <FollowCapForm
      key={`${catalog.id}-${catalog.followCapPerWeek}`}
      category={settings.category}
      catalog={{ ...catalog, followCapPerWeek: catalog.followCapPerWeek }}
    />
  )
}

/** What the source of a category is told with every request: quality, folder and so on. */
export function SourceSettings({ settings }: { settings: CategorySettings }) {
  const { t } = useTranslation('admin')
  if (!settings.source) {
    return <p className="text-text-3">{t('categories.source.needsSource')}</p>
  }
  return (
    <SourceSettingsForm
      key={settings.source.id}
      category={settings.category}
      source={settings.source}
      requestFlow={settings.requestFlow}
      requestsReady={settings.requestsReady || sourceSaved(settings)}
    />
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

/** The category is on, but takes no requests. */
export function requestsClosed(settings: CategorySettings) {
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

/**
 * The operator statement: asked once when adult is switched on, again after every switch-off.
 * Members are never asked.
 */
function OperatorStatementDialog({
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

import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { z } from 'zod'

import {
  type CategoryName,
  type CategorySettings,
  mediaKindOf,
  useCategories,
  useContentLanguage,
  useTrailerPlayer,
} from '@/api/categories'
import { PageHeader } from '@/components/AppShell'
import { Marker } from '@/components/Marker'
import { useUrlState } from '@/lib/urlState'
import { cn } from '@/lib/utils'

import { CategoryQuotaForm, ContentLanguageForm, TrailerPlayerSwitch } from './CategoryForms'
import {
  CategorySwitch,
  defaultCatalogOf,
  FollowCapSettings,
  Panel,
  RelevanceSettings,
  SourceSettings,
} from './CategoryParts'
import { RoleRow, RolesEditor, SourceEditor } from './CategoryRoles'
import { MusicSettings } from './MusicSettings'

const SECTIONS = ['services', 'discover', 'source', 'quota', 'follows'] as const
type Section = (typeof SECTIONS)[number]

/** The settings of one category: /admin/media/categories/:category. */
export default function CategoriesPage() {
  const { t } = useTranslation(['admin', 'common'])
  const categories = useCategories()
  const list = categories.data ?? []
  const wanted = useParams().category as CategoryName | undefined
  const selected = list.find((c) => c.category === wanted) ?? list[0]

  return (
    <>
      <PageHeader
        variant="admin"
        title={selected ? t(`common:categories.${selected.category}`) : t('categories.title')}
        description={t('categories.description')}
      />
      {categories.isPending && <p className="text-text-3">{t('common:status.loading')}</p>}
      {categories.isError && (
        <p role="alert" className="text-bad">
          {t('categories.errors.unavailable')}
        </p>
      )}
      {selected &&
        (selected.category === 'music' ? (
          <MusicSettings settings={selected} />
        ) : (
          <CategoryPanel key={selected.category} settings={selected} />
        ))}
    </>
  )
}

function CategoryPanel({ settings }: { settings: CategorySettings }) {
  const { t } = useTranslation(['admin', 'common'])
  const category = settings.category
  const name = t(`common:categories.${category}`)
  const sections = SECTIONS.filter(
    (value) =>
      value === 'services' ||
      (value === 'discover' && Boolean(mediaKindOf(category))) ||
      (value === 'source' && settings.sourceFlow) ||
      (value === 'quota' && settings.requestFlow) ||
      (value === 'follows' && defaultCatalogOf(settings)?.followCapPerWeek != null),
  )
  const [chosen, setSection] = useUrlState<Section>('section', z.enum(SECTIONS), 'services')
  const section = sections.includes(chosen) ? chosen : 'services'

  return (
    <div className="flex flex-col gap-6">
      <CategorySwitch
        settings={settings}
        className="rounded-panel border border-line bg-night-1 px-5 py-4"
      />

      {/* One section at a time instead of one long page; no switcher for a single one. */}
      {sections.length > 1 && (
        <div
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
          <RolesEditor
            settings={settings}
            source={
              settings.sourceFlow && (
                <RoleRow
                  label={t('categories.roles.source')}
                  // A source without requests in its category: nothing goes there so far.
                  hint={t(
                    settings.requestFlow
                      ? 'categories.roles.sourceHint'
                      : 'categories.roles.sourceHintLater',
                  )}
                >
                  <SourceEditor settings={settings} />
                </RoleRow>
              )
            }
          />
        </Panel>
      )}

      {section === 'discover' && (
        <Panel
          title={t('categories.relevance.title')}
          description={t('categories.relevance.description')}
        >
          <RelevanceSettings settings={settings} />
        </Panel>
      )}

      {section === 'discover' && (category === 'movies' || category === 'series') && (
        <>
          <ContentLanguagePanel />
          <TrailerPlayerPanel />
        </>
      )}

      {section === 'quota' && (
        <Panel title={t('categories.quota.title')} description={t('categories.quota.description')}>
          <CategoryQuotaForm key={JSON.stringify(settings.quota)} settings={settings} />
        </Panel>
      )}

      {section === 'follows' && (
        <Panel
          title={t('categories.followCap.title')}
          description={t('categories.followCap.description')}
        >
          <FollowCapSettings settings={settings} />
        </Panel>
      )}

      {section === 'source' && (
        <Panel
          title={t('categories.source.settingsTitle')}
          description={t('categories.source.settingsDescription')}
        >
          <SourceSettings settings={settings} />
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

import {
  ActivityIcon,
  BellIcon,
  ChevronRightIcon,
  InfoIcon,
  LockIcon,
  type LucideIcon,
} from 'lucide-react'
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { useCategories } from '@/api/categories'
import { PageHeader } from '@/components/AppShell'
import { CategoryDot } from '@/components/CategoryDot'
import { QueryError } from '@/components/QueryError'
import { Skeleton } from '@/components/Skeleton'
import { StatusChip } from '@/components/StatusChip'

import { requestsClosed } from './CategoryParts'

const SYSTEM: { page: 'notifications' | 'security' | 'runs' | 'about'; icon: LucideIcon }[] = [
  { page: 'notifications', icon: BellIcon },
  { page: 'security', icon: LockIcon },
  { page: 'runs', icon: ActivityIcon },
  { page: 'about', icon: InfoIcon },
]

/** The place "Settings": what there is to set, each on a page of its own. */
export default function SettingsOverviewPage() {
  const { t } = useTranslation(['admin', 'common'])
  const categories = useCategories()
  return (
    <>
      <PageHeader variant="admin" title={t('common:nav.settings')} />
      <div className="flex max-w-3xl flex-col gap-8">
        <Group title={t('settingsOverview.categories')} text={t('settingsOverview.categoriesText')}>
          {categories.data ? (
            <ul className="divide-y divide-line rounded-panel border border-line bg-night-1">
              {categories.data.map((c) => (
                <Entry
                  key={c.category}
                  to={`/admin/media/categories/${c.category}`}
                  mark={<CategoryDot category={c.category} />}
                  title={t(`common:categories.${c.category}`)}
                >
                  {!c.enabled ? (
                    <StatusChip tone="neutral">{t('settingsOverview.off')}</StatusChip>
                  ) : (c.catalogFlow && !c.discoverReady) ||
                    (c.category === 'adult' && !c.operatorStatement) ? (
                    <StatusChip tone="warn">{t('settingsOverview.incomplete')}</StatusChip>
                  ) : requestsClosed(c) ? (
                    <StatusChip tone="warn">{t('categories.requests.closed')}</StatusChip>
                  ) : (
                    <StatusChip tone="ok">{t('settingsOverview.on')}</StatusChip>
                  )}
                </Entry>
              ))}
            </ul>
          ) : categories.isError ? (
            <QueryError
              message={t('categories.errors.unavailable')}
              onRetry={() => void categories.refetch()}
            />
          ) : (
            <Skeleton className="h-72 w-full" />
          )}
        </Group>
        <Group title={t('settingsOverview.starr')}>
          <ul className="divide-y divide-line rounded-panel border border-line bg-night-1">
            {SYSTEM.map(({ page, icon: Icon }) => (
              <Entry
                key={page}
                to={`/admin/system/${page}`}
                mark={<Icon aria-hidden className="size-4 text-text-3" />}
                title={t(`common:nav.${page}`)}
                text={t(`settingsOverview.${page}`)}
              />
            ))}
          </ul>
        </Group>
      </div>
    </>
  )
}

function Group({ title, text, children }: { title: string; text?: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-3">
      <div>
        <h2 className="type-display text-lg font-bold text-text">{title}</h2>
        {text && <p className="mt-0.5 text-sm text-text-2">{text}</p>}
      </div>
      {children}
    </section>
  )
}

function Entry({
  to,
  mark,
  title,
  text,
  children,
}: {
  to: string
  mark: ReactNode
  title: string
  text?: string
  children?: ReactNode
}) {
  return (
    <li>
      <Link
        to={to}
        className="flex min-h-14 items-center gap-4 rounded-panel px-5 py-3 transition-colors hover:bg-night-2"
      >
        <span className="grid w-4 shrink-0 place-items-center">{mark}</span>
        <span className="min-w-0 flex-1">
          <span className="block font-medium text-text">{title}</span>{' '}
          {text && <span className="block text-sm text-text-2">{text}</span>}
        </span>
        {children}
        <ChevronRightIcon aria-hidden className="size-4 shrink-0 text-text-3" />
      </Link>
    </li>
  )
}

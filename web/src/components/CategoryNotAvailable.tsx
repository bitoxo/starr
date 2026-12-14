import { HourglassIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { CategoryDot } from '@/components/CategoryDot'
import { EmptyState } from '@/components/EmptyState'
import type { BrowseCategory } from '@/components/shell/nav'

/**
 * A category the admin switched on that can't be browsed yet (`/discover/:category` and its "See
 * all" grids): its name and a neutral note, never why.
 */
export function CategoryNotAvailable({ category }: { category: BrowseCategory }) {
  const { t } = useTranslation('member')
  return (
    <div className="flex flex-col gap-8">
      <h1 className="type-display flex items-center gap-3 text-3xl font-extrabold text-text sm:text-4xl">
        <CategoryDot category={category} className="size-3" />
        {t(`categories.${category}`)}
      </h1>
      <EmptyState
        icon={HourglassIcon}
        title={t(`discover.notAvailable.${category}`)}
        description={t('discover.notAvailableHint')}
      />
    </div>
  )
}

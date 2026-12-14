import { useTranslation } from 'react-i18next'

import { type DiscoverList, listKey, useDiscoverList } from '@/api/discover'
import { formatRegion } from '@/lib/format'

/**
 * The names of a category's lists. The charts are of the country the server's internet connection
 * is in: once their page is loaded they say which ("Top albums – Switzerland"), before that and
 * when it is unknown they are just "Top albums". Never loads the charts itself; a page that loaded
 * them with filters passes the `country` they named.
 */
export function useListName(
  category: string,
  loaded?: string | null,
): (list: DiscoverList) => string {
  const { t } = useTranslation('member')
  const charts = useDiscoverList(category, 'charts', {}, { enabled: false })
  const country = loaded ?? charts.data?.pages[0]?.country
  return (list) =>
    list === 'charts' && country
      ? t('discover.lists.chartsIn', { country: formatRegion(country) })
      : t(listKey(category, list))
}

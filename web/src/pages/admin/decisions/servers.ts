import { useTranslation } from 'react-i18next'

import { useCategories } from '@/api/categories'
import { formatOrList } from '@/lib/format'

/** The music servers by the names the admin gave them: "Navidrome or Jellyfin". */
export function useServerNames(): string {
  const { t } = useTranslation('admin')
  const music = useCategories().data?.find((c) => c.category === 'music')
  const names = music?.consumers.map((server) => server.serviceName) ?? []
  return names.length > 0 ? formatOrList(names) : t('decisions.correct.effect.someServer')
}

import { useTranslation } from 'react-i18next'

import { DocsAnchor } from '@/components/DocsLink'
import { ADMIN_DOCS, type AdminDocsTopic } from '@/lib/docs/admin'

/** Help for admins, where they would otherwise have to search. */
export function AdminDocsLink({ topic, className }: { topic: AdminDocsTopic; className?: string }) {
  const { t } = useTranslation('admin')
  return <DocsAnchor path={ADMIN_DOCS[topic]} label={t(`docs.${topic}`)} className={className} />
}

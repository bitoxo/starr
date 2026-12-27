import { ExternalLinkIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { DOCS, DOCS_SITE, type DocsTopic } from '@/lib/docs'
import { cn } from '@/lib/utils'

/**
 * A quiet link to a page of the documentation, which is in English. Its text says what the page is
 * about. Nothing is loaded from there before somebody follows it.
 */
export function DocsAnchor({
  path,
  label,
  className,
}: {
  path: `/${string}`
  label: string
  className?: string
}) {
  const { t } = useTranslation()
  return (
    <a
      href={DOCS_SITE + path}
      hrefLang="en"
      target="_blank"
      rel="noreferrer"
      className={cn(
        'inline-flex min-h-6 items-center self-start rounded-control text-sm text-text underline decoration-text-3 underline-offset-4 transition-colors hover:decoration-text max-lg:min-h-11',
        className,
      )}
    >
      <span>
        {/* The label keeps room for the icon, so that a line never breaks between them. */}
        <span className="pr-4.5">{t('docs.inEnglish', { label })}</span>
        <ExternalLinkIcon aria-hidden className="-ml-3.5 inline size-3.5 align-[-0.125em]" />{' '}
        <span className="sr-only">{t('wizard.newTab')}</span>
      </span>
    </a>
  )
}

/** Help for members, and for whoever isn't signed in. Admin pages use `AdminDocsLink`. */
export function DocsLink({ topic, className }: { topic: DocsTopic; className?: string }) {
  const { t } = useTranslation()
  return <DocsAnchor path={DOCS[topic]} label={t(`docs.${topic}`)} className={className} />
}

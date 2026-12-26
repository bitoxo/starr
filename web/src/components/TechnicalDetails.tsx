import { useTranslation } from 'react-i18next'

import { cn } from '@/lib/utils'

import { Details } from './Disclosure'

/**
 * A service's or the worker's own text, collapsed under the plain sentence that explains it: for
 * admins and bug reports, never the primary information.
 */
export function TechnicalDetails({ text, className }: { text: string; className?: string }) {
  const { t } = useTranslation()
  return (
    <Details
      className={cn('max-w-full text-sm text-text-3', className)}
      summaryClassName="text-text-2 hover:text-text"
      summary={t('status.technicalDetails')}
    >
      <pre className="type-data mt-2 max-h-48 overflow-auto rounded-control border border-line bg-night-0 p-3 text-xs break-words whitespace-pre-wrap">
        {text}
      </pre>
    </Details>
  )
}

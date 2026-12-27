import { ShieldIcon } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { useSession } from '@/auth/session'
import { LazyBackToAdminDialog } from '@/components/LazyBackToAdminDialog'
import { Button } from '@/components/ui/button'

import { ModePill, PILL_ACTION } from './ModePill'

/**
 * While an admin looks at Starr through their member profile, every member page says so and leads
 * back: a `strip` above the page from 1024 px, a `pill` below. Nothing is rendered for ordinary
 * members.
 */
export function MemberViewStrip({ layout }: { layout: 'strip' | 'pill' }) {
  const { t } = useTranslation()
  const switchedFrom = useSession().me?.switchedFrom
  const [open, setOpen] = useState(false)
  if (!switchedFrom) return null
  const dialog = (
    <LazyBackToAdminDialog
      open={open}
      onOpenChange={setOpen}
      adminName={switchedFrom.displayName}
      totpEnabled={switchedFrom.totpEnabled}
    />
  )
  if (layout === 'pill') {
    return (
      <ModePill aria-label={t('memberView.label')} data-member-view>
        <ShieldIcon aria-hidden className="size-4 shrink-0 text-text-3" strokeWidth={1.75} />
        <p className="min-w-0 truncate font-semibold text-text">
          {t('memberView.title')}
          <span className="sr-only"> · {t('memberView.description')}</span>
        </p>
        <Button
          variant="ghost"
          size="sm"
          aria-label={t('memberView.back')}
          className={PILL_ACTION}
          onClick={() => setOpen(true)}
        >
          {t('memberView.backShort')}
        </Button>
        {dialog}
      </ModePill>
    )
  }
  return (
    <section
      aria-label={t('memberView.label')}
      data-member-view
      className="flex items-center gap-3 border-b border-line bg-night-2 py-1 pr-safe-2 pl-safe-4 text-sm text-text-2 max-lg:hidden"
    >
      <ShieldIcon aria-hidden className="size-4 shrink-0 text-text-3" strokeWidth={1.75} />
      <p className="min-w-0 flex-1">
        <span className="font-semibold text-text">{t('memberView.title')}</span>
        <span> · {t('memberView.description')}</span>
      </p>
      <Button variant="ghost" size="sm" onClick={() => setOpen(true)}>
        {t('memberView.back')}
      </Button>
      {dialog}
    </section>
  )
}

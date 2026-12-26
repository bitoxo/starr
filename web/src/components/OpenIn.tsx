import { SmartphoneIcon } from 'lucide-react'
import type { ComponentProps } from 'react'
import { useTranslation } from 'react-i18next'

import { setAppChoice, useAppChoice } from '@/components/shell/prefs'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import {
  type AppId,
  APPS,
  type OpenInLink,
  openTargets,
  type OpenTarget,
  sortedApps,
} from '@/lib/openIn'
import { cn } from '@/lib/utils'

/** Where a title's links lead in this browser: the member's app, or the web page. */
export function useOpenTargets(links: readonly OpenInLink[]): OpenTarget[] {
  return openTargets(links, useAppChoice())
}

/**
 * The link of an "Open in" button. A web page opens in a new tab; an app opens from this one, as a
 * new tab would stay behind empty.
 */
export function OpenInAnchor({ to, ...props }: { to: OpenTarget } & ComponentProps<'a'>) {
  return (
    <a {...props} href={to.url} target={to.app ? undefined : '_blank'} rel="noopener noreferrer" />
  )
}

const SMALL_LINK =
  'relative inline-flex cursor-pointer items-center gap-1.5 rounded-control text-sm text-text-2 underline-offset-4 transition-colors hover:text-text hover:underline'

/** A 44 px target on touch layouts, for places with room above and below. */
const TAP_AREA = 'max-lg:after:absolute max-lg:after:inset-x-0 max-lg:after:-inset-y-3'

/** "In the browser": the web pages that `targets` replaced with an app. Empty without an app. */
export function InBrowser({
  targets,
  className,
  tabIndex,
}: {
  targets: readonly OpenTarget[]
  className?: string
  tabIndex?: number
}) {
  const { t } = useTranslation()
  const pages = targets.flatMap((target) => target.web)
  return pages.map((page) => (
    <a
      key={page.url}
      href={page.url}
      target="_blank"
      rel="noopener noreferrer"
      tabIndex={tabIndex}
      className={cn(SMALL_LINK, className)}
    >
      <span>
        {pages.length > 1 ? t('openApp.browserNamed', { name: page.name }) : t('openApp.browser')}
        <span className="sr-only"> {t('notifications.newTab')}</span>
      </span>
    </a>
  ))
}

/**
 * The quiet line beside "Open in": the web page while an app is chosen, and "Use another app" where
 * an app can open the title. Choosing one changes the button and is kept on this device; it opens
 * nothing by itself.
 */
export function OpenInMore({
  links,
  targets,
  className,
  onOpenChange,
}: {
  links: readonly OpenInLink[]
  /** The buttons shown. */
  targets: readonly OpenTarget[]
  className?: string
  /** The menu opened or closed. */
  onOpenChange?: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const choice = useAppChoice()
  const apps = sortedApps(links.flatMap((link) => link.apps ?? []).map((a) => a.app))
  const first = apps[0]
  if (!first) return null
  const use = APPS[first].use
  // An app that cannot open this title: it opens in the browser, so that is ticked.
  const chosen = choice[use]
  return (
    <div className={cn('flex flex-wrap items-center gap-x-4 gap-y-2 max-lg:gap-y-6', className)}>
      <InBrowser targets={targets} className={TAP_AREA} />
      <DropdownMenu onOpenChange={onOpenChange}>
        <DropdownMenuTrigger className={cn(SMALL_LINK, TAP_AREA)}>
          <SmartphoneIcon aria-hidden className="size-3.5" strokeWidth={1.75} />
          {t('openApp.more')}
        </DropdownMenuTrigger>
        <DropdownMenuContent
          align="start"
          collisionPadding={16}
          // React events leave the menu's portal: its keys are not the hero's or the lane's.
          onKeyDown={(event) => event.stopPropagation()}
          className="max-w-[min(22rem,calc(100vw-2rem))]"
        >
          <DropdownMenuRadioGroup
            value={chosen && apps.includes(chosen) ? chosen : ''}
            onValueChange={(app) => setAppChoice(use, app === '' ? null : (app as AppId))}
          >
            <DropdownMenuRadioItem value="">{t('openApp.browser')}</DropdownMenuRadioItem>
            {apps.map((app) => (
              <DropdownMenuRadioItem key={app} value={app}>
                <span className="flex flex-col">
                  <span className="text-text">{APPS[app].name}</span>
                  <span className="text-sm text-text-3">
                    {t(`openApp.platform.${APPS[app].platform}`)}
                    {!APPS[app].tested && ` · ${t('openApp.untested')}`}
                  </span>
                </span>
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
          <DropdownMenuLabel>{t('openApp.hint')}</DropdownMenuLabel>
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  )
}

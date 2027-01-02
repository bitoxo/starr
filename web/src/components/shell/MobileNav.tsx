import { CompassIcon, InboxIcon, LockOpenIcon, UserIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation } from 'react-router'

import { Logo } from '@/components/Logo'
import { NotificationBell } from '@/components/NotificationBell'
import { pillRoom } from '@/lib/pillRoom'
import { useNavTap } from '@/lib/scrollPlaces'

import { AccountMenu, type ShellVariant } from './AccountMenu'
import { GlassMenu, type MenuItem, type MenuSearch } from './GlassMenu'
import { ADMIN_INBOX, ADMIN_PLACES, FOR_YOU, isActive } from './nav'

/**
 * Below 1024 px, over the page: the wordmark, and the bell with the account menu, each on glass.
 * No bar: what is between them is the page, which fades out above. The pills (`children`) say which
 * mode Starr is in: below them, or between them where there is room.
 */
export function MobileTopBar({
  variant,
  home,
  homeLabel,
  tag,
  children,
}: {
  variant: ShellVariant
  home: string
  homeLabel: string
  tag?: ReactNode
  children?: ReactNode
}) {
  const homeTap = useNavTap(home)
  return (
    <header
      ref={pillRoom}
      className="nav-hold pointer-events-none absolute inset-x-0 top-0 flex min-h-14 flex-wrap items-start justify-between gap-1.5 py-1.5 pr-[max(--spacing(3),var(--safe-right))] pl-[max(--spacing(3),var(--safe-left))] [&>.glass]:pointer-events-auto"
    >
      <div className="glass flex items-center rounded-full">
        <Link
          to={home}
          {...homeTap}
          draggable={false}
          aria-label={homeLabel}
          className={tag ? 'rounded-full pr-2.5 pl-3' : 'rounded-full pr-4 pl-3'}
        >
          <Logo markClassName="size-6" className="h-11 gap-2 [&>span:last-child]:text-xl" />
        </Link>
        {tag && <span className="pr-3.5">{tag}</span>}
      </div>
      <div className="glass flex items-center rounded-full md:order-2 phone-flat:order-2">
        <NotificationBell scope={variant} />
        <AccountMenu variant={variant} layout="icon" />
      </div>
      <div className="flex basis-full flex-wrap justify-center gap-2 empty:hidden *:pointer-events-auto md:order-1 md:min-h-11 md:flex-1 md:basis-0 md:content-center phone-flat:order-1 phone-flat:min-h-11 phone-flat:flex-1 phone-flat:basis-0 phone-flat:content-center">
        {children}
      </div>
    </header>
  )
}

/**
 * The member menu below 1024 px: Discover (also on the category pages), For you (only when there
 * is something on it), Requests, Profile (with My services), and Private only while the session
 * has unlocked it — absent otherwise. The search is the round button beside them.
 */
export function MemberMenu({
  forYou,
  privateOpen,
  search,
}: {
  forYou: boolean
  privateOpen: boolean
  search: MenuSearch
}) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const items: MenuItem[] = [
    {
      to: '/',
      icon: CompassIcon,
      label: t('nav.discover'),
      active: pathname === '/' || pathname.startsWith('/discover/'),
    },
    ...(forYou
      ? [
          {
            to: FOR_YOU.to,
            icon: FOR_YOU.icon,
            label: t('nav.forYou'),
            active: isActive(FOR_YOU, pathname),
          },
        ]
      : []),
    {
      to: '/requests',
      icon: InboxIcon,
      label: t('nav.requests'),
      active: pathname === '/requests',
    },
    {
      to: '/profile',
      icon: UserIcon,
      label: t('nav.profile'),
      active: pathname.startsWith('/profile') || pathname === '/services',
    },
  ]
  if (privateOpen) {
    items.push({
      to: '/private',
      icon: LockOpenIcon,
      label: t('nav.private'),
      active: pathname === '/private' || pathname.startsWith('/private/'),
    })
  }
  return <GlassMenu label={t('nav.member')} items={items} search={search} />
}

/** The admin menu below 1024 px: the five places of the sidebar, the Inbox with its count. */
export function AdminMenu({ inbox }: { inbox: number }) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const items = ADMIN_PLACES.map((place): MenuItem => ({
    to: place.to,
    icon: place.icon,
    label: t(place.label as 'nav.inbox'),
    active: isActive(place, pathname),
    ...(place.to === ADMIN_INBOX && {
      badge: inbox > 0 ? (inbox > 9 ? '9+' : String(inbox)) : null,
      badgeLabel: t('nav.inboxBadge', { count: inbox }),
    }),
  }))
  return <GlassMenu label={t('nav.admin')} items={items} />
}

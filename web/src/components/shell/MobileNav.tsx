import {
  CompassIcon,
  EllipsisIcon,
  InboxIcon,
  LockOpenIcon,
  UserIcon,
  UsersIcon,
  ClapperboardIcon,
} from 'lucide-react'
import { useRef, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation } from 'react-router'

import { Logo } from '@/components/Logo'
import { NotificationBell } from '@/components/NotificationBell'
import { Sheet, SheetContent, SheetTitle } from '@/components/ui/sheet'
import { useLayerEntry } from '@/lib/layerEntry'
import { focusTrigger } from '@/lib/returnFocus'
import { pillRoom } from '@/lib/pillRoom'
import { useNavTap } from '@/lib/scrollPlaces'

import { AccountMenu, type ShellVariant } from './AccountMenu'
import { GlassMenu, type MenuItem, type MenuSearch } from './GlassMenu'
import { ADMIN_INBOX, type AdminExtras, adminNav, FOR_YOU, isActive } from './nav'
import { SidebarNav } from './Sidebar'
import { DESKTOP, useMediaQuery } from './useSidebar'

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

/** Admin pages with an item of their own; for the others the lens is on More. */
const TABBED = [ADMIN_INBOX, '/admin/requests', '/admin/people/members']

/**
 * The admin menu below 1024 px: Inbox with its count, Requests, People, and More, a sheet with all
 * admin pages as the sidebar has them. Back closes it.
 */
export function AdminMenu({ inbox, extras }: { inbox: number; extras: AdminExtras }) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const items: MenuItem[] = [
    {
      to: '/admin/inbox',
      icon: InboxIcon,
      label: t('nav.inbox'),
      active: pathname === '/admin/inbox',
      badge: inbox > 0 ? (inbox > 9 ? '9+' : String(inbox)) : null,
      badgeLabel: t('nav.inboxBadge', { count: inbox }),
    },
    {
      to: '/admin/requests',
      icon: ClapperboardIcon,
      label: t('nav.adminRequests'),
      active: pathname === '/admin/requests',
    },
    {
      to: '/admin/people/members',
      icon: UsersIcon,
      label: t('nav.people'),
      active: pathname.startsWith('/admin/people/members'),
    },
  ]
  const [isMoreOpen, setMoreOpen] = useLayerEntry('admin-menu')
  const desktop = useMediaQuery(DESKTOP)
  const more = useRef<HTMLButtonElement>(null)
  const groups = adminNav(extras)
  const inMore = groups
    .flatMap((group) => group.items)
    .some((entry) => !TABBED.includes(entry.to) && isActive(entry, pathname))
  items.push({
    to: 'more',
    icon: EllipsisIcon,
    label: t('nav.more'),
    active: inMore,
    open: isMoreOpen,
    control: (face, className) => (
      <button
        key="more"
        ref={more}
        type="button"
        data-item="more"
        aria-label={t('nav.moreLabel')}
        aria-current={inMore ? 'true' : undefined}
        aria-haspopup="dialog"
        aria-expanded={isMoreOpen}
        onClick={() => setMoreOpen(true)}
        className={className}
      >
        <span aria-hidden className="contents">
          {face}
        </span>
      </button>
    ),
  })
  return (
    <>
      <GlassMenu label={t('nav.admin')} items={items} />
      <Sheet open={isMoreOpen && !desktop} onOpenChange={setMoreOpen}>
        <SheetContent
          side="bottom"
          aria-describedby={undefined}
          onCloseAutoFocus={(event) => focusTrigger(event, more.current)}
        >
          <span aria-hidden className="mx-auto mt-2 h-1 w-9 shrink-0 rounded-full bg-text-3/60" />
          <SheetTitle className="type-display shrink-0 pt-2 pr-14 pb-2 pl-7 text-xl font-bold">
            {t('nav.admin')}
          </SheetTitle>
          <div className="min-h-0 overflow-y-auto overscroll-contain px-4 pb-[max(--spacing(4),var(--safe-bottom))]">
            <SidebarNav
              label={t('nav.admin')}
              groups={groups}
              rail={false}
              badges={{
                [ADMIN_INBOX]: { count: inbox, label: t('nav.inboxBadge', { count: inbox }) },
              }}
              onStay={() => setMoreOpen(false)}
              className="sm:block sm:columns-2 sm:gap-6 sm:*:break-inside-avoid"
            />
          </div>
        </SheetContent>
      </Sheet>
    </>
  )
}

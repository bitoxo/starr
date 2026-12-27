import {
  CompassIcon,
  EllipsisIcon,
  InboxIcon,
  LockOpenIcon,
  UserIcon,
  UsersIcon,
  ClapperboardIcon,
} from 'lucide-react'
import { useRef, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation } from 'react-router'

import { Logo } from '@/components/Logo'
import { NotificationBell } from '@/components/NotificationBell'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { focusTrigger } from '@/lib/returnFocus'
import { useNavTap } from '@/lib/scrollPlaces'

import { AccountMenu, type ShellVariant } from './AccountMenu'
import { GlassMenu, type MenuItem, type MenuSearch } from './GlassMenu'
import { type AdminExtras, adminNav, FOR_YOU, isActive, type NavEntry } from './nav'

/**
 * Below 1024 px, over the page: the wordmark, and the bell with the account menu, each on glass.
 * No bar: what is between them is the page, which fades out above.
 */
export function MobileTopBar({
  variant,
  home,
  homeLabel,
  tag,
}: {
  variant: ShellVariant
  home: string
  homeLabel: string
  tag?: ReactNode
}) {
  const homeTap = useNavTap(home)
  return (
    <header className="nav-hold pointer-events-none absolute inset-x-0 top-full flex h-14 items-center justify-between pr-[max(--spacing(3),var(--safe-right))] pl-[max(--spacing(3),var(--safe-left))] *:pointer-events-auto lg:hidden">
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
      <div className="glass flex items-center rounded-full">
        <NotificationBell scope={variant} />
        <AccountMenu variant={variant} layout="icon" />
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

/** Admin pages with an item of their own; the others are in the More menu. */
const TABBED = ['/admin/inbox', '/admin/requests', '/admin/people/members']
const inMore = (entry: NavEntry) => !TABBED.includes(entry.to)

function MoreItem({
  entry,
  active,
  onTap,
}: {
  entry: NavEntry
  active: boolean
  onTap: () => void
}) {
  const { t } = useTranslation()
  const Icon = entry.icon
  const tap = useNavTap(entry.to)
  return (
    <DropdownMenuItem asChild>
      <Link
        to={entry.to}
        state={tap.state}
        onClick={(event) => {
          // The menu closes by itself only when the tap leads to another page.
          onTap()
          tap.onClick(event)
        }}
        draggable={false}
        aria-current={active ? 'page' : undefined}
        className="min-h-11"
      >
        <Icon aria-hidden />
        {t(entry.label as 'nav.about')}
      </Link>
    </DropdownMenuItem>
  )
}

/**
 * The admin menu below 1024 px: Inbox with its count, Requests, People, and More, a menu
 * with every other admin page.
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
  const [moreOpen, setMoreOpen] = useState(false)
  const more = useRef<HTMLButtonElement>(null)
  const groups = adminNav(extras)
    .map((group) => ({ ...group, items: group.items.filter(inMore) }))
    .filter((group) => group.items.length > 0)
  const moreActive = groups.some((g) => g.items.some((entry) => isActive(entry, pathname)))
  items.push({
    to: 'more',
    icon: EllipsisIcon,
    label: t('nav.more'),
    active: moreActive,
    open: moreOpen,
    control: (face, className) => (
      <DropdownMenu key="more" open={moreOpen} onOpenChange={setMoreOpen}>
        <DropdownMenuTrigger
          ref={more}
          data-item="more"
          aria-label={t('nav.moreLabel')}
          aria-current={moreActive ? 'true' : undefined}
          // On the click, not on the first touch: that may become a drag.
          onPointerDown={(event) => event.preventDefault()}
          onClick={() => setMoreOpen(true)}
          className={className}
        >
          <span aria-hidden className="contents">
            {face}
          </span>
        </DropdownMenuTrigger>
        <DropdownMenuContent
          side="top"
          align="end"
          // Clear of the capsule around the item.
          sideOffset={24}
          onCloseAutoFocus={(event) => focusTrigger(event, more.current)}
          className="nav-hold w-60"
        >
          {groups.map((group, index) => (
            <div key={group.id}>
              {index > 0 && <DropdownMenuSeparator />}
              {group.heading && (
                <DropdownMenuLabel>{t(group.heading as 'nav.about')}</DropdownMenuLabel>
              )}
              {group.items.map((entry) => (
                <MoreItem
                  key={entry.to}
                  entry={entry}
                  active={isActive(entry, pathname)}
                  onTap={() => setMoreOpen(false)}
                />
              ))}
            </div>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
    ),
  })
  return <GlassMenu label={t('nav.admin')} items={items} />
}

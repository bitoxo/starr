import {
  CompassIcon,
  EllipsisIcon,
  InboxIcon,
  LockOpenIcon,
  SearchIcon,
  UserIcon,
  UsersIcon,
  ClapperboardIcon,
  type LucideIcon,
} from 'lucide-react'
import { useId, useRef, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation, useNavigate } from 'react-router'

import { Logo } from '@/components/Logo'
import { Marker } from '@/components/Marker'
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
import { cn } from '@/lib/utils'

import { AccountMenu, type ShellVariant } from './AccountMenu'
import { type AdminExtras, adminNav, FOCUS_SEARCH, FOR_YOU, isActive, type NavEntry } from './nav'

/** Below 1024 px: wordmark, search (members), bell and the account menu. No drawer. */
export function MobileTopBar({
  variant,
  home,
  homeLabel,
  tag,
  searchTo = '/search',
}: {
  variant: ShellVariant
  home: string
  homeLabel: string
  tag?: ReactNode
  /** The search page the button opens (the private area's own inside it). */
  searchTo?: string
}) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const homeTap = useNavTap(home)
  return (
    <header className="nav-hold flex h-14 items-center gap-1 border-b border-line bg-night-0 pr-safe-2 pl-safe-4 lg:hidden">
      <Link
        to={home}
        {...homeTap}
        draggable={false}
        aria-label={homeLabel}
        className="flex h-11 items-center rounded-control"
      >
        <Logo markClassName="size-6" className="[&>span:last-child]:text-xl" />
      </Link>
      {tag}
      <div className="ml-auto flex items-center">
        {variant === 'member' && (
          <button
            type="button"
            onClick={() => void navigate(searchTo, { state: FOCUS_SEARCH })}
            aria-label={t('nav.openSearch')}
            className="grid size-11 cursor-pointer place-items-center rounded-full text-text-2 transition-colors hover:bg-night-2 hover:text-text"
          >
            <SearchIcon aria-hidden className="size-5" strokeWidth={1.75} />
          </button>
        )}
        <NotificationBell scope={variant} />
        <AccountMenu variant={variant} layout="icon" />
      </div>
    </header>
  )
}

interface Tab {
  to: string
  icon: LucideIcon
  label: string
  active: boolean
  badge?: string | null
  /** What the count means, as the link's description (the name stays the label). */
  badgeLabel?: string
}

function TabLink({ tab }: { tab: Tab }) {
  const Icon = tab.icon
  const descriptionId = useId()
  const tap = useNavTap(tab.to)
  return (
    <Link
      to={tab.to}
      {...tap}
      draggable={false}
      aria-current={tab.active ? 'page' : undefined}
      aria-describedby={tab.badge ? descriptionId : undefined}
      className={cn(
        'relative flex min-h-12 flex-1 flex-col items-center justify-center gap-0.5 rounded-card text-xs transition-colors',
        tab.active ? 'text-text' : 'text-text-3 hover:text-text',
      )}
    >
      <span className="relative grid h-7 w-12 place-items-center rounded-full">
        {tab.active && <Marker />}
        <Icon aria-hidden className="size-5" strokeWidth={1.75} />
        {tab.badge && (
          <span
            aria-hidden
            className="chip type-data absolute -top-1 left-7 min-w-4 rounded-full px-1 text-center text-[10px] leading-4 font-semibold [--chip:var(--color-warn)]"
          >
            {tab.badge}
          </span>
        )}
      </span>
      {tab.label}
      {tab.badge && tab.badgeLabel && (
        <span id={descriptionId} hidden>
          {tab.badgeLabel}
        </span>
      )}
    </Link>
  )
}

/** Its height is `--bar-room` in `index.css`: what sticks to the lower edge stands above it. */
function TabBar({ label, children }: { label: string; children: ReactNode }) {
  return (
    <nav
      aria-label={label}
      data-marker-row
      className="nav-hold sticky bottom-0 z-40 flex gap-1 border-t border-line bg-night-1 pt-1 pr-[max(--spacing(2),var(--safe-right))] pb-[max(--spacing(1),var(--safe-bottom))] pl-[max(--spacing(2),var(--safe-left))] lg:hidden"
    >
      {children}
    </nav>
  )
}

/**
 * The member tab bar below 1024 px: Discover (also on the category pages), Search, For you (only
 * when there is something on it), Requests, Profile (with My services), and Private only while the session
 * has unlocked it — absent otherwise.
 */
export function MemberTabBar({ forYou, privateOpen }: { forYou: boolean; privateOpen: boolean }) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const tabs: Tab[] = [
    {
      to: '/',
      icon: CompassIcon,
      label: t('nav.discover'),
      active: pathname === '/' || pathname.startsWith('/discover/'),
    },
    { to: '/search', icon: SearchIcon, label: t('nav.search'), active: pathname === '/search' },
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
    tabs.push({
      to: '/private',
      icon: LockOpenIcon,
      label: t('nav.private'),
      active: pathname === '/private' || pathname.startsWith('/private/'),
    })
  }
  return (
    <TabBar label={t('nav.member')}>
      {tabs.map((tab) => (
        <TabLink key={tab.to} tab={tab} />
      ))}
    </TabBar>
  )
}

/** Admin pages with a tab of their own; the others are in the More menu. */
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
 * The admin tab bar below 1024 px: Inbox with its count, Requests, People, and More, a menu
 * with every other admin page.
 */
export function AdminTabBar({ inbox, extras }: { inbox: number; extras: AdminExtras }) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const tabs: Tab[] = [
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
  return (
    <TabBar label={t('nav.admin')}>
      {tabs.map((tab) => (
        <TabLink key={tab.to} tab={tab} />
      ))}
      <DropdownMenu open={moreOpen} onOpenChange={setMoreOpen}>
        <DropdownMenuTrigger
          ref={more}
          aria-label={t('nav.moreLabel')}
          className={cn(
            'flex min-h-12 flex-1 cursor-pointer flex-col items-center justify-center gap-0.5 rounded-card text-xs transition-colors data-[state=open]:text-text',
            moreActive ? 'text-text' : 'text-text-3 hover:text-text',
          )}
        >
          <span className="relative grid h-7 w-12 place-items-center rounded-full">
            {moreActive && <Marker />}
            <EllipsisIcon aria-hidden className="size-5" strokeWidth={1.75} />
          </span>
          <span aria-hidden>{t('nav.more')}</span>
        </DropdownMenuTrigger>
        <DropdownMenuContent
          side="top"
          align="end"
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
    </TabBar>
  )
}

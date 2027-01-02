import {
  Component,
  lazy,
  Suspense,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from 'react'
import { useTranslation } from 'react-i18next'
import { Outlet, useLocation, useNavigate, useNavigationType, useSearchParams } from 'react-router'

import { useAttention } from '@/api/attention'
import { useDiscoverCategories } from '@/api/discover'
import { useHasForYou } from '@/api/forYou'
import { homePath, useSession } from '@/auth/session'
import { AnnouncementStrip } from '@/components/Announcement'
import { NotificationBell } from '@/components/NotificationBell'
import {
  PrivateGateAnnouncer,
  PrivateGateIndicator,
  PrivateGateNotice,
} from '@/components/PrivateGate'
import { PrivateSearchPill } from '@/components/private/PrivateSearchPill'
import { SearchPill } from '@/components/SearchPill'
import { AccountMenu, type ShellVariant } from '@/components/shell/AccountMenu'
import { MemberViewStrip } from '@/components/shell/MemberViewStrip'
import { MenuPlaceProvider, MenuPlaceSlot } from '@/components/shell/menuPlace'
import { AdminMenu, MemberMenu, MobileTopBar } from '@/components/shell/MobileNav'
import {
  ADMIN_INBOX,
  ADMIN_PLACES,
  FOCUS_SEARCH,
  isBrowseCategory,
  memberNav,
} from '@/components/shell/nav'
import {
  isShortcutTarget,
  useLessTransparency,
  useShortcutsEnabled,
} from '@/components/shell/prefs'
import { PlaceNav } from '@/components/shell/PlaceNav'
import { useRouteTitle } from '@/components/shell/routeTitle'
import { Sidebar, SidebarNav } from '@/components/shell/Sidebar'
import { useSidebar, type SidebarState } from '@/components/shell/useSidebar'
import { usePrivateGate } from '@/lib/privateGate'
import { cn } from '@/lib/utils'

export type { ShellVariant } from '@/components/shell/AccountMenu'

/*
 * The detail overlay is its own chunk: fetched when `?title=` first appears, or quietly once the
 * page is idle. It is mounted (closed) as soon as the chunk is there, so the first open does not
 * suspend (React holds a revealed Suspense boundary back for ~300 ms), and stays mounted so it can
 * close and give focus back.
 */
const loadDetailView = () => import('@/components/DetailView')
const DetailViewHost = lazy(() => loadDetailView().then((m) => ({ default: m.DetailViewHost })))

/** A chunk that failed to load (offline, or gone after an update) never takes the page down. */
class QuietBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false }
  static getDerivedStateFromError() {
    return { failed: true }
  }
  render() {
    return this.state.failed ? null : this.props.children
  }
}

function LazyDetailView() {
  const [params] = useSearchParams()
  const wanted = params.has('title')
  const [mounted, setMounted] = useState(wanted)
  if (wanted && !mounted) setMounted(true)
  useEffect(() => {
    let live = true
    const warm = () =>
      void loadDetailView().then(
        () => live && setMounted(true),
        () => undefined,
      )
    if (typeof window.requestIdleCallback === 'function') {
      const id = window.requestIdleCallback(warm, { timeout: 4000 })
      return () => {
        live = false
        window.cancelIdleCallback(id)
      }
    }
    const id = window.setTimeout(warm, 2000)
    return () => {
      live = false
      window.clearTimeout(id)
    }
  }, [])
  if (!mounted) return null
  return (
    <QuietBoundary>
      <Suspense fallback={null}>
        <DetailViewHost />
      </Suspense>
    </QuietBoundary>
  )
}

/** Marks the admin area so it never gets confused with the member view. */
function AdminTag() {
  const { t } = useTranslation()
  return (
    <span className="rounded-full border border-line px-2 py-0.5 text-xs text-text-2 max-lg:border-text/40 max-lg:text-text">
      {t('account.roleAdmin')}
    </span>
  )
}

/**
 * What waits for an admin: one count from the attention list for the sidebar badge, the menu,
 * the Inbox heading and counters, the bell and `document.title`. The same answer says whether
 * members miss albums.
 */
function useInbox(): { count: number; albumNotes: boolean } {
  const data = useAttention().data
  return { count: data?.total ?? 0, albumNotes: data?.albumNotes ?? false }
}

function searchField(): HTMLInputElement | null {
  return document.querySelector<HTMLInputElement>('#main form[role="search"] input')
}

/**
 * Single-key shortcuts: `[` toggles the sidebar, `/` jumps to the search field. Ignored while
 * typing, with modifiers, and when switched off in this browser (WCAG 2.1.4).
 */
function useShellShortcuts(sidebar: SidebarState, variant: ShellVariant) {
  const enabled = useShortcutsEnabled()
  const navigate = useNavigate()
  const searchTo = useSearchTarget()
  const { desktop, toggle } = sidebar
  useEffect(() => {
    if (!enabled) return
    const onKey = (event: KeyboardEvent) => {
      if (!isShortcutTarget(event)) return
      if (event.key === '[' && desktop) {
        event.preventDefault()
        toggle()
      } else if (event.key === '/' && variant === 'member') {
        event.preventDefault()
        const field = searchField()
        if (field && field.offsetParent !== null) field.focus()
        else void navigate(searchTo, { state: FOCUS_SEARCH })
      }
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [enabled, desktop, toggle, variant, navigate, searchTo])
}

/** Inside the unlocked private area (`/private…`) the header search is the area's own. */
function usePrivateSearchHere(): boolean {
  const unlocked = useSession().me?.privateCategory?.unlocked === true
  const { pathname } = useLocation()
  return unlocked && (pathname === '/private' || pathname.startsWith('/private/'))
}

/** Where the search button and `/` go when no search field is on screen. */
function useSearchTarget(): string {
  return usePrivateSearchHere() ? '/private/search' : '/search'
}

/** Arriving with `FOCUS_SEARCH` (the menu's search button, `/`) puts focus into the field. */
function useFocusSearchOnArrival() {
  const location = useLocation()
  // Only on the way there, not when Back returns to that entry (no surprise keyboard).
  const pushed = useNavigationType() === 'PUSH'
  const wanted =
    pushed && (location.state as { focusSearch?: boolean } | null)?.focusSearch === true
  useEffect(() => {
    if (wanted) searchField()?.focus()
  }, [wanted, location.key])
}

function MemberSidebarNav({ rail }: { rail: boolean }) {
  const { t } = useTranslation()
  // The private area is in the menu only while this session has unlocked it: not rendered at all
  // otherwise, not hidden.
  const unlocked = useSession().me?.privateCategory?.unlocked === true
  // Switched on, ready or not: a category that isn't ready says so on its page.
  const categories = (useDiscoverCategories().data ?? [])
    .filter((c) => c.enabled)
    .map((c) => c.category as string)
    .filter(isBrowseCategory)
  const forYou = useHasForYou() === true
  const groups = memberNav(categories, { forYou, privateOpen: unlocked })
  return <SidebarNav label={t('nav.member')} groups={groups} rail={rail} />
}

function AdminSidebarNav({ rail, inbox }: { rail: boolean; inbox: number }) {
  const { t } = useTranslation()
  return (
    <SidebarNav
      label={t('nav.admin')}
      groups={[{ id: 'places', items: ADMIN_PLACES }]}
      rail={rail}
      badges={{ [ADMIN_INBOX]: { count: inbox, label: t('nav.inboxBadge', { count: inbox }) } }}
    />
  )
}

export function AppShell({ variant }: { variant: ShellVariant }) {
  return (
    <MenuPlaceProvider>{variant === 'admin' ? <AdminShell /> : <MemberShell />}</MenuPlaceProvider>
  )
}

function MemberShell() {
  const unlocked = useSession().me?.privateCategory?.unlocked === true
  const forYou = useHasForYou() === true
  const { pathname } = useLocation()
  const privateSearch = usePrivateSearchHere()
  const searchTo = useSearchTarget()
  // Below 1024 px the search lives behind the menu's round button and on its own page.
  const onSearch = pathname === '/search' || (privateSearch && pathname === '/private/search')
  const searchRow = useRef<HTMLDivElement>(null)
  // Phones open the keyboard only for a focus within the tap itself, when the page is not there
  // yet: until then the field has the focus unseen (`index.css`).
  const openSearch = () => {
    // On the search page the field is in sight already.
    if (!onSearch) searchRow.current?.setAttribute('data-opening', '')
    searchRow.current?.querySelector('input')?.focus({ preventScroll: true })
  }
  useLayoutEffect(() => {
    if (onSearch) searchRow.current?.removeAttribute('data-opening')
  }, [onSearch])
  return (
    <Frame
      variant="member"
      nav={(rail) => <MemberSidebarNav rail={rail} />}
      menu={
        <MemberMenu
          forYou={forYou}
          privateOpen={unlocked}
          search={{ to: searchTo, active: onSearch, onOpen: openSearch }}
        />
      }
      header={
        // Above the Discover hero, which reaches up under this row.
        <div
          ref={searchRow}
          onBlur={() => searchRow.current?.removeAttribute('data-opening')}
          className={cn(
            'search-row relative z-10 mb-8 flex items-center gap-4 lg:mb-10',
            !onSearch && 'max-lg:hidden',
          )}
        >
          <div className="min-w-0 flex-1">
            {/* Separate components: a private term never reaches the global pill. */}
            {privateSearch ? <PrivateSearchPill key="private" /> : <SearchPill key="all" />}
          </div>
          <div className="max-lg:hidden">
            <PrivateGateIndicator layout="bar" />
          </div>
        </div>
      }
    />
  )
}

function AdminShell() {
  const { count: inbox, albumNotes } = useInbox()
  return (
    <Frame
      variant="admin"
      nav={(rail) => <AdminSidebarNav rail={rail} inbox={inbox} />}
      menu={<AdminMenu inbox={inbox} />}
      header={
        <>
          <AdminGateBar />
          <PlaceNav albumNotes={albumNotes} />
        </>
      }
      titleCount={inbox}
    />
  )
}

/**
 * The shell: collapsible sidebar at ≥ 1024 px, a floating header and menu below, the private gate's
 * indicator and notice, the member view's, and per-route `document.title`.
 */
function Frame({
  variant,
  nav,
  menu,
  header,
  titleCount = 0,
}: {
  variant: ShellVariant
  nav: (rail: boolean) => ReactNode
  menu: ReactNode
  header: ReactNode
  /** Admins: the Inbox count leads the tab title. */
  titleCount?: number
}) {
  const { t } = useTranslation()
  const sidebar = useSidebar()
  const solid = useLessTransparency()
  // On the root: the detail view is not inside the shell.
  useLayoutEffect(() => {
    document.documentElement.toggleAttribute('data-solid', solid)
    return () => document.documentElement.removeAttribute('data-solid')
  }, [solid])
  const home = homePath(variant)
  const homeLabel = variant === 'admin' ? t('app.adminHome') : t('app.home')
  usePrivateGate(home)
  useRouteTitle(titleCount)
  useShellShortcuts(sidebar, variant)
  useFocusSearchOnArrival()

  // The grid column follows the sidebar; the 1024–1279 px overlay keeps the rail's column.
  const column = sidebar.expanded && !sidebar.overlay ? '240px' : '72px'
  return (
    <div
      style={{ '--sidebar-width': column } as CSSProperties}
      className="flex min-h-dvh flex-col lg:grid lg:grid-cols-[calc(var(--sidebar-width)+var(--safe-left))_minmax(0,1fr)] lg:motion-safe:transition-[grid-template-columns] lg:motion-safe:duration-(--dur-3) lg:motion-safe:ease-in-out"
    >
      <a
        href="#main"
        className="sr-only z-50 rounded-full bg-polaris px-4 py-2 text-polaris-ink focus:not-sr-only focus:fixed focus:top-safe-3 focus:left-safe-3"
      >
        {t('nav.skipToContent')}
      </a>

      <Sidebar
        state={sidebar}
        home={home}
        homeLabel={homeLabel}
        tag={variant === 'admin' ? <AdminTag /> : undefined}
        nav={nav}
        footer={(rail) => (
          <>
            <NotificationBell scope={variant} layout={rail ? 'rail' : 'row'} />
            <AccountMenu variant={variant} layout={rail ? 'rail' : 'row'} />
          </>
        )}
      />

      {/* Clips what a page draws past its end (the 64 rem ambient layer behind a short page),
          so the document never scrolls into empty space. `clip`, not `hidden`: no scroll
          container, so the sticky bars keep sticking to the viewport. From 1024 px the sidebar has
          the left edge. */}
      <div className="flex min-w-0 flex-1 flex-col overflow-y-clip lg:[--safe-left:0px]">
        {/* From 1024 px one sticky stack, so the strips never overlap. Below, the announcement is
            the first thing on the page and scrolls away with it. */}
        <div className="relative z-39 pt-safe-0 lg:sticky lg:top-0 lg:z-40">
          {variant === 'member' && <MemberViewStrip layout="strip" />}
          {variant === 'member' && <AnnouncementStrip />}
        </div>
        {/* Below 1024 px the header floats over the page and stays there. */}
        <div className="sticky top-safe-0 z-40 h-0 lg:hidden">
          <div aria-hidden className="edge-top" />
          <MobileTopBar
            variant={variant}
            home={home}
            homeLabel={homeLabel}
            tag={variant === 'admin' ? <AdminTag /> : undefined}
          >
            {variant === 'member' && <MemberViewStrip layout="pill" />}
            <PrivateGateIndicator layout="pill" />
          </MobileTopBar>
        </div>
        <PrivateGateAnnouncer />

        <main
          id="main"
          tabIndex={-1}
          className="min-w-0 flex-1 pt-[calc(var(--header-room)-var(--safe-top))] pb-(--bar-room) outline-none lg:pt-0"
        >
          <div
            className={cn(
              'mx-auto w-full px-gutter',
              variant === 'admin'
                ? 'max-w-7xl gutter-4 py-6 sm:gutter-8'
                : 'max-w-[96rem] gutter-4 py-8 sm:gutter-10 lg:py-14',
            )}
          >
            {header}
            <PrivateGateNotice />
            <Outlet />
          </div>
        </main>
        <div aria-hidden className="edge-bottom lg:hidden" />
        {menu}
        <MenuPlaceSlot />
      </div>
      {variant === 'member' && <LazyDetailView />}
    </div>
  )
}

/** The admin shell has no search pill: the indicator gets its own line while unlocked. */
function AdminGateBar() {
  const unlocked = useSession().me?.privateCategory?.unlocked === true
  if (!unlocked) return null
  return (
    <div className="mb-4 flex justify-end max-lg:hidden">
      <PrivateGateIndicator layout="bar" />
    </div>
  )
}

/** Page title block. Member pages get the large display size, admin pages stay compact. */
export function PageHeader({
  variant,
  title,
  description,
  actions,
  className,
}: {
  variant: ShellVariant
  title: string
  description?: string
  actions?: ReactNode
  className?: string
}) {
  return (
    <div
      className={cn(
        'flex flex-wrap items-end justify-between gap-4',
        variant === 'admin' ? 'mb-6' : 'mb-10',
        className,
      )}
    >
      <div className="flex flex-col gap-1.5">
        <h1
          className={cn(
            'type-display font-extrabold text-text',
            variant === 'admin' ? 'text-2xl' : 'text-3xl sm:text-4xl',
          )}
        >
          {title}
        </h1>
        {description && <p className="text-base text-text-2">{description}</p>}
      </div>
      {actions}
    </div>
  )
}

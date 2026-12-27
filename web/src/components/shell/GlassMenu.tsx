import { type LucideIcon, SearchIcon } from 'lucide-react'
import {
  type CSSProperties,
  type MouseEvent,
  type ReactNode,
  use,
  useEffect,
  useId,
  useState,
} from 'react'
import { useTranslation } from 'react-i18next'
import { Link, UNSAFE_DataRouterContext, useLocation } from 'react-router'

import { useNavTap } from '@/lib/scrollPlaces'
import { useTyping } from '@/lib/typing'

import { useLens } from './lens'
import { useMenuPlaceTaken } from './menuPlace'
import { FOCUS_SEARCH } from './nav'

/** What an item of the menu shows. */
export interface Face {
  icon: LucideIcon
  label: string
  badge?: string | null
}

export interface MenuItem extends Face {
  /** Where it leads; also what tells it from the others. */
  to: string
  /** The page on screen is this one or belongs to it. */
  active: boolean
  /** What the count means, as the link's description (the name stays the label). */
  badgeLabel?: string
  /** Its own menu is open: the lens waits there meanwhile. */
  open?: boolean
  /** Instead of the link: a control of its own, with `data-item`, around the face. */
  control?: (face: ReactNode, className: string) => ReactNode
}

const ITEM =
  'group/item relative z-1 flex min-w-0 cursor-pointer rounded-full -outline-offset-2 forced-colors:aria-[current]:border-2 forced-colors:aria-[current]:border-[Highlight]'

/** The words come from the stylesheet (`data-word`), so copies are not in the page's text. */
function ItemFace({ item, copy, chosen }: { item: Face; copy?: boolean; chosen?: boolean }) {
  const Icon = item.icon
  return (
    <span className="menu-face" data-chosen={chosen || undefined}>
      <span className="relative">
        <Icon aria-hidden className="size-5.5 phone-flat:size-5" strokeWidth={1.75} />
        {item.badge && (
          <span
            aria-hidden
            data-word={copy ? item.badge : undefined}
            className="menu-badge chip type-data [--chip:var(--color-warn)]"
          >
            {!copy && item.badge}
          </span>
        )}
      </span>
      <span data-word={copy ? item.label : undefined} className="menu-word">
        {!copy && item.label}
      </span>
    </span>
  )
}

function Item({ item, chosen }: { item: MenuItem; chosen: boolean }) {
  const descriptionId = useId()
  const tap = useNavTap(item.to)
  const face = <ItemFace item={item} chosen={chosen} />
  if (item.control) return item.control(face, ITEM)
  return (
    <Link
      to={item.to}
      {...tap}
      draggable={false}
      data-item={item.to}
      aria-current={item.active ? 'page' : undefined}
      aria-describedby={item.badge ? descriptionId : undefined}
      className={ITEM}
    >
      {face}
      {item.badge && item.badgeLabel && (
        <span id={descriptionId} hidden>
          {item.badgeLabel}
        </span>
      )}
    </Link>
  )
}

/**
 * The entry just tapped, until its page is there: the lens does not wait for the page to load. If
 * the page does not come (unsaved input holds it back), the lens goes back.
 */
function useAimed(): [string | null, (to: string) => void] {
  const { key } = useLocation()
  const router = use(UNSAFE_DataRouterContext)?.router
  const [aimed, setAimed] = useState<{ to: string; key: string } | null>(null)
  const to = aimed?.key === key ? aimed.to : null
  useEffect(() => {
    if (to === null || !router) return
    const look = () => {
      const { navigation, location } = router.state
      if (navigation.state === 'idle' && location.key === key) setAimed(null)
    }
    const timer = window.setTimeout(look, 100)
    const stop = router.subscribe(look)
    return () => {
      window.clearTimeout(timer)
      stop()
    }
  }, [to, key, router])
  return [to, (to) => setAimed({ to, key })]
}

/** The way to the search, a round button of its own at the menu's end. */
export interface MenuSearch {
  to: string
  active: boolean
  /** Within the tap that leads there: phones open the keyboard for nothing else. */
  onOpen?: () => void
}

/**
 * The menu below 1024 px: a glass capsule that floats above the page's lower edge, with a lens on
 * the chosen item, and the search beside it. It stays where it is while the page scrolls and makes
 * room while someone types or has selected something. The room it takes is `--bar-room` in `index.css`.
 */
export function GlassMenu({
  label,
  items,
  search,
}: {
  label: string
  items: MenuItem[]
  search?: MenuSearch
}) {
  const typing = useTyping(useLocation().key)
  const taken = useMenuPlaceTaken()
  const [aimed, aim] = useAimed()
  const here = items.find((item) => item.open) ?? items.find((item) => item.active)
  const chosen = aimed ?? (search?.active ? search : here)?.to
  const index = items.findIndex((item) => item.to === chosen)
  const { capsule, row, handlers } = useLens(items.length, index)

  const onClick = (event: MouseEvent) => {
    const link = event.target instanceof Element && event.target.closest('a[data-item]')
    // A new tab leaves this page as it is; everything else the link has handled itself.
    if (link && event.defaultPrevented) aim(link.getAttribute('data-item') ?? '')
  }

  const copies = (chosen: boolean) =>
    items.map((item) => <ItemFace key={item.to} item={item} copy chosen={chosen} />)

  return (
    <nav
      aria-label={label}
      data-away={typing || taken || undefined}
      // While someone types it can still be reached with the Tab key, not behind a selection's bar.
      inert={taken || undefined}
      onClick={onClick}
      className="glass-menu nav-hold lg:hidden"
    >
      <div ref={capsule} {...handlers} className="glass menu-capsule">
        <span aria-hidden className="menu-glow" />
        <div
          ref={row}
          style={{ '--count': items.length } as CSSProperties}
          className="relative grid h-full auto-cols-fr grid-flow-col"
        >
          {/* A new one for another number of items: it is in its place without a glide. */}
          <span key={items.length} aria-hidden data-lens className="contents">
            <span className="lens-rest" />
            <span className="lens-lifted">
              <span className="lens-beside" data-side="before">
                <span className="lens-strip">{copies(false)}</span>
              </span>
              <span className="lens-beside" data-side="after">
                <span className="lens-strip">{copies(false)}</span>
              </span>
              <span className="lens">
                <span className="lens-enlarged">
                  <span className="lens-strip">{copies(true)}</span>
                </span>
              </span>
            </span>
          </span>
          {items.map((item) => (
            <Item key={item.to} item={item} chosen={item.to === chosen} />
          ))}
        </div>
      </div>
      {search && <SearchButton {...search} chosen={search.to === chosen} />}
    </nav>
  )
}

function SearchButton({ to, active, onOpen, chosen }: MenuSearch & { chosen: boolean }) {
  const { t } = useTranslation()
  const tap = useNavTap(to)
  return (
    <Link
      to={to}
      state={{ ...tap.state, ...FOCUS_SEARCH }}
      onClick={(event) => {
        tap.onClick(event)
        const here = !event.metaKey && !event.ctrlKey && !event.shiftKey && !event.altKey
        if (here && !event.defaultPrevented) onOpen?.()
      }}
      draggable={false}
      data-item={to}
      aria-label={t('nav.search')}
      aria-current={active ? 'page' : undefined}
      className="glass menu-search forced-colors:aria-[current]:border-2 forced-colors:aria-[current]:border-[Highlight]"
    >
      <span aria-hidden data-chosen={chosen || undefined} className="menu-search-mark" />
      <SearchIcon aria-hidden className="relative size-5.5 phone-flat:size-5" strokeWidth={1.75} />
    </Link>
  )
}

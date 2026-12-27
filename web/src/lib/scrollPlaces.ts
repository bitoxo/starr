import { type MouseEvent, useLayoutEffect } from 'react'
import { type Location, type NavigationType, useLocation, useNavigationType } from 'react-router'

import { scrollBehavior } from '@/lib/motion'

/*
 * Where each page is scrolled to (design README, "Scrolling"). A page opened anew starts at its
 * top, a navigation entry returns to the place its page had, Back and Forward to the place of their
 * history entry; whatever changes within a page (`?title=`, filters, a search) leaves it alone.
 *
 * React Router's `<ScrollRestoration>` does not do: it knows one kind of key for tabs and Back
 * alike, and it scrolls once, when the content is often not there yet.
 */

/** Link state of a tab within a page that is a route of its own: the page stays where it is. */
export const KEEP_PLACE = { scroll: 'keep' } as const
/** Link state of the navigation's entries and of links back: to the place the page had. */
export const OWN_PLACE = { scroll: 'own' } as const

/** Content that comes later still finds its place for this long. */
const HOLD_MS = 10_000
/** The place of the page on screen, for a reload; with the entry's key, never its address. */
const STORED = 'starr.scroll'

const entries = new Map<string, number>()
const pages = new Map<string, number>()
let here: Location | null = null
/** Where the page is, or is on its way to while its content loads. */
let y = 0
/** How the page on screen was reached, and from which one: a redirect carries on from there. */
let last: { mode: unknown; from: string } = { mode: undefined, from: '' }
let hold: { applied: number; height: number; stop: () => void } | null = null

/** Plain anchors all have the key `default`: the address tells them apart. */
const entryId = ({ key, pathname, hash }: Location) => `${key} ${pathname}${hash}`

/** A page is its path and filters: a filtered list has a place of its own. */
function pageId({ pathname, search }: Location): string {
  const params = new URLSearchParams(search)
  params.delete('title')
  return `${pathname}?${params.toString()}`
}

/** A layer with an entry of its own (`useLayerEntry`). */
const layerOf = ({ state }: Location) => (state as { layer?: unknown } | null)?.layer
const titleOf = ({ search }: Location) => new URLSearchParams(search).get('title')

export function forgetPlaces() {
  release()
  entries.clear()
  pages.clear()
  here = null
  last = { mode: undefined, from: '' }
  y = 0
}

function release() {
  hold?.stop()
  hold = null
}

/** To `target`, and again whenever the page changes its height, until someone else scrolls. */
function goTo(target: number) {
  release()
  y = target
  if (target <= 0) {
    window.scrollTo(0, 0)
    return
  }
  const apply = () => {
    if (window.scrollY !== target) window.scrollTo(0, target)
    if (hold) {
      hold.applied = window.scrollY
      hold.height = document.documentElement.scrollHeight
    }
  }
  const observer = new ResizeObserver(apply)
  const letGo = () => {
    release()
    y = window.scrollY
  }
  const timer = window.setTimeout(letGo, HOLD_MS)
  // Who uses the content sees it as it is now. The navigation is not content.
  const onUse = (event: Event) => {
    if (event.target instanceof Element && event.target.closest('main')) letGo()
  }
  const uses = ['click', 'wheel', 'touchmove']
  uses.forEach((use) => document.addEventListener(use, onUse, { capture: true, passive: true }))
  hold = {
    applied: 0,
    height: 0,
    stop: () => {
      observer.disconnect()
      window.clearTimeout(timer)
      uses.forEach((use) => document.removeEventListener(use, onUse, true))
    },
  }
  apply()
  observer.observe(document.body)
}

function onScroll() {
  if (hold) {
    if (window.scrollY === hold.applied) return
    // The page got shorter and took the view along: nobody scrolled, and `apply` comes next.
    if (document.documentElement.scrollHeight !== hold.height) return
    release()
  }
  y = window.scrollY
}

function toAnchor(hash: string): boolean {
  let id = hash.slice(1)
  try {
    id = decodeURIComponent(id)
  } catch {
    // Not encoded properly: as it is.
  }
  const target = id ? document.getElementById(id) : null
  if (!target) return false
  release()
  target.scrollIntoView()
  y = window.scrollY
  return true
}

/** The place this entry had before the document was loaded again. */
function placeBeforeReload(key: string): number | undefined {
  const [navigation] = performance.getEntriesByType('navigation') as PerformanceNavigationTiming[]
  // Every typed address has the key `default`: only a reload surely shows the same page again.
  const same = navigation?.type === 'back_forward' && key !== 'default'
  if (navigation?.type !== 'reload' && !same) return undefined
  try {
    const stored: unknown = JSON.parse(sessionStorage.getItem(STORED) ?? 'null')
    if (stored && typeof stored === 'object' && 'key' in stored && 'y' in stored) {
      if (stored.key === key && typeof stored.y === 'number') return stored.y
    }
  } catch {
    // Storage blocked or not ours: the page starts at its top.
  }
  return undefined
}

function arrive(next: Location, type: NavigationType) {
  const from = here
  if (from === next) return
  here = next
  if (!from) {
    const before = placeBeforeReload(next.key)
    if (before !== undefined) goTo(before)
    return
  }
  entries.set(entryId(from), y)
  pages.set(pageId(from), y)

  if (from.pathname === next.pathname) {
    // Another filter or search brings content of its own: nothing left to wait for.
    if (hold && pageId(from) !== pageId(next)) {
      release()
      y = window.scrollY
    }
    if (type !== 'POP' || titleOf(from) !== titleOf(next)) return
    // A layer that closes: the page below may be on its way to the top.
    if (layerOf(from) !== layerOf(next)) return
    // An anchor just followed is there already; one that Back returns to is not.
    if (next.hash && next.hash !== from.hash) toAnchor(next.hash)
    else goTo(entries.get(entryId(next)) ?? y)
    return
  }
  if (next.pathname === '/login') {
    // Whoever signs in next starts afresh.
    entries.clear()
    pages.clear()
  }
  // A redirect (`<Navigate replace>`, without a state) carries on what led to it.
  const redirect = type === 'REPLACE' && next.state == null
  const mode = redirect ? last.mode : (next.state as { scroll?: unknown } | null)?.scroll
  // The navigation led back to the page it was used on: like a tap on the active tab.
  const backHere = redirect && mode === OWN_PLACE.scroll && last.from === pageId(next)
  last = { mode, from: pageId(from) }
  if (type === 'POP') goTo(entries.get(entryId(next)) ?? 0)
  else if (backHere) goTo(0)
  else if (mode === OWN_PLACE.scroll) goTo(pages.get(pageId(next)) ?? 0)
  else if (mode === KEEP_PLACE.scroll) goTo(y)
  else if (!next.hash || !toAnchor(next.hash)) goTo(0)
}

/** Once, around all routes. */
export function useScrollPlaces() {
  const location = useLocation()
  const type = useNavigationType()
  useLayoutEffect(() => {
    window.history.scrollRestoration = 'manual'
    const onHide = () => {
      try {
        if (here) sessionStorage.setItem(STORED, JSON.stringify({ key: here.key, y }))
      } catch {
        // Storage blocked: a reload starts at the top.
      }
    }
    window.addEventListener('scroll', onScroll, { passive: true })
    window.addEventListener('pagehide', onHide)
    return () => {
      window.removeEventListener('scroll', onScroll)
      window.removeEventListener('pagehide', onHide)
    }
  }, [])
  useLayoutEffect(() => arrive(location, type), [location, type])
}

/**
 * For a link of the navigation: it returns to the place its page had. On that page already, a tap
 * goes to the top; there, the next one takes the filters off (the link's address has none).
 */
export function useNavTap(to: string): {
  state: typeof OWN_PLACE
  onClick: (event: MouseEvent<HTMLAnchorElement>) => void
} {
  const { pathname, search } = useLocation()
  return {
    state: OWN_PLACE,
    onClick: (event) => {
      if (pathname !== to) return
      if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
        return
      }
      if (search && window.scrollY <= 0) return
      event.preventDefault()
      release()
      y = window.scrollY
      window.scrollTo({ top: 0, behavior: scrollBehavior() })
    },
  }
}

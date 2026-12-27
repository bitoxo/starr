import {
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react'
import { flushSync } from 'react-dom'

/*
 * Motion (design README A2): CSS motion goes through Tailwind's `motion-safe:` variants and the
 * `--dur-*`/`--ease-*` tokens in `index.css`; script-driven motion (smooth scrolling, timers) asks
 * `useReducedMotion()`. With `prefers-reduced-motion: reduce` nothing translates or scales.
 */

const QUERY = '(prefers-reduced-motion: reduce)'

function media(): MediaQueryList | null {
  return typeof window !== 'undefined' && typeof window.matchMedia === 'function'
    ? window.matchMedia(QUERY)
    : null
}

/** The user asked for reduced motion (now, outside React). */
export function prefersReducedMotion(): boolean {
  return media()?.matches ?? false
}

function subscribe(onChange: () => void): () => void {
  const list = media()
  list?.addEventListener('change', onChange)
  return () => list?.removeEventListener('change', onChange)
}

/** The user asked for reduced motion; follows changes of the setting. */
export function useReducedMotion(): boolean {
  return useSyncExternalStore(subscribe, prefersReducedMotion, () => false)
}

/** `scroll-behavior` for script-driven scrolling: smooth only with motion allowed. */
export function scrollBehavior(): ScrollBehavior {
  return prefersReducedMotion() ? 'auto' : 'smooth'
}

/**
 * Cover lift on hover and keyboard focus (lift 3 px, scale 1.03, `--dur-2`), only with motion
 * allowed; the Polaris ring is applied separately and stays under reduced motion. `trigger` is
 * the variant that marks focus: the group itself, or a `.peer` control inside it.
 */
export function coverLift(trigger: 'group' | 'peer' = 'group'): string {
  const focus =
    trigger === 'peer'
      ? 'motion-safe:group-has-[.peer:focus-visible]:-translate-y-[3px] motion-safe:group-has-[.peer:focus-visible]:scale-[1.03]'
      : 'motion-safe:group-focus-visible:-translate-y-[3px] motion-safe:group-focus-visible:scale-[1.03]'
  return `motion-safe:transition-transform motion-safe:duration-(--dur-2) motion-safe:ease-out motion-safe:group-hover:-translate-y-[3px] motion-safe:group-hover:scale-[1.03] ${focus}`
}

/**
 * A CSS `<time>` (`320ms`, `.32s`) in milliseconds, else `fallback`. For the `--dur-*` tokens
 * read in script: the production build's CSS minifier rewrites `320ms` as `.32s`.
 */
export function cssTime(value: string, fallback: number): number {
  const match = /^(\d*\.?\d+)(ms|s)$/i.exec(value.trim())
  if (!match) return fallback
  const amount = Number(match[1])
  return match[2]?.toLowerCase() === 's' ? amount * 1000 : amount
}

/**
 * A pressed button gives way a little. Not while it is off, not under reduced motion, and not as
 * the trigger of an open layer: the layer is placed on the trigger's box, which has to be at its
 * full size by then. Goes with a transition that includes `scale`.
 */
export const PRESS =
  'motion-safe:not-disabled:not-aria-disabled:not-data-[state=open]:active:scale-97 data-[state=open]:transition-none'

/**
 * Popovers, menus and tooltips: grow and fade from their trigger, `--dur-2`, back at 0.7×
 * (the defaults of `animate-in` and `animate-out` in `index.css`). Add the layer's own
 * `origin-(--radix-…-content-transform-origin)`.
 */
export const LAYER_MOTION =
  'animate-in fade-in-0 motion-safe:zoom-in-94 data-[state=closed]:pointer-events-none! data-[state=closed]:animate-out data-[state=closed]:fade-out-0 motion-safe:data-[state=closed]:zoom-out-94'

/**
 * The veil behind a dialog: fades in over `--dur-3` and out at 0.7×. While it fades out the page
 * can already be used; Radix sets `pointer-events` on the element, hence the `!`.
 */
export const VEIL_MOTION =
  'animate-in fade-in-0 animation-duration-(--dur-3) data-[state=closed]:pointer-events-none! data-[state=closed]:outline-none data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:animation-duration-[calc(var(--dur-3)*0.7)]'

/** A dialog: like its veil, and it rises a little on the way in and sinks on the way out. */
export const DIALOG_MOTION = `${VEIL_MOTION} motion-safe:zoom-in-98 motion-safe:slide-in-from-bottom-[10px] motion-safe:data-[state=closed]:zoom-out-98 motion-safe:data-[state=closed]:slide-out-to-bottom-[10px]`

/** A `--dur-*` token in ms, for timers and the Web Animations API, which take numbers. */
export function duration(token: '--dur-3', fallback = 320): number {
  return cssTime(getComputedStyle(document.documentElement).getPropertyValue(token), fallback)
}

/** The `--ease-out` token, for the Web Animations API. */
export function easeOut(): string {
  const token = getComputedStyle(document.documentElement).getPropertyValue('--ease-out').trim()
  return token || 'cubic-bezier(0.2, 0.8, 0.2, 1)'
}

/**
 * Whether what `open` shows is on its way in or out, for `--dur-3` after it changed: closed and no
 * longer moving, it can be taken out of the page. `instant`: this change goes without motion.
 */
export function useMoving(open: boolean, instant = false): boolean {
  const reduced = useReducedMotion()
  const [was, setWas] = useState(open)
  const [moving, setMoving] = useState(false)
  if (open !== was) {
    setWas(open)
    setMoving(!instant && !reduced)
  }
  useEffect(() => {
    if (!moving) return
    const timer = window.setTimeout(() => setMoving(false), duration('--dur-3'))
    return () => window.clearTimeout(timer)
  }, [moving, open])
  return moving
}

const gliding = new WeakMap<HTMLElement, Animation>()

/**
 * Apply `change` (a state update the user asked for) and let the list `el` glide to its new
 * height, for one list that shows more or fewer of its items.
 */
export function glideHeight(el: HTMLElement | null, change: () => void) {
  if (typeof el?.animate !== 'function' || prefersReducedMotion()) return change()
  // Toggled again on the way: from where it is now.
  const from = el.offsetHeight
  flushSync(change)
  glideFrom(el, from)
}

/**
 * The same for a place whose content follows later (it loads, "Show all" arrives): when `state`
 * changes, it glides from the height it had. A height that changes by itself is left alone.
 */
export function useGlide(ref: RefObject<HTMLElement | null>, state: unknown) {
  const height = useRef<number | null>(null)
  useEffect(() => {
    const el = ref.current
    if (!el) return
    // Also on the way, so a change meanwhile starts from where it is.
    const observer = new ResizeObserver(() => {
      height.current = el.offsetHeight
    })
    observer.observe(el)
    return () => observer.disconnect()
  }, [ref])
  useLayoutEffect(() => {
    const el = ref.current
    if (height.current === null || typeof el?.animate !== 'function') return
    if (!prefersReducedMotion()) glideFrom(el, height.current)
  }, [ref, state])
}

function glideFrom(el: HTMLElement, from: number) {
  gliding.get(el)?.cancel()
  const to = el.offsetHeight
  if (from === to) return
  // `overflow: clip` leaves the sides alone: the rows' hover surface is wider than the list.
  const height = (px: number) => ({ height: `${px}px`, overflowY: 'clip' })
  const timing = { duration: duration('--dur-3'), easing: easeOut() }
  gliding.set(el, el.animate([height(from), height(to)], timing))
}

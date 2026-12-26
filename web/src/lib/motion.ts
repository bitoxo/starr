import { useSyncExternalStore } from 'react'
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

/** A `--dur-*` token in ms, for timers and the Web Animations API, which take numbers. */
export function duration(token: '--dur-3', fallback = 320): number {
  return cssTime(getComputedStyle(document.documentElement).getPropertyValue(token), fallback)
}

/** The `--ease-out` token, for the Web Animations API. */
export function easeOut(): string {
  const token = getComputedStyle(document.documentElement).getPropertyValue('--ease-out').trim()
  return token || 'cubic-bezier(0.2, 0.8, 0.2, 1)'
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
  gliding.get(el)?.cancel()
  flushSync(change)
  const to = el.offsetHeight
  if (from === to) return
  // `overflow: clip` leaves the sides alone: the rows' hover surface is wider than the list.
  const height = (px: number) => ({ height: `${px}px`, overflowY: 'clip' })
  const timing = { duration: duration('--dur-3'), easing: easeOut() }
  gliding.set(el, el.animate([height(from), height(to)], timing))
}

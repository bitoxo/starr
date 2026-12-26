import { useSyncExternalStore } from 'react'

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

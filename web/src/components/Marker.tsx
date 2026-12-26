import { useLayoutEffect, useRef } from 'react'

import { duration, easeOut, prefersReducedMotion } from '@/lib/motion'
import { cn } from '@/lib/utils'

type Box = { x: number; y: number; width: number; height: number }

/** Where a row's marker was when it left its item, kept only until the end of that change. */
const left = new WeakMap<Element, { marker: Element; box: Box }>()

/** The marker's place in its row (also halfway through a glide), however far that is scrolled. */
function boxIn(row: Element, marker: Element): Box {
  const outer = row.getBoundingClientRect()
  const { left: x, top: y, width, height } = marker.getBoundingClientRect()
  return { x: x - outer.left + row.scrollLeft, y: y - outer.top + row.scrollTop, width, height }
}

const STEPS = [0, 0.25, 0.5, 0.75, 1]

/** From one box to the other; the corners make up for the scaling, so round ends stay round. */
function glide(from: Box, to: Box, radius: number): Keyframe[] {
  return STEPS.map((at) => {
    const rest = 1 - at
    const x = 1 + (from.width / to.width - 1) * rest
    const y = 1 + (from.height / to.height - 1) * rest
    const move = `translate(${(from.x - to.x) * rest || 0}px, ${(from.y - to.y) * rest || 0}px)`
    return {
      offset: at,
      transform: `${move} scale(${x}, ${y})`,
      borderRadius: `${radius / x}px / ${radius / y}px`,
    }
  })
}

/**
 * What marks the chosen one of several tabs, segments or pills, and glides there from the one
 * before (design README A2). It is rendered inside the chosen item only (`{chosen && <Marker />}`)
 * and simply fills it, so nothing is measured at rest: resizing, wrapping, scrolling, late fonts
 * and another language need no code. The row carries `data-marker-row` and `isolate` (the marker
 * lies behind the labels of all items), each item `relative` and no background when chosen. A row
 * that builds its items anew for another reason needs a `key` for it, or the marker would glide.
 */
export function Marker({
  line = false,
  className,
}: {
  /** A line under the item instead of a surface behind it. */
  line?: boolean
  className?: string
}) {
  const ref = useRef<HTMLSpanElement>(null)
  useLayoutEffect(() => {
    const el = ref.current
    const row = el?.closest('[data-marker-row]')
    if (!el || !row) return
    const last = left.get(row)
    const from = last?.box
    // The same marker again is no change (React's strict mode runs effects twice).
    if (from && last.marker !== el && from.width > 0 && typeof el.animate === 'function') {
      const to = boxIn(row, el)
      if (to.width > 0 && to.height > 0) {
        const half = Math.min(to.width, to.height) / 2
        const own = parseFloat(getComputedStyle(el).borderTopLeftRadius)
        const radius = Math.min(half, Number.isNaN(own) ? half : own)
        el.animate(glide(from, to, radius), { duration: duration('--dur-3'), easing: easeOut() })
      }
    }
    return () => {
      if (prefersReducedMotion()) return
      // React runs this before it takes the item away and before the next marker's effect.
      left.set(row, { marker: el, box: boxIn(row, el) })
      queueMicrotask(() => left.delete(row))
    }
  }, [])
  return (
    <span
      ref={ref}
      aria-hidden
      data-marker
      className={cn(
        // The glide is reckoned from the top left corner.
        'pointer-events-none absolute -z-1 origin-top-left',
        line ? 'inset-x-0 bottom-0 h-0.5 bg-text' : 'inset-0 bg-night-2',
        'rounded-full',
        // Forced colours drop backgrounds: a frame in the system's colour shows the choice.
        'forced-colors:z-0 forced-colors:border-2 forced-colors:border-[Highlight] forced-colors:bg-transparent',
        className,
      )}
    />
  )
}

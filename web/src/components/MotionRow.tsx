import { type ComponentProps, useCallback, useLayoutEffect, useRef } from 'react'

import { duration, easeOut } from '@/lib/motion'
import type { RowMotion } from '@/lib/rows'
import { cn } from '@/lib/utils'

/** Exits run 0.7× as long as entrances (design README A2): the row fades first. */
const EXIT = 0.7

/**
 * A row of `useRows()`: leaving, it fades and its place closes; opening, the reverse. Both take
 * the same time, so what lies between a row's old and its new place hardly moves. Its height is
 * animated because the rows below have to follow; a row out of view only comes or goes.
 */
export function MotionRow({
  as: Tag = 'li',
  motion,
  ref,
  className,
  ...props
}: Omit<ComponentProps<'li'>, 'ref'> & {
  as?: 'li' | 'section'
  motion: RowMotion
  ref?: (el: HTMLElement | null) => void
}) {
  const node = useRef<HTMLElement | null>(null)
  const running = useRef<Animation[]>([])
  const last = useRef<RowMotion>('still')
  const setNode = useCallback(
    (el: HTMLElement | null) => {
      node.current = el
      ref?.(el)
    },
    [ref],
  )
  useLayoutEffect(() => {
    const el = node.current
    // Once per change, also in React's strict mode, which runs effects twice.
    if (!el || last.current === motion) return
    last.current = motion
    if (motion === 'still') {
      for (const animation of running.current) animation.cancel()
      running.current = []
    } else if (running.current.length > 0) {
      // Taken back on the way: the same way back.
      for (const animation of running.current) animation.reverse()
    } else {
      running.current = slide(el, motion)
    }
  }, [motion])
  const leaving = motion === 'leaving'
  return (
    <Tag
      ref={setNode}
      inert={leaving || undefined}
      aria-hidden={leaving || undefined}
      className={cn(className, motion !== 'still' && 'overflow-y-clip')}
      {...props}
    />
  )
}

function slide(el: HTMLElement, motion: 'opening' | 'leaving'): Animation[] {
  // Not in jsdom.
  if (typeof el.animate !== 'function') return []
  const { top, bottom, height } = el.getBoundingClientRect()
  if (bottom <= 0 || top >= window.innerHeight) return []
  const css = getComputedStyle(el)
  const open = {
    height: `${height}px`,
    paddingTop: css.paddingTop,
    paddingBottom: css.paddingBottom,
    marginTop: css.marginTop,
    marginBottom: css.marginBottom,
  }
  const closed = {
    height: '0px',
    paddingTop: '0px',
    paddingBottom: '0px',
    marginTop: '0px',
    marginBottom: `${-spaceAround(el)}px`,
  }
  const leaving = motion === 'leaving'
  const time = duration('--dur-3')
  // `both`: closed until the row is gone. Turning still cancels it.
  const options = { duration: time, easing: easeOut(), fill: 'both' } as const
  return [
    el.animate(leaving ? [open, closed] : [closed, open], options),
    el.animate(
      { opacity: leaving ? [1, 0] : [0, 1] },
      { ...options, duration: leaving ? time * EXIT : time },
    ),
  ]
}

/**
 * What goes with a row besides its height: its own lines (browsers never draw one thinner than a
 * pixel, so they cannot shrink with it), the list's gap, and the line above it if it is the last.
 */
function spaceAround(el: HTMLElement): number {
  const px = (value: string) => Number.parseFloat(value) || 0
  const gap = el.parentElement ? px(getComputedStyle(el.parentElement).rowGap) : 0
  const above = el.nextElementSibling ? null : el.previousElementSibling
  const { borderTopWidth, borderBottomWidth } = getComputedStyle(el)
  const lines = px(borderTopWidth) + px(borderBottomWidth)
  // Dividers between rows only: without this last one the row above has none.
  const divider = above && lines === 0 ? px(getComputedStyle(above).borderBottomWidth) : 0
  return gap + lines + divider
}

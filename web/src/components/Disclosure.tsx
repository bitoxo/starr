import { type ReactNode, useEffect, useState } from 'react'

import { duration, useReducedMotion } from '@/lib/motion'
import { cn } from '@/lib/utils'

/*
 * What opens under a control (design README A2): its height follows, so what lies below moves
 * instead of jumping. Two forms: `Disclosure` for a button of its own with `aria-expanded`, and
 * `Details`, the native element, which the browser's search in the page can open. The space to
 * what is above belongs inside (padding), or it would come and go in one step.
 */

/**
 * The content is only in the page while open, or while it closes, then inert. `instant`: without
 * motion, when something else opens it (a jump link needs the full height at once). Open from the
 * start it is just there.
 */
export function Disclosure({
  open,
  instant = false,
  children,
}: {
  open: boolean
  instant?: boolean
  children: ReactNode
}) {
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
  if (!open && !moving) return null
  return (
    <div
      className="disclosure"
      data-open={open || undefined}
      data-moving={moving || undefined}
      inert={!open || undefined}
      aria-hidden={!open || undefined}
    >
      <div>{children}</div>
    </div>
  )
}

/** The native disclosure. Where the browser cannot animate it, it opens in one step. */
export function Details({
  summary,
  className,
  summaryClassName,
  children,
}: {
  summary: ReactNode
  className?: string
  summaryClassName?: string
  children: ReactNode
}) {
  return (
    <details className={cn('details-motion', className)}>
      <summary className={cn('cursor-pointer rounded-control transition-colors', summaryClassName)}>
        {summary}
      </summary>
      <div>{children}</div>
    </details>
  )
}

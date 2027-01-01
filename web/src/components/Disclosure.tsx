import { type ReactNode, useRef } from 'react'

import { useGlide, useMoving } from '@/lib/motion'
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
  const moving = useMoving(open, instant)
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

/**
 * A place whose content becomes another because the user asked (it loaded, "Show all" arrived): it
 * glides once to its new height when `state` changes.
 */
export function Glide({
  state,
  className,
  children,
}: {
  state: unknown
  className?: string
  children: ReactNode
}) {
  const place = useRef<HTMLDivElement>(null)
  useGlide(place, state)
  return (
    <div ref={place} className={className}>
      {children}
    </div>
  )
}

/**
 * The native disclosure. Where the browser cannot animate it, it opens in one step. `open`: from
 * the start; whoever folds it up is not overruled, and `onToggle` tells of it.
 */
export function Details({
  label,
  open,
  onToggle,
  summary,
  className,
  summaryClassName,
  children,
}: {
  label?: string
  open?: boolean
  onToggle?: (open: boolean) => void
  summary: ReactNode
  className?: string
  summaryClassName?: string
  children: ReactNode
}) {
  return (
    <details
      aria-label={label}
      open={open}
      onToggle={onToggle && ((e) => onToggle(e.currentTarget.open))}
      className={cn('details-motion', className)}
    >
      <summary className={cn('cursor-pointer rounded-control transition-colors', summaryClassName)}>
        {summary}
      </summary>
      <div>{children}</div>
    </details>
  )
}

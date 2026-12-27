import type { ReactNode } from 'react'

import { cn } from '@/lib/utils'

const ICON =
  'col-start-1 row-start-1 transition-[opacity,scale] motion-reduce:transition-opacity [&_svg]:size-4'
const GONE = 'opacity-0 motion-safe:scale-50'

/** Two icons on one spot: `to` fades in over `from` while `swapped`. Nothing around them moves. */
export function IconSwap({
  swapped,
  from,
  to,
}: {
  swapped: boolean
  from: ReactNode
  to: ReactNode
}) {
  return (
    <span
      aria-hidden
      data-slot="icon-swap"
      data-swapped={swapped || undefined}
      className="grid size-4 shrink-0"
    >
      <span className={cn(ICON, swapped && GONE)}>{from}</span>
      <span className={cn(ICON, !swapped && GONE)}>{to}</span>
    </span>
  )
}

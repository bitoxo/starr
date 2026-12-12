import { ChevronDownIcon } from 'lucide-react'
import type { ComponentProps } from 'react'

import { cn } from '@/lib/utils'

/**
 * A native `<select>` styled to the tokens, with Starr's own chevron instead of the browser's
 * (which sits flush against the right edge and differs per engine). The text starts 12 px in like
 * an `Input`, the chevron sits 12 px from the right edge, vertically centred, and the text stops
 * before it. 44 px high below 1024 px like every touch target. `className` styles the select
 * (pill variants pass their height, radius and ground).
 */
export function NativeSelect({ className, ...props }: ComponentProps<'select'>) {
  return (
    <span className="relative inline-grid min-w-0">
      <select
        data-slot="select"
        className={cn(
          'peer h-10 w-full min-w-0 cursor-pointer appearance-none rounded-control border border-line bg-night-0 pr-9 pl-3 text-base text-text transition-colors outline-hidden max-lg:h-11',
          'hover:border-text-3 focus-visible:border-polaris focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-0 focus-visible:outline-polaris/40',
          'disabled:cursor-not-allowed disabled:opacity-60',
          className,
        )}
        {...props}
      />
      <ChevronDownIcon
        aria-hidden
        strokeWidth={1.75}
        className="pointer-events-none absolute top-1/2 right-3 size-4 -translate-y-1/2 text-text-2 peer-disabled:opacity-60"
      />
    </span>
  )
}

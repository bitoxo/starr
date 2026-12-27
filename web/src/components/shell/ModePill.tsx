import type { ComponentProps } from 'react'

import { cn } from '@/lib/utils'

/**
 * Below 1024 px: a small pill under the phone's header (or in its line, where there is room) that
 * says which mode Starr is in, for as long as it is, with the way out. Solid, not glass: it has to
 * be read, and the header has the glass.
 */
export function ModePill({ className, ...props }: ComponentProps<'section'>) {
  return (
    <section
      className={cn(
        'flex h-9 max-w-full items-center gap-2 rounded-full border border-line bg-night-2 pr-1 pl-3 text-sm whitespace-nowrap text-text-2 max-[22rem]:gap-0.5 max-[22rem]:pl-2.5 max-[22rem]:text-[0.8125rem] shadow-[0_8px_24px_rgb(0_0_0/0.4)] lg:hidden',
        className,
      )}
      {...props}
    />
  )
}

/** The way out: 44 px high to the finger, in a pill of 36. */
export const PILL_ACTION =
  'relative max-lg:h-7 px-2.5 text-text after:absolute after:-inset-y-2 after:inset-x-0'

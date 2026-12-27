import { LoaderCircleIcon } from 'lucide-react'
import type { ReactNode } from 'react'

import { useOutOfSight } from '@/lib/beads'
import { cn } from '@/lib/utils'
import { useWorking } from '@/lib/working'

/** Work is under way. Turns only with motion allowed, and pauses where nobody sees it. */
export function Spinner({ className }: { className?: string }) {
  const [ref, away] = useOutOfSight<SVGSVGElement>(true)
  return (
    <LoaderCircleIcon
      ref={ref}
      aria-hidden
      data-spinner
      data-away={away || undefined}
      className={cn(
        'size-4 shrink-0 motion-safe:animate-spin data-away:[animation-play-state:paused]',
        className,
      )}
    />
  )
}

/** One calm line for something that goes on in the background, wherever Starr is on it. */
export function UnderWay({ children, className }: { children: ReactNode; className?: string }) {
  const working = useWorking(true) !== 'rest'
  return (
    <span className={cn('inline-flex items-center gap-2', className)}>
      <span className={cn('transition-opacity duration-(--dur-1)', !working && 'opacity-0')}>
        <Spinner className="text-info" />
      </span>
      <span className="min-w-0">{children}</span>
    </span>
  )
}

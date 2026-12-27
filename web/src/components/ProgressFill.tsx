import { useFell } from '@/lib/progress'
import { cn } from '@/lib/utils'

/**
 * The filled part of a progress bar, inside a track with `overflow-hidden`: glides to a higher
 * value (`--dur-4`), and is there at once on first paint, at a lower value and with reduced motion.
 * Name, value and text belong to the track and what stands beside it.
 */
export function ProgressFill({ value, className }: { value: number; className?: string }) {
  const fraction = Math.min(1, Math.max(0, value))
  const fell = useFell(fraction)
  return (
    <span
      className={cn(
        'block h-full w-full rounded-full bg-info',
        !fell &&
          'motion-safe:transition-transform motion-safe:duration-(--dur-4) motion-safe:ease-in-out',
        className,
      )}
      style={{ transform: `translateX(${Math.round(fraction * 1000) / 10 - 100}%)` }}
    />
  )
}

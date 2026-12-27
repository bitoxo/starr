import { Switch as SwitchPrimitive } from 'radix-ui'
import type { ComponentProps } from 'react'

import { Spinner } from '@/components/Spinner'
import { cn } from '@/lib/utils'
import { useWorking } from '@/lib/working'

// Neutral when off, starlight when on: Polaris stays reserved for the primary action.
// `busy`: its change is on the way. It takes no second one but stays focusable, unlike `disabled`.
// `blocked`: another switch of the list is `busy`; no turn meanwhile, but no change to see.
export function Switch({
  className,
  busy = false,
  blocked = false,
  disabled = false,
  onClick,
  ...props
}: ComponentProps<typeof SwitchPrimitive.Root> & { busy?: boolean; blocked?: boolean }) {
  const working = useWorking(busy) !== 'rest'
  return (
    <SwitchPrimitive.Root
      data-slot="switch"
      className={cn(
        // The hit area reaches 44 px on touch layouts; the track stays small (Starr's touch rule).
        'group/switch peer relative inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-full border border-line bg-night-0 transition-colors duration-(--dur-2) max-lg:after:absolute max-lg:after:-inset-x-1 max-lg:after:-inset-y-3',
        'data-[state=checked]:border-text-2 data-[state=checked]:bg-text-2',
        'disabled:cursor-not-allowed disabled:opacity-50',
        className,
      )}
      {...props}
      // Its own change on the way never takes the focus from it.
      disabled={disabled && !busy}
      aria-disabled={busy || blocked || props['aria-disabled'] || undefined}
      aria-busy={busy || undefined}
      onClick={(event) => (busy || blocked ? event.preventDefault() : onClick?.(event))}
    >
      <SwitchPrimitive.Thumb
        className={cn(
          'pointer-events-none relative block size-3.5 translate-x-0.5 rounded-full bg-text-3 transition-[translate,background-color] duration-(--dur-2) motion-reduce:transition-none',
          'data-[state=checked]:translate-x-4.5 data-[state=checked]:bg-night-0',
          // Pressed, the thumb stretches toward the other side.
          'before:absolute before:inset-0 before:origin-left before:rounded-full before:bg-inherit before:transition-[scale] data-[state=checked]:before:origin-right motion-safe:group-[:active:not(:disabled)]/switch:before:scale-x-128',
        )}
      >
        {working && (
          <span className="absolute inset-0 grid place-items-center text-night-0 group-data-[state=checked]/switch:text-text">
            <Spinner className="size-3" />
          </span>
        )}
      </SwitchPrimitive.Thumb>
    </SwitchPrimitive.Root>
  )
}

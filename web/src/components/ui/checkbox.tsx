import { CheckIcon, MinusIcon } from 'lucide-react'
import { Checkbox as CheckboxPrimitive } from 'radix-ui'
import type { ComponentProps } from 'react'

import { cn } from '@/lib/utils'

const MARK =
  'col-start-1 row-start-1 size-3 opacity-0 transition-[opacity,scale] duration-(--dur-2) motion-safe:scale-40 motion-reduce:transition-opacity'

// Neutral like the switch: checked is starlight, Polaris stays for the primary action.
export function Checkbox({ className, ...props }: ComponentProps<typeof CheckboxPrimitive.Root>) {
  return (
    <CheckboxPrimitive.Root
      data-slot="checkbox"
      className={cn(
        'peer relative grid size-4 shrink-0 cursor-pointer place-items-center rounded-[4px] border border-text-3 bg-night-0 transition-colors max-lg:after:absolute max-lg:after:-inset-3.5',
        'hover:border-text-2 data-[state=checked]:border-text-2 data-[state=checked]:bg-text-2 data-[state=indeterminate]:border-text-2 data-[state=indeterminate]:bg-text-2',
        'disabled:cursor-not-allowed disabled:opacity-50',
        className,
      )}
      {...props}
    >
      {/* Always there, so the tick fades in and out; it does not play when a list appears. */}
      <CheckboxPrimitive.Indicator
        forceMount
        data-slot="checkbox-indicator"
        className="group/tick grid place-items-center text-night-0"
      >
        <CheckIcon
          aria-hidden
          className={cn(
            MARK,
            'group-data-[state=checked]/tick:scale-100 group-data-[state=checked]/tick:opacity-100',
          )}
          strokeWidth={3}
        />
        <MinusIcon
          aria-hidden
          className={cn(
            MARK,
            'group-data-[state=indeterminate]/tick:scale-100 group-data-[state=indeterminate]/tick:opacity-100',
          )}
          strokeWidth={3}
        />
      </CheckboxPrimitive.Indicator>
    </CheckboxPrimitive.Root>
  )
}

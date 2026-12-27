import { Popover as PopoverPrimitive } from 'radix-ui'
import type { ComponentProps } from 'react'

import { LAYER_MOTION } from '@/lib/motion'
import { useEdgePadding } from '@/lib/safeArea'
import { cn } from '@/lib/utils'

export function Popover(props: ComponentProps<typeof PopoverPrimitive.Root>) {
  return <PopoverPrimitive.Root data-slot="popover" {...props} />
}

export function PopoverTrigger(props: ComponentProps<typeof PopoverPrimitive.Trigger>) {
  return <PopoverPrimitive.Trigger data-slot="popover-trigger" {...props} />
}

export function PopoverContent({
  className,
  sideOffset = 8,
  align = 'end',
  collisionPadding = 16,
  ...props
}: ComponentProps<typeof PopoverPrimitive.Content> & { collisionPadding?: number }) {
  return (
    <PopoverPrimitive.Portal>
      <PopoverPrimitive.Content
        data-slot="popover-content"
        sideOffset={sideOffset}
        align={align}
        collisionPadding={useEdgePadding(collisionPadding)}
        className={cn(
          'z-50 rounded-panel border border-line bg-night-2 text-text outline-hidden',
          LAYER_MOTION,
          'origin-(--radix-popover-content-transform-origin)',
          className,
        )}
        {...props}
      />
    </PopoverPrimitive.Portal>
  )
}

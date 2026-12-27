import { Tooltip as TooltipPrimitive } from 'radix-ui'
import type { ComponentProps } from 'react'

import { LAYER_MOTION } from '@/lib/motion'
import { useEdgePadding } from '@/lib/safeArea'
import { cn } from '@/lib/utils'

export function TooltipProvider({
  delayDuration = 200,
  ...props
}: ComponentProps<typeof TooltipPrimitive.Provider>) {
  return <TooltipPrimitive.Provider delayDuration={delayDuration} {...props} />
}

export function Tooltip(props: ComponentProps<typeof TooltipPrimitive.Root>) {
  return <TooltipPrimitive.Root data-slot="tooltip" {...props} />
}

export function TooltipTrigger(props: ComponentProps<typeof TooltipPrimitive.Trigger>) {
  return <TooltipPrimitive.Trigger data-slot="tooltip-trigger" {...props} />
}

export function TooltipContent({
  className,
  sideOffset = 6,
  collisionPadding = 0,
  ...props
}: ComponentProps<typeof TooltipPrimitive.Content> & { collisionPadding?: number }) {
  return (
    <TooltipPrimitive.Portal>
      <TooltipPrimitive.Content
        data-slot="tooltip-content"
        sideOffset={sideOffset}
        collisionPadding={useEdgePadding(collisionPadding)}
        className={cn(
          'z-50 rounded-control border border-line bg-night-2 px-2.5 py-1.5 text-sm text-text',
          LAYER_MOTION,
          'origin-(--radix-tooltip-content-transform-origin)',
          className,
        )}
        {...props}
      />
    </TooltipPrimitive.Portal>
  )
}

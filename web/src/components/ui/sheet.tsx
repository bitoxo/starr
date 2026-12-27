import { XIcon } from 'lucide-react'
import { Dialog as SheetPrimitive } from 'radix-ui'
import { type ComponentProps, useCallback, useContext, useRef } from 'react'
import { useTranslation } from 'react-i18next'

import { HeldContent } from '@/components/ui/held-content'
import { LayerContext, NO_ANSWER_WHILE_CLOSING, useOpening } from '@/lib/closing'
import { VEIL_MOTION } from '@/lib/motion'
import { useReturnFocus } from '@/lib/returnFocus'
import { swipeDown } from '@/lib/swipeDown'
import { cn } from '@/lib/utils'

// A drawer from the side, or a sheet from below, built on the dialog primitive.
export function Sheet(props: ComponentProps<typeof SheetPrimitive.Root>) {
  const open = props.open ?? true
  const opening = useOpening(open)
  return (
    <LayerContext.Provider value={{ open, opening }}>
      <SheetPrimitive.Root data-slot="sheet" {...props} />
    </LayerContext.Provider>
  )
}

export function SheetTrigger(props: ComponentProps<typeof SheetPrimitive.Trigger>) {
  return <SheetPrimitive.Trigger data-slot="sheet-trigger" {...props} />
}

const SIDE = {
  left: 'inset-y-0 left-0 h-full w-72 max-w-[85vw] border-r motion-safe:slide-in-from-left motion-safe:data-[state=closed]:slide-out-to-left',
  right:
    'inset-y-0 right-0 h-full w-72 max-w-[85vw] border-l pr-(--safe-right) motion-safe:slide-in-from-right motion-safe:data-[state=closed]:slide-out-to-right',
  // Follows a finger that pulls it down (`swipeDown`), and glides back when that lets go.
  bottom:
    'inset-x-0 bottom-0 mx-auto max-h-[calc(100dvh-var(--safe-top)-(--spacing(6)))] w-full max-w-[min(42rem,var(--safe-width))] rounded-t-panel border-t sm:border-x motion-safe:slide-in-from-bottom motion-safe:data-[state=closed]:slide-out-to-bottom motion-safe:not-data-dragging:transition-[translate] motion-safe:duration-(--dur-3)',
}

/** `bottom` scrolls in what is inside it, not as a whole, and closes by a swipe down as well. */
export function SheetContent({
  className,
  children,
  side = 'left',
  onOpenAutoFocus,
  onCloseAutoFocus,
  ...props
}: ComponentProps<typeof SheetPrimitive.Content> & { side?: keyof typeof SIDE }) {
  const { t } = useTranslation()
  // Focus back to the opener on close.
  const focus = useReturnFocus()
  const { open, opening } = useContext(LayerContext)
  const bottom = side === 'bottom'
  const close = useRef<HTMLButtonElement>(null)
  const swipe = useCallback(
    (sheet: HTMLDivElement | null) =>
      sheet && bottom ? swipeDown(sheet, () => close.current?.click()) : undefined,
    [bottom],
  )
  return (
    <SheetPrimitive.Portal key={opening}>
      <SheetPrimitive.Overlay
        data-slot="sheet-overlay"
        className={cn('fixed inset-0 z-50 bg-night-0/80', VEIL_MOTION)}
      />
      <SheetPrimitive.Content
        ref={swipe}
        data-slot="sheet-content"
        className={cn(
          'fixed z-50 flex flex-col border-line bg-night-1',
          // The upper edge is a border: what scrolls in a sheet ends there, not below the clock.
          !bottom && 'border-t-(length:--safe-top) border-t-transparent pb-(--safe-bottom)',
          // Slides; under reduced motion it fades like its veil.
          VEIL_MOTION,
          'motion-safe:fade-in-100 motion-safe:data-[state=closed]:fade-out-100',
          SIDE[side],
          className,
        )}
        {...props}
        {...NO_ANSWER_WHILE_CLOSING}
        onOpenAutoFocus={(event) => {
          focus.capture()
          onOpenAutoFocus?.(event)
        }}
        onCloseAutoFocus={(event) => {
          onCloseAutoFocus?.(event)
          if (!event.defaultPrevented) focus.onCloseAutoFocus(event)
        }}
      >
        <HeldContent open={open}>{children}</HeldContent>
        <SheetPrimitive.Close
          ref={close}
          className="absolute top-4 right-safe-3 cursor-pointer rounded-full p-2 text-text-3 transition-colors after:absolute after:-inset-1.5 hover:bg-night-2 hover:text-text [&_svg]:size-4"
        >
          <XIcon aria-hidden />
          <span className="sr-only">{t('actions.close')}</span>
        </SheetPrimitive.Close>
      </SheetPrimitive.Content>
    </SheetPrimitive.Portal>
  )
}

export function SheetTitle({ className, ...props }: ComponentProps<typeof SheetPrimitive.Title>) {
  return <SheetPrimitive.Title data-slot="sheet-title" className={cn(className)} {...props} />
}

export function SheetDescription({
  className,
  ...props
}: ComponentProps<typeof SheetPrimitive.Description>) {
  return (
    <SheetPrimitive.Description
      data-slot="sheet-description"
      className={cn(className)}
      {...props}
    />
  )
}

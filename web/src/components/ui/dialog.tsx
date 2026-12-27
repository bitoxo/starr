import { XIcon } from 'lucide-react'
import { Dialog as DialogPrimitive } from 'radix-ui'
import { type ComponentProps, useContext } from 'react'
import { useTranslation } from 'react-i18next'

import { HeldContent } from '@/components/ui/held-content'
import { LayerContext, NO_ANSWER_WHILE_CLOSING, useOpening } from '@/lib/closing'
import { DIALOG_MOTION, VEIL_MOTION } from '@/lib/motion'
import { useReturnFocus } from '@/lib/returnFocus'
import { cn } from '@/lib/utils'

export function Dialog(props: ComponentProps<typeof DialogPrimitive.Root>) {
  const open = props.open ?? true
  const opening = useOpening(open)
  return (
    <LayerContext.Provider value={{ open, opening }}>
      <DialogPrimitive.Root data-slot="dialog" {...props} />
    </LayerContext.Provider>
  )
}

export function DialogTrigger(props: ComponentProps<typeof DialogPrimitive.Trigger>) {
  return <DialogPrimitive.Trigger data-slot="dialog-trigger" {...props} />
}

export function DialogClose(props: ComponentProps<typeof DialogPrimitive.Close>) {
  return <DialogPrimitive.Close data-slot="dialog-close" {...props} />
}

export function DialogOverlay({
  className,
  ...props
}: ComponentProps<typeof DialogPrimitive.Overlay>) {
  return (
    <DialogPrimitive.Overlay
      data-slot="dialog-overlay"
      className={cn('fixed inset-0 z-50 bg-night-0/80', VEIL_MOTION, className)}
      {...props}
    />
  )
}

/**
 * A modal dialog. Focus goes back to whatever opened it, or to the page heading if that is gone;
 * Esc closes it (only the top layer).
 *
 * Always bounded by the screen's free area (24 px margin top and bottom): header and footer stay
 * in place and `DialogBody` scrolls; a form wrapping all three passes the bounds through. Content
 * without a `DialogBody` scrolls as a whole, so nothing is ever out of reach.
 *
 * On closing it stays for its animation, with the content it had (see `lib/closing.ts`).
 */
export function DialogContent({
  className,
  children,
  onOpenAutoFocus,
  onCloseAutoFocus,
  ...props
}: ComponentProps<typeof DialogPrimitive.Content>) {
  const { t } = useTranslation()
  const focus = useReturnFocus()
  const { open, opening } = useContext(LayerContext)
  return (
    <DialogPrimitive.Portal key={opening}>
      <DialogOverlay />
      <DialogPrimitive.Content
        data-slot="dialog-content"
        className={cn(
          'fixed top-(--safe-middle-y) left-(--safe-middle-x) z-50 flex max-h-[calc(var(--safe-height)-48px)] w-[calc(var(--safe-width)-2rem)] max-w-md -translate-x-1/2 -translate-y-1/2 flex-col gap-5 overflow-y-auto rounded-panel border border-line bg-night-2 p-6',
          // It touches no edge, so nothing in it has to keep clear of one.
          '*:safe-none',
          '[&>form]:flex [&>form]:min-h-0 [&>form]:flex-col',
          DIALOG_MOTION,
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
        <DialogPrimitive.Close className="absolute top-safe-4 right-safe-4 cursor-pointer rounded-full p-1.5 text-text-3 transition-colors after:absolute after:-inset-2 hover:bg-night-1 hover:text-text [&_svg]:size-4">
          <XIcon aria-hidden />
          <span className="sr-only">{t('actions.close')}</span>
        </DialogPrimitive.Close>
      </DialogPrimitive.Content>
    </DialogPrimitive.Portal>
  )
}

export function DialogHeader({ className, ...props }: ComponentProps<'div'>) {
  return (
    <div
      data-slot="dialog-header"
      className={cn('flex shrink-0 flex-col gap-1.5 pr-8', className)}
      {...props}
    />
  )
}

/** The part of a dialog between header and footer; it scrolls when the dialog is too tall. */
export function DialogBody({ className, ...props }: ComponentProps<'div'>) {
  return (
    <div
      data-slot="dialog-body"
      // Bleeds to the dialog's edges so focus rings, the scrollbar and the 44 px hit areas of
      // checkboxes below 1024 px are neither clipped nor make the body scroll for nothing.
      className={cn(
        '-mx-6 -mt-1 -mb-3.5 flex min-h-0 flex-col gap-5 overflow-y-auto px-6 pt-1 pb-3.5',
        className,
      )}
      {...props}
    />
  )
}

export function DialogFooter({ className, ...props }: ComponentProps<'div'>) {
  return (
    <div
      data-slot="dialog-footer"
      className={cn('flex shrink-0 flex-col-reverse gap-2 sm:flex-row sm:justify-end', className)}
      {...props}
    />
  )
}

export function DialogTitle({ className, ...props }: ComponentProps<typeof DialogPrimitive.Title>) {
  return (
    <DialogPrimitive.Title
      data-slot="dialog-title"
      className={cn('type-display text-xl font-bold', className)}
      {...props}
    />
  )
}

export function DialogDescription({
  className,
  ...props
}: ComponentProps<typeof DialogPrimitive.Description>) {
  return (
    <DialogPrimitive.Description
      data-slot="dialog-description"
      className={cn('text-base text-text-2', className)}
      {...props}
    />
  )
}

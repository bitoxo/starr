import { type RefObject, useEffect } from 'react'

/**
 * For a large dialog: the whole screen on touch layouts, so the buttons are always at the bottom
 * edge. Then it has to keep clear of the screen's edges itself.
 */
export const FULL_ON_TOUCH = [
  'max-lg:top-0 max-lg:left-0 max-lg:h-dvh max-lg:max-h-none max-lg:w-full max-lg:max-w-none max-lg:translate-x-0 max-lg:translate-y-0 max-lg:rounded-none max-lg:border-0',
  'max-lg:gutter-6 max-lg:px-gutter max-lg:pt-safe-6 max-lg:pb-[max(--spacing(6),var(--safe-bottom))] max-lg:*:safe-inherit',
]

/**
 * A notice that appears inside a scrolled dialog body (e.g. a submit error at its top) is
 * brought into view, so sighted users see the reaction too.
 */
export function useScrollIntoDialogView(ref: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const el = ref.current
    if (el?.closest('[data-slot="dialog-body"]')) el.scrollIntoView?.({ block: 'nearest' })
  }, [ref])
}

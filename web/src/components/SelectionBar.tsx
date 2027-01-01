import { XIcon } from 'lucide-react'
import { type ReactNode, useEffect, useLayoutEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
import { useTranslation } from 'react-i18next'

import { useMenuPlace } from '@/components/shell/menuPlace'
import { DESKTOP, useMediaQuery } from '@/components/shell/useSidebar'
import { Button } from '@/components/ui/button'
import { HeldContent } from '@/components/ui/held-content'
import { announce } from '@/lib/announce'
import { formatNumber } from '@/lib/format'
import { useMoving } from '@/lib/motion'
import { useReturnFocus } from '@/lib/returnFocus'
import { toastsAbove } from '@/lib/toastsAbove'
import { cn } from '@/lib/utils'

/*
 * What to do with several chosen rows or tiles. From 1024 px a bar that sticks above the list;
 * below, it takes the place of the menu, in its shape (design README, "Selection bar").
 */

interface Selection {
  /** Something is chosen. */
  open: boolean
  /** "3 selected". */
  label: string
  count: number
  /** How many can be chosen at most, where there is a limit. */
  max?: number
  clearLabel: string
  onClear: () => void
  /** The actions: `Button`s and `ActionButton`s. */
  children: ReactNode
  /** An error or a remark, on a line of its own. */
  note?: ReactNode
}

/** The bar above a list of an admin page. Render it always; it shows while `open`. */
export function SelectionBar({ className, ...selection }: Selection & { className?: string }) {
  const wide = useMediaQuery(DESKTOP)
  if (!wide) return <MenuSelectionBar {...selection} />
  const { open, label, clearLabel, onClear, children, note } = selection
  if (!open) return null
  return (
    <div
      role="region"
      data-selection-bar=""
      aria-label={label}
      className={cn(
        'sticky top-[calc(var(--header-room)+--spacing(2))] z-20 flex flex-wrap items-center gap-3 border border-line bg-night-2 px-4 py-2.5',
        className,
      )}
    >
      <span className="text-sm font-medium text-text" aria-live="polite">
        {label}
      </span>
      <div className="ml-auto flex flex-wrap gap-2">
        {children}
        <Button size="sm" variant="ghost" onClick={onClear}>
          {clearLabel}
        </Button>
      </div>
      {note && <div className="basis-full">{note}</div>}
    </div>
  )
}

/**
 * Below 1024 px: a capsule with the count and the actions, and a round button that ends the
 * selection, where the menu and its search were. It comes and goes by moving, like the menu. More
 * actions than fit scroll sideways. Without a shell around it, it stands where it is rendered.
 */
export function MenuSelectionBar({
  open,
  label,
  count,
  max,
  clearLabel,
  onClear,
  children,
  note,
}: Selection) {
  const { t } = useTranslation()
  const moving = useMoving(open)
  const slot = useMenuPlace(open)
  const bar = useRef<HTMLDivElement>(null)
  const { capture, restore } = useReturnFocus()
  const wasOpen = useRef(false)
  /** The focus is in the bar, or was lost there with a button. */
  const held = useRef(false)
  useLayoutEffect(() => {
    if (open) capture()
    else if (wasOpen.current) {
      // The bar goes with the button just pressed: back to where the selection began.
      if (held.current) restore()
      held.current = false
    }
    wasOpen.current = open
  }, [open, capture, restore])
  useLayoutEffect(() => (open ? toastsAbove(bar.current) : undefined), [open, slot])
  useEffect(() => {
    if (open) announce(label)
  }, [open, label])

  if (!open && !moving) return null
  const content = (
    <div
      ref={bar}
      role="region"
      data-selection-bar=""
      aria-label={label}
      data-away={!open || undefined}
      inert={!open || undefined}
      onFocus={() => {
        held.current = true
      }}
      onBlur={() => {
        held.current = false
      }}
      className="glass-menu selection-menu nav-hold"
    >
      <HeldContent open={open}>
        <div className="selection-note empty:hidden">{note}</div>
        <div className="selection-row">
          <div className="glass selection-capsule">
            <p className="menu-face selection-count">
              <span className="type-data text-base leading-5 font-semibold">
                {formatNumber(count)}
                {max !== undefined && <span className="font-normal">/{formatNumber(max)}</span>}
              </span>{' '}
              <span className="menu-word">{t('table.selectedWord')}</span>
            </p>
            <div className="selection-actions">{children}</div>
          </div>
          <button
            type="button"
            aria-label={clearLabel}
            onClick={onClear}
            className="glass menu-search cursor-pointer"
          >
            <XIcon aria-hidden className="size-5.5 phone-flat:size-5" strokeWidth={1.75} />
          </button>
        </div>
      </HeldContent>
    </div>
  )
  if (slot === undefined) return content
  return slot && createPortal(content, slot)
}

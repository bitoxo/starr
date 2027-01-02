import { EllipsisIcon } from 'lucide-react'
import { type ReactNode, useRef } from 'react'
import { useTranslation } from 'react-i18next'

import { Spinner } from '@/components/Spinner'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { focusTrigger } from '@/lib/returnFocus'

/** What a row's menu offers: something to do, or a page that opens in a new tab. */
export type RowMenuItem = { label: string; icon: ReactNode } & (
  { onSelect: () => void; href?: undefined } | { href: string; onSelect?: undefined }
)

/**
 * A row's menu for everything but its one visible button. An action starts once the menu has closed
 * and its button has the focus again: the row may go with it, or a dialog gives the focus back.
 */
export function RowMenu({
  label,
  items,
  busy = false,
}: {
  /** Names the row ("More for Verity"). */
  label: string
  items: RowMenuItem[]
  /** An action from the menu is under way. */
  busy?: boolean
}) {
  const { t } = useTranslation()
  const trigger = useRef<HTMLButtonElement>(null)
  const chosen = useRef<(() => void) | null>(null)
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          ref={trigger}
          variant="ghost"
          size="icon"
          aria-label={label}
          aria-busy={busy || undefined}
        >
          {busy ? <Spinner /> : <EllipsisIcon aria-hidden />}
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        align="end"
        collisionPadding={16}
        onCloseAutoFocus={(event) => {
          focusTrigger(event, trigger.current)
          chosen.current?.()
          chosen.current = null
        }}
      >
        {items.map((item) =>
          item.href !== undefined ? (
            <DropdownMenuItem key={item.label} asChild className="max-lg:min-h-11">
              <a href={item.href} target="_blank" rel="noopener noreferrer">
                {item.icon}
                <span>
                  {item.label}
                  <span className="sr-only"> {t('notifications.newTab')}</span>
                </span>
              </a>
            </DropdownMenuItem>
          ) : (
            <DropdownMenuItem
              key={item.label}
              disabled={busy}
              className="max-lg:min-h-11"
              onSelect={() => {
                chosen.current = item.onSelect
              }}
            >
              {item.icon}
              {item.label}
            </DropdownMenuItem>
          ),
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

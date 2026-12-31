import { AlertDialog } from 'radix-ui'
import { type ReactNode, useId, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { Effect } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { Button } from '@/components/ui/button'
import { DialogBody } from '@/components/ui/dialog'
import { HeldContent } from '@/components/ui/held-content'
import { Input } from '@/components/ui/input'
import { NO_ANSWER_WHILE_CLOSING, useOpening } from '@/lib/closing'
import { DIALOG_MOTION, VEIL_MOTION } from '@/lib/motion'
import { useReturnFocus } from '@/lib/returnFocus'
import { cn } from '@/lib/utils'

/*
 * Confirming an action with consequences: the title names the action, the body the consequences the
 * server reported (`effects`), Cancel has the focus and the confirming button is a `bad` outline.
 * `tone="primary"` makes it gold instead, for a large request that takes nothing away.
 * Built on Radix AlertDialog: Esc and Cancel close it, focus returns to the opener.
 */

/** One sentence per consequence, in the order the server reported them. */
export function EffectList({
  effects,
  service,
  wishlist = false,
}: {
  effects: Effect[]
  service: string
  /** The source that goes is Starr itself: open requests wait on, no service finishes them. */
  wishlist?: boolean
}) {
  const { t } = useTranslation(['admin', 'common'])
  const category = (c: string) => t(`common:categories.${c}` as 'common:categories.movies')
  return (
    <ul className="flex list-disc flex-col gap-2 pl-5 text-base text-text-2 marker:text-text-3">
      {effects.map((effect) => (
        <li key={effect.kind + ('category' in effect ? effect.category : '')}>
          {effect.kind === 'openRequestsFinish'
            ? t('admin:effects.openRequestsFinish', {
                count: effect.count,
                service,
                context: wishlist ? 'wishlist' : undefined,
              })
            : t(`admin:effects.${effect.kind}`, { category: category(effect.category), service })}
        </li>
      ))}
    </ul>
  )
}

export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  description,
  children,
  confirmLabel,
  confirmPhrase,
  tone = 'bad',
  ready = true,
  pending = false,
  held = false,
  onConfirm,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: string
  description?: string
  children?: ReactNode
  confirmLabel: string
  /**
   * Type to confirm: the name to type (a service or member in use) before the destructive
   * button works.
   */
  confirmPhrase?: string
  /** `primary` when confirming takes nothing away (a large request). */
  tone?: 'bad' | 'primary'
  /** Whether what the children ask for is answered. */
  ready?: boolean
  pending?: boolean
  /** No way out while it runs: closing could not stop it, and what came of it would go unsaid. */
  held?: boolean
  onConfirm: () => void
}) {
  const { t } = useTranslation()
  // Opened from code, not a Radix trigger: remember the opener to give focus back.
  const focus = useReturnFocus()
  const phraseId = useId()
  const [typed, setTyped] = useState('')
  const confirmed = !confirmPhrase || typed.trim() === confirmPhrase
  // A new opening starts empty again, however it was closed. While it closes the name stays.
  const opening = useOpening(open)
  const [typedIn, setTypedIn] = useState(opening)
  if (opening !== typedIn) {
    setTypedIn(opening)
    setTyped('')
  }
  return (
    <AlertDialog.Root open={open} onOpenChange={(next) => !held && onOpenChange(next)}>
      <AlertDialog.Portal key={opening}>
        <AlertDialog.Overlay
          data-slot="confirm-veil"
          className={cn('fixed inset-0 z-50 bg-night-0/80', VEIL_MOTION)}
        />
        <AlertDialog.Content
          {...NO_ANSWER_WHILE_CLOSING}
          onOpenAutoFocus={focus.onOpenAutoFocus}
          onCloseAutoFocus={focus.onCloseAutoFocus}
          className={cn(
            // Bounded like `DialogContent`: title and buttons stay, the middle scrolls.
            'fixed top-(--safe-middle-y) left-(--safe-middle-x) z-50 flex max-h-[calc(var(--safe-height)-48px)] w-[calc(var(--safe-width)-2rem)] max-w-lg -translate-x-1/2 -translate-y-1/2 flex-col gap-5 overflow-y-auto rounded-panel border border-line bg-night-2 p-6',
            DIALOG_MOTION,
          )}
        >
          <HeldContent open={open}>
            <div className="flex shrink-0 flex-col gap-1.5">
              <AlertDialog.Title className="type-display text-xl font-bold text-text">
                {title}
              </AlertDialog.Title>
              {description ? (
                <AlertDialog.Description className="text-base text-text-2">
                  {description}
                </AlertDialog.Description>
              ) : null}
            </div>
            {(children || confirmPhrase) && (
              // Gone while the children render nothing (a quota note without a quota).
              <DialogBody className="empty:hidden">
                {children}
                {confirmPhrase && (
                  <div className="flex flex-col gap-1.5">
                    <label htmlFor={phraseId} className="text-sm font-medium text-text-2">
                      {t('confirm.typeToConfirm', { phrase: confirmPhrase })}
                    </label>
                    <Input
                      id={phraseId}
                      value={typed}
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(e) => setTyped(e.target.value)}
                    />
                  </div>
                )}
              </DialogBody>
            )}
            <div className="flex shrink-0 flex-col-reverse gap-2 sm:flex-row sm:justify-end">
              <AlertDialog.Cancel asChild>
                <Button variant="ghost" className="max-sm:h-11" disabled={held}>
                  {t('actions.cancel')}
                </Button>
              </AlertDialog.Cancel>
              <ActionButton
                variant={tone === 'primary' ? 'primary' : 'secondary'}
                className={cn(
                  'max-sm:h-11',
                  tone === 'bad' && 'border-bad/60 text-bad hover:border-bad',
                )}
                busy={pending}
                disabled={!confirmed || !ready}
                onClick={onConfirm}
              >
                {confirmLabel}
              </ActionButton>
            </div>
          </HeldContent>
        </AlertDialog.Content>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  )
}

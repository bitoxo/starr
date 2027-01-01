import { type ComponentProps, type ReactNode, useEffect, useEffectEvent, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { IconSwap } from '@/components/IconSwap'
import { Spinner } from '@/components/Spinner'
import { Button } from '@/components/ui/button'
import { announce } from '@/lib/announce'
import { ONE_PRESS } from '@/lib/pressGuard'
import { cn } from '@/lib/utils'
import { useWorking } from '@/lib/working'

/** What an action is doing, in a word or two; never which service or title it is about. */
type Doing =
  | 'working'
  | 'saving'
  | 'requesting'
  | 'lookingUp'
  | 'withdrawing'
  | 'signingIn'
  | 'checking'
  | 'scanning'
  | 'sending'
  | 'loading'

const LAYER =
  'col-start-1 row-start-1 inline-flex items-center justify-center transition-opacity duration-(--dur-1)'

/**
 * A button whose action takes a while: from press to result (design README A2). While `busy` it
 * takes no second press but keeps its focus, its name and its width; a spinner stands in for its
 * icon, later also what it is `doing`, which has its room from the start. What comes after is the
 * caller's: a result in its place, or an error message and the button as it was.
 */
export function ActionButton({
  busy,
  blocked = false,
  doing = 'working',
  icon,
  disabled = false,
  className,
  children,
  onClick,
  onFocus,
  onBlur,
  ...props
}: Omit<ComponentProps<typeof Button>, 'asChild'> & {
  busy: boolean
  /** Another one like it is at work (rows of a list): no press meanwhile, but no change to see. */
  blocked?: boolean
  doing?: Doing
  icon?: ReactNode
}) {
  const { t } = useTranslation('common')
  const phase = useWorking(busy)
  const label = t(`status.${doing}`)
  const working = phase !== 'rest'
  // Once per wait, whatever the words do meanwhile.
  const say = useEffectEvent(() => announce(label))
  useEffect(() => {
    if (working) say()
  }, [working])
  // The action may turn the button off (nothing left to save). `disabled` would drop the focus to
  // <body>, so it stays focusable until focus has moved on.
  const [focused, setFocused] = useState(false)
  const off = busy || blocked || (disabled && focused)

  return (
    <Button
      {...props}
      // `busy` comes with a later render; a second press can be faster.
      {...ONE_PRESS}
      disabled={disabled && !off}
      aria-disabled={off || props['aria-disabled'] || undefined}
      aria-busy={busy || undefined}
      data-phase={working ? phase : undefined}
      className={cn(off && 'cursor-default', disabled && off && !busy && 'opacity-50', className)}
      onClick={(event) => {
        if (off) {
          event.preventDefault()
          event.stopPropagation()
          return
        }
        onClick?.(event)
      }}
      onFocus={(event) => {
        setFocused(true)
        onFocus?.(event)
      }}
      onBlur={(event) => {
        setFocused(false)
        onBlur?.(event)
      }}
    >
      {children == null ? (
        <IconSwap swapped={working} from={icon} to={busy && <Spinner />} />
      ) : (
        <span className="grid min-w-0 place-items-center">
          <span
            className={cn(
              LAYER,
              'min-w-0 gap-2',
              (phase === 'late' || (working && !icon)) && 'opacity-0',
            )}
          >
            {icon && <IconSwap swapped={working} from={icon} to={busy && <Spinner />} />}
            {children}
          </span>
          {!icon && busy && (
            <span aria-hidden className={cn(LAYER, phase !== 'working' && 'opacity-0')}>
              <Spinner />
            </span>
          )}
          {/* Reaches into the button's padding. The words are drawn by CSS: they reserve their
              room without being text in the page. */}
          <span
            aria-hidden
            data-working-label={label}
            className={cn(
              LAYER,
              '-mx-2 gap-1.5 after:content-[attr(data-working-label)]',
              phase !== 'late' && 'opacity-0',
            )}
          >
            <span className="size-4 shrink-0">{busy && <Spinner />}</span>
          </span>
        </span>
      )}
    </Button>
  )
}

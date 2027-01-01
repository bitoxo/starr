import { Undo2Icon } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { ONE_PRESS } from '@/lib/pressGuard'
import { focusBack } from '@/lib/returnFocus'

/** So much earlier than the server it ends: a press needs its way there. */
const AHEAD = 500

const secondsTo = (until: number | undefined) =>
  until === undefined ? undefined : Math.max(0, Math.ceil((until - AHEAD - Date.now()) / 1000))

/** How long an undo stays offered. */
const UNDO_MS = 8000

/**
 * The toast after a reversible action: it says what happened and offers Undo for 8 s. The time
 * stops while the pointer is over it or focus is inside, so nobody loses the undo while reaching
 * for it. Undo restores the exact previous state (the caller's `onUndo`).
 *
 * `until` (on this computer's clock): the server waits no longer than that, whatever the pointer
 * does. The toast then counts the seconds down and goes in time: an undo that is over is not
 * offered.
 */
export function UndoToast({
  toastId,
  message,
  onUndo,
  undoLabel,
  duration = UNDO_MS,
  until,
}: {
  toastId: string | number
  message: string
  onUndo: () => void
  undoLabel?: string
  duration?: number
  until?: number
}) {
  const { t } = useTranslation()
  const [hovered, setHovered] = useState(false)
  const [focused, setFocused] = useState(false)
  const remaining = useRef(duration)
  const paused = until === undefined && (hovered || focused)
  const [left, setLeft] = useState(() => secondsTo(until))
  const box = useRef<HTMLDivElement>(null)
  /** Where the focus was before it came here. */
  const before = useRef<HTMLElement | null>(null)

  useEffect(() => {
    if (paused || until !== undefined) return
    const started = Date.now()
    const timer = window.setTimeout(() => toast.dismiss(toastId), remaining.current)
    return () => {
      window.clearTimeout(timer)
      remaining.current = Math.max(0, remaining.current - (Date.now() - started))
    }
  }, [paused, toastId, until])

  useEffect(() => {
    if (until === undefined) return
    const tick = () => {
      const seconds = secondsTo(until)
      setLeft(seconds)
      if (seconds === undefined || seconds > 0) return
      window.clearInterval(timer)
      if (box.current?.contains(document.activeElement)) focusBack(before.current)
      toast.dismiss(toastId)
    }
    const timer = window.setInterval(tick, 250)
    return () => window.clearInterval(timer)
  }, [toastId, until])

  return (
    <div
      ref={box}
      role="status"
      onPointerEnter={() => setHovered(true)}
      onPointerLeave={() => setHovered(false)}
      onFocus={(e) => {
        const from = e.relatedTarget
        if (from instanceof HTMLElement && !e.currentTarget.contains(from)) before.current = from
        setFocused(true)
      }}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setFocused(false)
      }}
      className="flex w-[min(24rem,calc(100vw-2rem))] items-center gap-3 rounded-card border border-line bg-night-2 px-4 py-3 text-base text-text"
    >
      <span className="min-w-0 flex-1">{message}</span>
      <button
        type="button"
        {...ONE_PRESS}
        onClick={() => {
          onUndo()
          toast.dismiss(toastId)
        }}
        className="inline-flex h-9 shrink-0 max-lg:h-11 cursor-pointer items-center gap-1.5 rounded-full border border-line px-3.5 text-sm font-medium text-text transition-colors hover:border-text-3"
      >
        <Undo2Icon aria-hidden className="size-4" />
        {undoLabel ?? t('actions.undo')}
        {left !== undefined && (
          <span aria-hidden className="type-data min-w-[2ch] text-right text-text-2">
            {left}
          </span>
        )}
      </button>
    </div>
  )
}

import { useTranslation } from 'react-i18next'

import { STATES, stateLabel, type StateTone, type StateView } from '@/lib/states'
import { cn } from '@/lib/utils'

/*
 * Status plaque (A4): in the hero the state is not a small chip beside 44 px buttons but a
 * borderless plaque of the same height: an icon circle in the state's tone and two lines, the state
 * from the one state table and a detail ("in Jellyfin since Nov 3", "requested Nov 2"). Only what
 * the API says: without a detail it is one line.
 */

/** The state's colour as `--c` (the same tones as its chip). */
const TONE: Record<StateTone, string> = {
  ok: '[--c:var(--color-ok)]',
  info: '[--c:var(--color-info)]',
  warn: '[--c:var(--color-warn)]',
  bad: '[--c:var(--color-bad)]',
  neutral: '[--c:var(--color-text-3)]',
}

export function StatusPlaque({
  state,
  detail,
  className,
}: {
  state: StateView
  detail?: string | null
  className?: string
}) {
  // Re-renders when the language changes; the label comes from the state table.
  useTranslation()
  const { icon: Icon, tone } = STATES[state.key]
  return (
    <div
      data-status-plaque
      className={cn(
        'flex h-11 max-w-full min-w-0 items-center gap-2.5 pr-1.5',
        TONE[tone],
        className,
      )}
    >
      <span
        aria-hidden
        className="grid size-9 shrink-0 place-items-center rounded-full bg-[color-mix(in_oklab,var(--c)_22%,var(--color-night-0))] text-(--c) shadow-[inset_0_0_0_1px_color-mix(in_oklab,var(--c)_50%,transparent)]"
      >
        <Icon className="size-4.5" strokeWidth={2} />
      </span>
      <span className="flex min-w-0 flex-col">
        <span className="truncate text-base leading-tight font-semibold text-text">
          {stateLabel(state)}
        </span>
        {detail && <span className="truncate text-sm leading-snug text-text-2">{detail}</span>}
      </span>
    </div>
  )
}

import type { ReactNode } from 'react'

import { STATES, stateLabel, type StateTone, type StateView } from '@/lib/states'
import { cn } from '@/lib/utils'

const TONE: Record<StateTone, string> = {
  ok: 'text-ok',
  info: 'text-info',
  warn: 'text-warn',
  bad: 'text-bad',
  neutral: 'text-text-3',
}

/** The state of a request as its sentence, with the form and colour its chip has in the list. */
export function StateLead({ state, children }: { state: StateView; children: ReactNode }) {
  const { icon: Icon, tone } = STATES[state.key]
  return (
    <div className="flex items-start gap-2.5">
      <Icon aria-hidden className={cn('mt-0.5 size-5 shrink-0', TONE[tone])} strokeWidth={2} />
      <div className="flex min-w-0 flex-1 flex-col gap-1 text-base break-words text-text">
        {/* The sentence says what for. */}
        {state.key === 'needsYou' && (
          <p className="text-sm font-semibold text-warn">{stateLabel(state)}</p>
        )}
        {children}
      </div>
    </div>
  )
}

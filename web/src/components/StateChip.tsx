import { useTranslation } from 'react-i18next'

import { StatusChip } from '@/components/StatusChip'
import { STATES, stateLabel, stateWord, type StateView } from '@/lib/states'

/**
 * A request's state as a chip: label, tone and icon all come from the one state table
 * (`lib/states.ts`), so the same state reads the same everywhere.
 */
export function StateChip({
  state,
  word = false,
  className,
}: {
  state: StateView
  /** A line beside it says what is missing: "There", not "There, in part". */
  word?: boolean
  className?: string
}) {
  // Re-renders when the language changes; the label itself comes from the table.
  useTranslation()
  const entry = STATES[state.key]
  return (
    <StatusChip tone={entry.tone} icon={entry.icon} outline={entry.outline} className={className}>
      {word ? stateWord(state) : stateLabel(state)}
    </StatusChip>
  )
}

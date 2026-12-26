import { memo, type ReactNode } from 'react'

/**
 * The content of a layer, held as it was while `open`. The data behind it is often gone the moment
 * it closes (`open={row !== null}`), and the closing dialog must not turn empty.
 */
export const HeldContent = memo(
  function HeldContent({ children }: { open: boolean; children: ReactNode }) {
    return children
  },
  (_, next) => !next.open,
)

import { useEffect, useState } from 'react'

/** An answer within this time shows no sign of waiting, so nothing flickers. */
export const SHOW_AFTER = 150
/** From here on the wait says what is happening. */
export const SAY_AFTER = 1500

/** What a control shows of its running action: nothing yet, that it works, or also at what. */
export type WorkPhase = 'rest' | 'working' | 'late'

/** The phases of an action, from press to result (design README A2). */
export function useWorking(busy: boolean): WorkPhase {
  const [phase, setPhase] = useState<WorkPhase>('rest')
  useEffect(() => {
    if (!busy) return
    const timers = [
      window.setTimeout(() => setPhase('working'), SHOW_AFTER),
      window.setTimeout(() => setPhase('late'), SAY_AFTER),
    ]
    return () => {
      for (const timer of timers) window.clearTimeout(timer)
      setPhase('rest')
    }
  }, [busy])
  return busy ? phase : 'rest'
}

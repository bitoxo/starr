import { type RefObject, useEffect, useId, useRef, useState, useSyncExternalStore } from 'react'

import { useReducedMotion } from '@/lib/motion'
import type { Journey, JourneyStep } from '@/lib/states'

/*
 * The string of beads (design README, "String of beads"): what the line behind each dot of a
 * journey shows, and whether anything on it moves. A loop means "work is under way right now",
 * so waiting for a person, warnings and endings are still.
 */

/** What a string of beads needs to know of a step. */
export type BeadStep = Pick<JourneyStep, 'step' | 'status' | 'progress'>

/** What loops at a step: a pulse on its dot, or that plus a bead flowing in the filled line. */
export type BeadWork = 'pulse' | 'flow'

/** The share (0–1) of the line from step `index` to the next one that is filled. */
export function lineFill(steps: BeadStep[], index: number): number {
  const step = steps[index]
  const next = steps[index + 1]
  if (!step || !next) return 0
  if (step.status === 'done') return next.status === 'upcoming' ? 0 : 1
  if (step.status !== 'current') return 0
  if (step.step === 'importing') return 1
  // Without a known percentage nothing is filled: never an invented one.
  return step.step === 'downloading' || step.step === 'coming'
    ? Math.min(1, Math.max(0, step.progress ?? 0))
    : 0
}

/** What loops at a step, if work is under way there. */
export function beadWork(step: JourneyStep): BeadWork | null {
  if (step.status !== 'current') return null
  switch (step.step) {
    case 'searching':
      // `not_found`: nobody looks any more; `not_found_yet` is still being looked for.
      return step.note === 'not_found' ? null : 'pulse'
    case 'arriving':
      return 'pulse'
    case 'coming':
      // Members: a note says why it waits; only `not_found_yet` is still being looked for.
      if (step.note && step.note !== 'not_found_yet') return null
      return step.progress ? 'flow' : 'pulse'
    case 'downloading':
      return step.progress ? 'flow' : 'pulse'
    case 'importing':
      return 'flow'
    default:
      return null
  }
}

/** The one of several journeys whose string moves: the first that flows, else that pulses. */
export function workingJourney(journeys: Journey[]): number {
  const work = journeys.map((j) => j.steps.map(beadWork))
  const flowing = work.findIndex((steps) => steps.includes('flow'))
  return flowing >= 0 ? flowing : work.findIndex((steps) => steps.includes('pulse'))
}

// Cards with a journey in the order they appeared. At most one string moves per view: that of the
// newest card with work, so an open popover takes over from the card below it.
let cards: { id: string; works: boolean }[] = []
const listeners = new Set<() => void>()

function update(next: typeof cards) {
  cards = next
  for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

/** Whether this card's string may move now; never with reduced motion. */
export function useBeadsTurn(works: boolean): boolean {
  const id = useId()
  const reduced = useReducedMotion()
  useEffect(() => {
    update([...cards, { id, works: false }])
    return () => update(cards.filter((c) => c.id !== id))
  }, [id])
  useEffect(() => update(cards.map((c) => (c.id === id ? { id, works } : c))), [id, works])
  const mine = useSyncExternalStore(subscribe, () => cards.findLast((c) => c.works)?.id === id)
  return mine && works && !reduced
}

/** Whether the element is off screen or the tab hidden, where loops pause; watches while `on`. */
export function useOutOfSight<T extends Element>(on: boolean): [RefObject<T | null>, boolean] {
  const ref = useRef<T>(null)
  const [away, setAway] = useState(false)
  useEffect(() => {
    const node = ref.current
    if (!on || !node) return
    let onScreen = true
    const look = () => setAway(document.hidden || !onScreen)
    look()
    document.addEventListener('visibilitychange', look)
    const observer =
      typeof IntersectionObserver === 'undefined'
        ? null
        : new IntersectionObserver((entries) => {
            onScreen = entries.at(-1)?.isIntersecting ?? true
            look()
          })
    observer?.observe(node)
    return () => {
      document.removeEventListener('visibilitychange', look)
      observer?.disconnect()
    }
  }, [on])
  return [ref, on && away]
}

import { describe, expect, it } from 'vitest'

import { beadWork, lineFill, workingJourney } from '@/lib/beads'
import type { Journey, JourneyStep } from '@/lib/states'

const live = (step: JourneyStep['step'], more: Partial<JourneyStep> = {}): JourneyStep => ({
  step,
  status: 'current',
  ...more,
})
const at = (step: JourneyStep): JourneyStep[] => [
  { step: 'requested', status: 'done' },
  { step: 'approved', status: 'done' },
  step,
  { step: 'arriving', status: 'upcoming' },
  { step: 'ready', status: 'upcoming' },
]
const journey = (step: JourneyStep): Journey => ({ steps: at(step) })
const fills = (steps: JourneyStep[]) => steps.map((_, i) => lineFill(steps, i))

describe('the line of a journey', () => {
  it.each<[string, JourneyStep, number]>([
    ['waiting for approval', live('awaiting_approval'), 0],
    ['searching', live('searching'), 0],
    ['downloading', live('downloading', { progress: 0.62 }), 0.62],
    ['downloading, percentage unknown', live('downloading'), 0],
    ['downloading, more than everything', live('downloading', { progress: 1.4 }), 1],
    ['importing', live('importing'), 1],
    ['coming', live('coming', { progress: 0.62 }), 0.62],
    ['coming, nothing known', live('coming'), 0],
    [
      'a warning, also with a percentage',
      live('downloading', { status: 'warning', progress: 0.4 }),
      0,
    ],
    ['stuck at import', live('importing', { status: 'warning' }), 0],
    ['failed', live('searching', { status: 'failed' }), 0],
  ])('%s', (_, step, ahead) => {
    // Full up to the live dot, its own share ahead of it, then nothing.
    expect(fills(at(step))).toEqual([1, 1, ahead, 0, 0])
  })

  it('is full to the end when ready', () => {
    const steps = at(live('getting_it')).map((s) => ({ ...s, status: 'done' as const }))
    expect(fills(steps)).toEqual([1, 1, 1, 1, 0])
  })
})

describe('what loops', () => {
  it.each<[string, JourneyStep, string | null]>([
    ['searching', live('searching'), 'pulse'],
    ['searching, nothing found yet', live('searching', { note: 'not_found_yet' }), 'pulse'],
    ['nobody looks any more', live('searching', { note: 'not_found' }), null],
    ['arriving', live('arriving'), 'pulse'],
    ['downloading', live('downloading', { progress: 0.2 }), 'flow'],
    ['downloading, percentage unknown', live('downloading'), 'pulse'],
    ['importing', live('importing'), 'flow'],
    ['coming', live('coming'), 'pulse'],
    ['coming, some of it loaded', live('coming', { progress: 0.2 }), 'flow'],
    ['coming, nothing found yet', live('coming', { note: 'not_found_yet' }), 'pulse'],
    ['coming, takes longer', live('coming', { note: 'takes_longer' }), null],
    ['coming, not out yet', live('coming', { note: 'not_out_yet' }), null],
    ['waiting for approval', live('awaiting_approval'), null],
    ['approved, not handed on yet', live('approved'), null],
    ['waiting for files', live('listed'), null],
    ['partly ready', live('ready'), null],
    ['a warning', live('downloading', { status: 'warning', progress: 0.4 }), null],
    ['failed', live('searching', { status: 'failed' }), null],
    ['done', live('getting_it', { status: 'done' }), null],
    ['ahead', live('arriving', { status: 'upcoming' }), null],
  ])('%s', (_, step, work) => expect(beadWork(step)).toBe(work))

  it('picks one of several journeys: a flowing one before a pulsing one', () => {
    const searching = journey(live('searching'))
    const importing = journey(live('importing'))
    const waiting = journey(live('awaiting_approval'))
    expect(workingJourney([waiting, searching, importing, importing])).toBe(2)
    expect(workingJourney([waiting, searching, searching])).toBe(1)
    expect(workingJourney([waiting])).toBe(-1)
  })
})

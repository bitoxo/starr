import { describe, expect, it } from 'vitest'

import { memberLine, memberLines } from '@/lib/memberLine'
import type { Journey, JourneyStep } from '@/lib/states'

const at = (step: Partial<JourneyStep>, more: Partial<Journey> = {}): Journey => ({
  ...more,
  steps: [
    { step: 'requested', status: 'done' },
    { step: 'coming', status: 'current', ...step },
  ],
})
const COMING = at({})
const THERE = at({ step: 'ready', status: 'done' })

describe('the line beside a member’s word', () => {
  it.each<[string, Journey, string | null]>([
    ['coming as it should', COMING, null],
    ['there', THERE, null],
    ['declined', at({ step: 'declined', status: 'failed' }), null],
    ['waiting', at({ step: 'awaiting_approval' }), 'Waiting for approval'],
    [
      'stuck',
      at({ note: 'takes_longer' }),
      "Takes a little longer. You don't have to do anything.",
    ],
    ['not found yet', at({ note: 'not_found_yet' }), 'Not found yet. Starr keeps looking.'],
    ['out on a day', at({ note: 'not_out_yet', release: '2031-05-09' }), 'Out on May 9, 2031'],
    ['out in a month', at({ note: 'not_out_yet', release: '2031-05' }), 'Out in May 2031'],
    ['out in a year', at({ note: 'not_out_yet', release: '2031' }), 'Out in 2031'],
    [
      'tracks missing',
      at({ step: 'ready', tracks: { have: 10, total: 12 } }),
      '2 tracks still missing',
    ],
    ['a part missing', at({ step: 'ready' }), 'Part of it is still missing'],
    [
      'there by word only',
      at({ step: 'ready', status: 'done' }, { byWord: 'marked' }),
      "An admin says it's there.",
    ],
    ['failed', at({ status: 'failed' }), "It didn't work out. Your admin has been told."],
  ])('%s', (_, journey, line) => expect(memberLine(journey)).toBe(line))
})

describe('the lines of a whole request', () => {
  const season = (n: number, journey: Journey) => ({ season: n, journey })

  it('say once what is the same for all', () => {
    const late = at({ note: 'takes_longer' })
    expect(memberLines([season(1, late), season(2, late)], 'Coming')).toEqual([
      "Takes a little longer. You don't have to do anything.",
    ])
    expect(memberLines([season(1, COMING), season(2, COMING)], 'Coming')).toEqual([])
  })

  it('name the seasons that are elsewhere than the word', () => {
    const late = at({ note: 'not_found_yet' })
    const units = [season(1, THERE), season(2, COMING), season(3, COMING), season(4, late)]
    expect(memberLines(units, 'There')).toEqual([
      'Seasons 2, 3: Coming',
      'Season 4: Coming · Not found yet. Starr keeps looking.',
    ])
  })

  it('name the album', () => {
    const units = [
      { album: { title: 'Homogenic' }, journey: THERE },
      { album: { title: 'Vespertine' }, journey: at({ step: 'awaiting_approval' }) },
    ]
    expect(memberLines(units, 'There')).toEqual(['Vespertine: Requested · Waiting for approval'])
  })
})

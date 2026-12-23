import { describe, expect, it } from 'vitest'

import type { MyMix } from '@/api/mixes'
import { aMix } from '@/test/mixes'

import { daysAgo, mixPath, shownOf, thirdOfMonth } from './mixes'

const corner = (slot: number, state: string, more: object = {}) =>
  aMix('yourMixes', { slot, state, ...more }) as unknown as MyMix
const slots = (mixes: MyMix[]) =>
  shownOf(mixes, 'yourMixes').map(({ slot, state }) => [slot, state])

describe('shownOf (what the page shows of a kind of mix)', () => {
  it('lists playlists, also former ones, and not the slots without a corner', () => {
    const mixes = [
      corner(1, 'inApp'),
      corner(2, 'letGo'),
      corner(3, 'waiting'),
      corner(4, 'tooLittle'),
      corner(5, 'waiting', { builtAt: '2026-12-22T04:00:00Z' }),
    ]
    expect(slots(mixes)).toEqual([
      [1, 'inApp'],
      [2, 'letGo'],
      [5, 'waiting'],
    ])
  })

  it('says once for all that they are on their way, or that there is too little', () => {
    expect(slots([corner(1, 'tooLittle'), corner(2, 'waiting')])).toEqual([[null, 'waiting']])
    expect(slots([corner(1, 'tooLittle'), corner(2, 'tooLittle')])).toEqual([[null, 'tooLittle']])
    expect(slots([corner(1, 'off'), corner(2, 'off')])).toEqual([])
  })
})

describe('times of mixes', () => {
  it('counts calendar days, not 24 hours', () => {
    const now = new Date(2026, 11, 22, 0, 30)
    expect(daysAgo(new Date(2026, 11, 22, 0, 10).toISOString(), now)).toBe(0)
    expect(daysAgo(new Date(2026, 11, 21, 23, 50).toISOString(), now)).toBe(1)
    expect(daysAgo(new Date(2026, 11, 1, 12).toISOString(), now)).toBe(21)
  })

  it('names the third of the month', () => {
    const third = (day: number) => thirdOfMonth(new Date(2026, 10, day, 12).toISOString())
    expect([1, 10, 11, 20, 21, 30].map(third)).toEqual([
      'early',
      'early',
      'middle',
      'middle',
      'late',
      'late',
    ])
  })

  it('has a page for each mix', () => {
    expect(mixPath({ family: 'yourMixes', slot: 2 })).toBe('/for-you/mixes/yourMixes/2')
    expect(mixPath({ family: 'onRepeat', slot: null })).toBe('/for-you/mixes/onRepeat')
  })
})

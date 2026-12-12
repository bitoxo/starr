import { describe, expect, it } from 'vitest'

import type { MyQuota } from '@/api/me'
import type { AdminRequestItem } from '@/api/requests'

import { atLimit, draftSetting, overQuotaOf, quotaDraft, quotaLine, sameSetting } from './quota'

describe('quota drafts', () => {
  it('starts a new quota at 5 per 7 days and keeps custom windows', () => {
    expect(quotaDraft('unlimited', null)).toEqual({
      mode: 'unlimited',
      limit: '5',
      days: '7',
      custom: false,
    })
    expect(quotaDraft('limited', { limit: 2, days: 30 }).custom).toBe(false)
    expect(quotaDraft('limited', { limit: 2, days: 14 })).toMatchObject({
      days: '14',
      custom: true,
    })
  })

  it('saves only numbers in range, and no quota outside mode limited', () => {
    const draft = quotaDraft('limited', { limit: 5, days: 7 })
    expect(draftSetting(draft)).toEqual({ mode: 'limited', quota: { limit: 5, days: 7 } })
    expect(draftSetting({ ...draft, mode: 'inherit' })).toEqual({ mode: 'inherit', quota: null })
    for (const [limit, days] of [
      ['0', '7'],
      ['1000', '7'],
      ['5', '0'],
      ['5', '366'],
      ['', '7'],
      ['2.5', '7'],
    ]) {
      expect(draftSetting({ ...draft, limit: limit!, days: days! })).toBeNull()
    }
    expect(draftSetting({ ...draft, limit: '999', days: '365' })).not.toBeNull()
  })

  it('compares a draft with what is stored', () => {
    const draft = quotaDraft('limited', { limit: 5, days: 7 })
    expect(sameSetting(draft, 'limited', { limit: 5, days: 7 })).toBe(true)
    expect(sameSetting({ ...draft, days: '30' }, 'limited', { limit: 5, days: 7 })).toBe(false)
    expect(sameSetting({ ...draft, mode: 'inherit' }, 'inherit', null)).toBe(true)
    expect(sameSetting({ ...draft, mode: 'unlimited' }, 'inherit', null)).toBe(false)
  })
})

describe('overQuotaOf', () => {
  const item = (
    decision: AdminRequestItem['decision'],
    overQuota: AdminRequestItem['overQuota'],
  ) => ({ decision, overQuota })

  it('names the waiting item the quota held, the least used first', () => {
    expect(
      overQuotaOf([
        item('approved', null),
        item('pending_approval', { used: 6, limit: 5, days: 7 }),
        item('pending_approval', { used: 5, limit: 5, days: 7 }),
      ]),
    ).toEqual({ used: 5, limit: 5, days: 7 })
  })

  it('says nothing once decided or without a marker', () => {
    expect(overQuotaOf([item('approved', { used: 5, limit: 5, days: 7 })])).toBeNull()
    expect(
      overQuotaOf([item('pending_approval', null), item('pending_approval', undefined)]),
    ).toBeNull()
    expect(overQuotaOf([])).toBeNull()
    // Another waiting item an admin decides for another reason: no blanket marker.
    expect(
      overQuotaOf([
        item('pending_approval', null),
        item('pending_approval', { used: 5, limit: 5, days: 7 }),
      ]),
    ).toBeNull()
  })
})

describe('the request dialog quota line', () => {
  const quota = (over: Partial<MyQuota> = {}): MyQuota => ({
    category: 'movies',
    limit: 5,
    days: 7,
    used: 3,
    nextFreeAt: null,
    requestMode: 'auto',
    ...over,
  })

  it('shows the usage while what is asked for fits', () => {
    expect(quotaLine(quota(), 1)).toEqual({ kind: 'usage' })
    expect(quotaLine(quota({ used: 4 }), 1)).toEqual({ kind: 'usage' })
    expect(quotaLine(quota({ category: 'series' }), 2)).toEqual({ kind: 'usage' })
  })

  it('says this one needs approval at the limit, 4 of 5 still fits', () => {
    expect(quotaLine(quota({ used: 5, nextFreeAt: '2026-12-16T10:00:00Z' }), 1)).toEqual({
      kind: 'over',
    })
    // An admin approved more than the quota: still over.
    expect(quotaLine(quota({ used: 6 }), 1)).toEqual({ kind: 'over' })
  })

  it('splits a multi-season request at the remaining count', () => {
    expect(quotaLine(quota({ category: 'series', used: 3 }), 4)).toEqual({ kind: 'part', fits: 2 })
    expect(quotaLine(quota({ category: 'series', used: 5 }), 4)).toEqual({ kind: 'over' })
  })

  it('costs nothing when nothing new is asked for', () => {
    expect(quotaLine(quota({ used: 5 }), 0)).toEqual({ kind: 'usage' })
  })

  it('says "may" when only units someone else asked for already go over (joining a running download is free, joining a waiting request is not)', () => {
    expect(quotaLine(quota({ used: 5 }), 0, 1)).toEqual({ kind: 'maybe' })
    expect(quotaLine(quota({ category: 'series', used: 4 }), 1, 1)).toEqual({ kind: 'maybe' })
    // What is new alone goes over: that much is certain.
    expect(quotaLine(quota({ used: 5 }), 1, 1)).toEqual({ kind: 'over' })
    expect(quotaLine(quota({ used: 3 }), 1, 1)).toEqual({ kind: 'usage' })
  })

  it('is information only in approval mode: everything waits anyway', () => {
    expect(quotaLine(quota({ used: 5, requestMode: 'approval' }), 1)).toEqual({ kind: 'usage' })
    expect(quotaLine(quota({ used: 3, requestMode: 'approval' }), 4)).toEqual({ kind: 'usage' })
    expect(quotaLine(quota({ used: 5, requestMode: 'approval' }), 0, 1)).toEqual({ kind: 'usage' })
  })

  it('knows when the member is at the limit', () => {
    expect(atLimit(quota({ used: 4 }))).toBe(false)
    expect(atLimit(quota({ used: 5 }))).toBe(true)
    expect(atLimit(quota({ used: 7 }))).toBe(true)
  })
})

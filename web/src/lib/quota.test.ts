import { describe, expect, it } from 'vitest'

import type { AdminRequestItem } from '@/api/requests'

import { draftSetting, overQuotaOf, quotaDraft, sameSetting } from './quota'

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

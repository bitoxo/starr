import { afterEach, describe, expect, it, vi } from 'vitest'

import { plaqueDetail } from '@/lib/plaque'
import type { JourneyUnit } from '@/lib/states'

const unit = (
  steps: JourneyUnit['journey']['steps'],
  library: string | null = null,
): JourneyUnit => ({ journey: { steps, library } })

// Times at 10:00 UTC are the same calendar day from UTC−10 to UTC+13.
describe('plaqueDetail (A4)', () => {
  afterEach(() => vi.useRealTimers())

  it('names the server, and since when only from a journey that arrived there', () => {
    vi.useFakeTimers({ now: new Date('2026-11-07T10:00:00Z') })
    const ready = [{ step: 'ready', status: 'done', at: '2026-11-03T10:00:00Z' }] as const
    expect(plaqueDetail({ key: 'there' }, [], 'Jellyfin')).toBe('in Jellyfin')
    expect(plaqueDetail({ key: 'there' }, [unit([...ready], 'Jellyfin')], 'Jellyfin')).toBe(
      'in Jellyfin since Nov 3',
    )
    // Another server's arrival says nothing about this one.
    expect(plaqueDetail({ key: 'there' }, [unit([...ready], 'Emby')], 'Jellyfin')).toBe(
      'in Jellyfin',
    )
    expect(plaqueDetail({ key: 'there' }, [unit([...ready], 'Jellyfin')])).toBeNull()
    expect(plaqueDetail({ key: 'partlyThere' }, [], 'Jellyfin')).toBe('in Jellyfin')
  })

  it('gives an old date its year', () => {
    vi.useFakeTimers({ now: new Date('2026-11-07T10:00:00Z') })
    const old = unit([{ step: 'requested', status: 'done', at: '2025-11-02T10:00:00Z' }])
    expect(plaqueDetail({ key: 'requested' }, [old])).toBe('requested Nov 2, 2025')
  })

  it('says more about the word, else when it was requested', () => {
    vi.useFakeTimers({ now: new Date('2026-11-07T10:00:00Z') })
    const requested = { step: 'requested', status: 'done', at: '2026-11-01T10:00:00Z' } as const
    const coming = unit([requested, { step: 'coming', status: 'current' }])
    const late = unit([requested, { step: 'coming', status: 'current', note: 'takes_longer' }])
    const waiting = unit([{ step: 'awaiting_approval', status: 'current' }])
    const ended = unit([{ step: 'cancelled', status: 'ended', at: '2026-11-05T10:00:00Z' }])
    expect(plaqueDetail({ key: 'coming' }, [coming])).toBe('requested Nov 1')
    expect(plaqueDetail({ key: 'coming' }, [late])).toBe(
      "Takes a little longer. You don't have to do anything.",
    )
    expect(plaqueDetail({ key: 'requested' }, [waiting])).toBe('Waiting for approval')
    expect(plaqueDetail({ key: 'withdrawn' }, [ended])).toBe('since Nov 5')
    const failed = unit([requested, { step: 'coming', status: 'failed', note: 'admin_told' }])
    expect(plaqueDetail({ key: 'failed' }, [failed])).toBe(
      "It didn't work out. Your admin has been told.",
    )
    expect(plaqueDetail({ key: 'coming' }, [])).toBeNull()
    expect(plaqueDetail({ key: 'requestedByOthers' }, [coming])).toBeNull()
    expect(plaqueDetail({ key: 'there' }, [])).toBeNull()
  })
})

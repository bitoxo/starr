import { screen } from '@testing-library/react'
import i18n from 'i18next'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { api } from '@/api/client'
import type { MyQuota } from '@/api/me'
import { loadLanguage } from '@/lib/language'
import { ok, renderWithProviders } from '@/test/render'

import { AllowanceList, QuotaNote } from './Allowance'

vi.mock('@/api/client', () => ({ api: { GET: vi.fn() } }))

// A local instant, so the weekday holds in every time zone.
const NEXT = new Date(2026, 11, 16, 10, 30).toISOString()

const quota = (over: Partial<MyQuota> = {}): MyQuota => ({
  category: 'movies',
  limit: 5,
  days: 7,
  used: 3,
  nextFreeAt: null,
  requestMode: 'auto',
  ...over,
})

function serve(quotas: MyQuota[]) {
  vi.mocked(api.GET).mockResolvedValue(ok({ quotas }) as never)
}

beforeEach(() => {
  // "Wed, Dec 16" is four days ahead: no time, no year.
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date(2026, 11, 12, 9))
})

afterEach(async () => {
  vi.useRealTimers()
  vi.mocked(api.GET).mockReset()
  await i18n.changeLanguage('en')
})

describe('QuotaNote in the request dialog', () => {
  it('shows the usage unobtrusively within the quota', async () => {
    serve([quota()])
    renderWithProviders(<QuotaNote category="movies" units={1} />)
    expect(await screen.findByText('3 of 5 used in the last 7 days')).toBeTruthy()
  })

  it('says this one needs approval at the limit, with the next free day', async () => {
    serve([quota({ used: 5, nextFreeAt: NEXT })])
    renderWithProviders(<QuotaNote category="movies" units={1} />)
    expect(
      await screen.findByText(
        'This one needs approval: you have used 5 of 5 movies in the last 7 days; the next one is free on Wed, Dec 16.',
      ),
    ).toBeTruthy()
  })

  it('in German', async () => {
    await loadLanguage('de')
    await i18n.changeLanguage('de')
    serve([quota({ used: 5, nextFreeAt: NEXT })])
    renderWithProviders(<QuotaNote category="movies" units={1} />)
    expect(
      await screen.findByText(
        'Diese Anfrage braucht eine Freigabe: Du hast in den letzten 7 Tagen schon 5 von 5 Filmen angefragt. Ab Mi., 16. Dez. ist in deinem Kontingent wieder Platz.',
      ),
    ).toBeTruthy()
  })

  it('says how many seasons still fit', async () => {
    serve([quota({ category: 'series', used: 3 })])
    renderWithProviders(<QuotaNote category="series" units={4} />)
    expect(
      await screen.findByText(
        'Only 2 seasons still fit your allowance, the others need approval: you have used 3 of 5 seasons in the last 7 days.',
      ),
    ).toBeTruthy()
  })

  it('says "may" when only joining what someone else asked for goes over', async () => {
    serve([quota({ used: 5, nextFreeAt: NEXT })])
    renderWithProviders(<QuotaNote category="movies" units={0} joined={1} />)
    expect(
      await screen.findByText(
        "This may need approval: you have used 5 of 5 movies in the last 7 days. Joining a download that is already running doesn't count.",
      ),
    ).toBeTruthy()
  })

  it('in approval mode only informs', async () => {
    serve([quota({ used: 5, nextFreeAt: NEXT, requestMode: 'approval' })])
    renderWithProviders(<QuotaNote category="movies" units={1} />)
    expect(await screen.findByText('5 of 5 used in the last 7 days')).toBeTruthy()
    expect(screen.queryByText(/needs approval/)).toBeNull()
  })

  it('shows nothing for a category without a quota', async () => {
    serve([quota()])
    const { container } = renderWithProviders(<QuotaNote category="series" units={1} />)
    await vi.waitFor(() => expect(api.GET).toHaveBeenCalled())
    expect(container.textContent).toBe('')
  })
})

describe('AllowanceList on the profile', () => {
  it('lists each limited category with its usage and, at the limit, the next free day', () => {
    renderWithProviders(
      <AllowanceList
        quotas={[
          quota(),
          quota({ category: 'series', used: 2, limit: 2, days: 1, nextFreeAt: NEXT }),
          quota({ category: 'music', used: 0, limit: 3, days: 30, requestMode: 'approval' }),
        ]}
      />,
    )
    expect(screen.getByText('Movies')).toBeTruthy()
    expect(screen.getByText('3 of 5 used in the last 7 days')).toBeTruthy()
    expect(screen.getByText('2 of 2 used in the last 24 hours')).toBeTruthy()
    expect(screen.getByText('Next one free on Wed, Dec 16')).toBeTruthy()
    expect(screen.getByText('0 of 3 used in the last 30 days')).toBeTruthy()
    // Approval mode: information only, never "within the quota means approved".
    expect(screen.getAllByText('Your requests here wait for approval either way.')).toHaveLength(1)
  })
})

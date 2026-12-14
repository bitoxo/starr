import { screen } from '@testing-library/react'
import i18n from 'i18next'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { TitleCard } from '@/api/discover'
import { loadLanguage } from '@/lib/language'
import { renderWithProviders } from '@/test/render'

import { DatedCard } from './DatedCard'

const album = (extra: Partial<TitleCard>): TitleCard => ({
  kind: 'album',
  id: 'rg-1',
  title: 'Placeholder Album',
  year: 2027,
  poster: null,
  backdrop: null,
  artist: 'Juno Lark',
  status: 'new',
  requestedByMe: false,
  journeys: [],
  genres: [],
  ...extra,
})

const roving = { ref: () => {}, tabIndex: 0, onFocus: () => {} }

/** The day on the card, as it shows it. */
function dayOf(card: TitleCard, announce = true): string | null | undefined {
  const { container, unmount } = renderWithProviders(
    <DatedCard card={card} onOpen={() => {}} roving={roving} announce={announce} />,
  )
  const text = container.querySelector('[data-day]')?.textContent
  unmount()
  return text
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date(2026, 11, 14, 9))
})

afterEach(async () => {
  vi.useRealTimers()
  await i18n.changeLanguage('en')
})

describe('DatedCard in "New from your artists"', () => {
  it('says when an announced album is out, only as precisely as it is known', () => {
    expect(dayOf(album({ releaseDate: '2027-03-12' }))).toBe('Out Mar 12, 2027')
    expect(dayOf(album({ releaseDate: '2026-12-20' }))).toBe('Out Dec 20')
    expect(dayOf(album({ releaseDate: '2027-03-01', releaseDatePrecision: 'month' }))).toBe(
      'Out March 2027',
    )
    expect(dayOf(album({ releaseDate: '2027-01-01', releaseDatePrecision: 'year' }))).toBe(
      'Out 2027',
    )
    // This month or year: not out before it is over.
    expect(dayOf(album({ releaseDate: '2026-12-01', releaseDatePrecision: 'month' }))).toBe(
      'Out December 2026',
    )
    expect(dayOf(album({ releaseDate: '2026-01-01', releaseDatePrecision: 'year' }))).toBe(
      'Out 2026',
    )
  })

  it('in German', async () => {
    await loadLanguage('de')
    await i18n.changeLanguage('de')
    expect(dayOf(album({ releaseDate: '2027-03-12' }))).toBe('Erscheint am 12. März 2027')
    expect(dayOf(album({ releaseDate: '2027-03-01', releaseDatePrecision: 'month' }))).toBe(
      'Erscheint im März 2027',
    )
    expect(dayOf(album({ releaseDate: '2027-01-01', releaseDatePrecision: 'year' }))).toBe(
      'Erscheint 2027',
    )
  })

  it('shows a released album by its day, or its month when that is all that is known', () => {
    expect(dayOf(album({ releaseDate: '2026-12-11' }))).toBe('Fri, Dec 11')
    expect(dayOf(album({ releaseDate: '2026-12-14' }))).toBe('Mon, Dec 14')
    expect(dayOf(album({ releaseDate: '2026-11-01', releaseDatePrecision: 'month' }))).toBe(
      'November 2026',
    )
    // Other dated lanes name the day alone.
    expect(dayOf(album({ releaseDate: '2026-12-20' }), false)).toBe('Sun, Dec 20')
  })

  it('names the announcement for screen readers', () => {
    renderWithProviders(
      <DatedCard
        card={album({ releaseDate: '2027-03-01', releaseDatePrecision: 'month' })}
        onOpen={() => {}}
        roving={roving}
        announce
      />,
    )
    expect(
      screen.getByRole('button', { name: /^Placeholder Album, Juno Lark, Out March 2027/ }),
    ).toBeTruthy()
  })
})

import i18n from 'i18next'
import { afterEach, describe, expect, it, vi } from 'vitest'

import {
  deviceLabel,
  formatBytes,
  formatDate,
  formatDateTime,
  formatDay,
  formatDayMonth,
  formatDayOfWeek,
  formatMonth,
  formatElapsed,
  formatHour,
  formatHours,
  formatLanguage,
  formatLongDayMonth,
  formatLongMonth,
  formatRegion,
  formatMinutes,
  formatNumber,
  formatPercent,
  formatRelative,
  formatReleaseDay,
  formatSeconds,
  formatShare,
  formatTime,
  formatTrackLength,
  formatUpcomingDay,
  formatWeekday,
  formatWeekdayOf,
  formatYearMonth,
} from '@/lib/format'
import { loadLanguage } from '@/lib/language'

// Local wall-clock instants, so the tests hold in every time zone.
const at = (y: number, mo: number, d: number, h = 0, mi = 0) =>
  new Date(y, mo - 1, d, h, mi).toISOString()

function browserLocale(locale: string) {
  vi.spyOn(navigator, 'language', 'get').mockReturnValue(locale)
}

afterEach(async () => {
  vi.restoreAllMocks()
  await i18n.changeLanguage('en')
})

describe('format.ts follows the active i18n language, not the browser', () => {
  it('writes English dates in an English UI on a German browser', () => {
    browserLocale('de-DE')
    expect(formatDate(at(2026, 11, 6, 21, 14))).toBe('Nov 6, 2026')
    expect(formatDay('2026-11-03')).toBe('Nov 3, 2026')
    expect(formatDayMonth(at(2026, 11, 6, 8, 2))).toBe('Nov 6')
  })

  it('writes upcoming days as exact weekdays', () => {
    expect(formatUpcomingDay('2026-11-13')).toBe('Fri, Nov 13')
    // An instant ahead (a quota's next free slot), on its local day.
    expect(formatWeekday(at(2026, 12, 16, 10, 30), new Date(at(2026, 12, 12)))).toBe('Wed, Dec 16')
    // Within two days with the time, so "today" is not read as "now".
    expect(formatWeekday(at(2026, 12, 13, 22, 5), new Date(at(2026, 12, 12, 9)))).toMatch(
      /^Sun, Dec 13(,| at) 10:05\sPM$/,
    )
    // Another year with the year.
    expect(formatWeekday(at(2027, 3, 2), new Date(at(2026, 12, 12)))).toBe('Tue, Mar 2, 2027')
  })

  it('writes a release day only as precisely as it is known', async () => {
    const now = new Date(2026, 11, 14)
    expect(formatReleaseDay('2027-03-12', undefined, now)).toBe('Mar 12, 2027')
    expect(formatReleaseDay('2026-12-20', null, now)).toBe('Dec 20')
    expect(formatReleaseDay('2027-03-01', 'month', now)).toBe('March 2027')
    expect(formatReleaseDay('2027-01-01', 'year', now)).toBe('2027')
    expect(formatReleaseDay('soon', 'year', now)).toBe('soon')
    await loadLanguage('de')
    await i18n.changeLanguage('de')
    expect(formatReleaseDay('2027-03-12', undefined, now)).toBe('12. März 2027')
    expect(formatReleaseDay('2027-03-01', 'month', now)).toBe('März 2027')
    expect(formatReleaseDay('2027-01-01', 'year', now)).toBe('2027')
  })

  it('keeps an unparsable calendar day as it came', () => {
    expect(formatDay('soon')).toBe('soon')
  })

  it('formats numbers, percentages and sizes in the UI language', () => {
    browserLocale('de-DE')
    expect(formatNumber(12345.5)).toBe('12,345.5')
    expect(formatPercent(0.35)).toBe('35%')
    expect(formatPercent(1.4)).toBe('100%')
    expect(formatBytes(3.5 * 1024 ** 4)).toBe('3.5 TB')
    expect(formatBytes(512 * 1024 ** 2)).toBe('512 MB')
  })

  it('formats relative times', () => {
    const now = new Date(2026, 10, 6, 12, 0)
    expect(formatRelative(at(2026, 11, 6, 11, 55), now)).toBe('5 minutes ago')
    expect(formatRelative(at(2026, 11, 9, 12, 0), now)).toBe('in 3 days')
    expect(formatRelative(now.toISOString(), now)).toBe('now')
  })

  it('switches with the i18n language', async () => {
    // A second UI language, as one would ship later.
    i18n.addResourceBundle('de', 'common', { format: { minutes: '{{minutes}} Min.' } })
    await i18n.changeLanguage('de')
    expect(formatDate(at(2026, 11, 6))).toBe('06.11.2026')
    expect(formatNumber(1234.5)).toBe('1.234,5')
    expect(formatWeekday(at(2026, 12, 16, 10, 30), new Date(at(2026, 12, 12)))).toBe(
      'Mi., 16. Dez.',
    )
  })
})

describe('times use the user’s hour cycle', () => {
  it('24 h on a browser that writes 24 h', () => {
    browserLocale('de-DE')
    expect(formatTime(at(2026, 11, 6, 21, 14))).toBe('21:14')
    expect(formatDateTime(at(2026, 11, 6, 21, 14))).toBe('Nov 6, 2026, 21:14')
  })

  it('12 h on a browser that writes 12 h', () => {
    browserLocale('en-US')
    expect(formatTime(at(2026, 11, 6, 21, 14))).toMatch(/^9:14\sPM$/)
  })
})

describe('durations are words, never a clock', () => {
  it('minutes', () => {
    expect(formatMinutes(38)).toBe('38 min')
    expect(formatMinutes(72)).toBe('1 h 12 min')
    expect(formatMinutes(120)).toBe('2 h')
    expect(formatMinutes(0)).toBe('0 min')
  })

  it('seconds round to minutes, short ones stay seconds', () => {
    expect(formatSeconds(22 * 60 + 2)).toBe('22 min')
    expect(formatSeconds(3900)).toBe('1 h 5 min')
    expect(formatSeconds(45)).toBe('45 s')
  })

  it('track lengths keep their seconds, still in words', () => {
    expect(formatTrackLength(4 * 60 + 23)).toBe('4 min 23 s')
    expect(formatTrackLength(3 * 60)).toBe('3 min')
    expect(formatTrackLength(42)).toBe('42 s')
  })

  it('elapsed time between two instants', () => {
    const from = '2026-11-06T10:00:00.000Z'
    const plus = (ms: number) => new Date(Date.parse(from) + ms).toISOString()
    expect(formatElapsed(from, plus(850))).toBe('850 ms')
    expect(formatElapsed(from, plus(12_340))).toBe('12.3 s')
    expect(formatElapsed(from, plus(242_000))).toBe('4 min 2 s')
    expect(formatElapsed(from, plus(-5))).toBe('0 ms')
  })
})

describe('formatLanguage', () => {
  it('names a language in the UI language, keeping unknown codes', () => {
    expect(formatLanguage('ja')).toBe('Japanese')
    expect(formatLanguage('en')).toBe('English')
    expect(formatLanguage('')).toBe('')
  })
})

describe('formatRegion', () => {
  it('names a country in the UI language, worldwide too, keeping unknown codes', () => {
    expect(formatRegion('GB')).toBe('United Kingdom')
    expect(formatRegion('XW')).toBe('Worldwide')
    expect(formatRegion('')).toBe('')
  })
})

describe('deviceLabel', () => {
  it('names browser and system', () => {
    expect(
      deviceLabel(
        'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/18.0 Safari/605.1.15',
      ),
    ).toBe('Safari · macOS')
    expect(deviceLabel(null)).toBeNull()
  })
})

describe('no locale formatting outside format.ts', () => {
  // Every date, number and duration goes through format.ts, so nothing can pick the browser locale
  // by accident ("no toLocaleString() without the language").
  const sources = import.meta.glob<string>(['/src/**/*.{ts,tsx}', '!/src/**/*.test.{ts,tsx}'], {
    query: '?raw',
    import: 'default',
    eager: true,
  })

  it('finds the sources', () => {
    expect(Object.keys(sources).length).toBeGreaterThan(50)
  })

  it('has no toLocaleString() or own Intl formatter anywhere else', () => {
    const offenders = Object.entries(sources)
      .filter(([path]) => !path.endsWith('/lib/format.ts'))
      .filter(([, source]) => /\.toLocale(Date|Time)?String\(|new Intl\./.test(source))
      .map(([path]) => path)
    expect(offenders).toEqual([])
  })
})

describe('figures of listening', () => {
  it('writes full hours in the hour cycle of the browser', async () => {
    browserLocale('en-US')
    expect([0, 9, 21].map(formatHour)).toEqual(['12 AM', '9 AM', '9 PM'])
    browserLocale('de-DE')
    expect([0, 9, 21].map(formatHour)).toEqual(['00:00', '09:00', '21:00'])
    await loadLanguage('de')
    await i18n.changeLanguage('de')
    expect([0, 9, 21].map(formatHour)).toEqual(['0 Uhr', '9 Uhr', '21 Uhr'])
  })

  it('writes a part of the day short, and with minutes where one end has some', async () => {
    browserLocale('en-US')
    expect(formatHours('01:00', '06:00')).toEqual(['1 AM', '6 AM'])
    expect(formatHours('22:30', '04:00')).toEqual(['10:30 PM', '4:00 AM'])
    browserLocale('de-DE')
    await loadLanguage('de')
    await i18n.changeLanguage('de')
    expect(formatHours('01:00', '06:00')).toEqual(['1 Uhr', '6 Uhr'])
    expect(formatHours('22:30', '04:00')).toEqual(['22:30', '4:00'])
  })

  it('names the local month of an instant', () => {
    expect(formatMonth('2021-03-15T12:00:00Z')).toBe('March 2021')
  })

  it('writes days of the week from Monday on, and small shares with a decimal', () => {
    expect([0, 3, 6].map((day) => formatDayOfWeek(day))).toEqual(['Monday', 'Thursday', 'Sunday'])
    expect(formatDayOfWeek(6, 'short')).toBe('Sun')
    expect([0.0234, 0.02, 0.354].map(formatShare)).toEqual(['2.3%', '2%', '35%'])
  })
})

describe('dates inside a sentence', () => {
  const now = new Date(2026, 11, 22, 12)

  it('leave out the year when it is this one', () => {
    expect(formatLongDayMonth(at(2026, 12, 19), now)).toBe('December 19')
    expect(formatLongDayMonth(at(2025, 12, 19), now)).toBe('December 19, 2025')
    expect(formatLongMonth(at(2026, 3, 1), now)).toBe('March')
    expect(formatLongMonth(at(2024, 3, 1), now)).toBe('March 2024')
    expect(formatWeekdayOf(at(2026, 12, 21))).toBe('Monday')
  })

  it('name a month of a year, or the year alone', () => {
    expect(formatYearMonth(2023, 8)).toBe('August 2023')
    expect(formatYearMonth(2023)).toBe('2023')
    expect(formatYearMonth(2023, null)).toBe('2023')
  })

  it('are German in German', async () => {
    await loadLanguage('de')
    await i18n.changeLanguage('de')
    expect(formatLongDayMonth(at(2026, 12, 19), now)).toBe('19. Dezember')
    expect(formatYearMonth(2023, 8)).toBe('August 2023')
  })
})

import i18n from 'i18next'

/*
 * Every date, time, number and duration the UI shows goes through here: `Intl` in the **active i18n
 * language**, so an English UI never shows German dates or "3,5 TB" because of the browser. Only
 * the hour cycle (24 h or 12 h) follows the user's own convention, read from the browser locale. A
 * test keeps `toLocaleString()` and own `Intl` formatters out of every other file.
 */

/** The language the UI is shown in. */
function language(): string {
  return i18n.resolvedLanguage ?? i18n.language ?? 'en'
}

const formatters = new Map<string, unknown>()

/** One cached formatter per language and options. */
function cached<T>(kind: string, options: object, make: (lang: string) => T): T {
  const lang = language()
  const key = `${kind}|${lang}|${JSON.stringify(options)}`
  let formatter = formatters.get(key) as T | undefined
  if (!formatter) {
    formatter = make(lang)
    formatters.set(key, formatter)
  }
  return formatter
}

function dateFormat(options: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  return cached('date', options, (lang) => new Intl.DateTimeFormat(lang, options))
}

function numberFormat(options: Intl.NumberFormatOptions = {}): Intl.NumberFormat {
  return cached('number', options, (lang) => new Intl.NumberFormat(lang, options))
}

/** The user's hour cycle ("21:14" or "9:14 PM"), from the browser's own locale. */
function hourCycle(): Intl.DateTimeFormatOptions['hourCycle'] {
  const browser = typeof navigator === 'undefined' ? undefined : navigator.language
  try {
    return new Intl.DateTimeFormat(browser, { hour: 'numeric' }).resolvedOptions().hourCycle
  } catch {
    return undefined
  }
}

/** Shown as a clock in `timeZone` says; as the browser's own if it does not know that one. */
function zoned(timeZone?: string): Intl.DateTimeFormatOptions {
  if (!timeZone) return {}
  try {
    dateFormat({ timeZone })
    return { timeZone }
  } catch {
    return {}
  }
}

/** A calendar day (`2026-11-03`) as a local date, without time zone shifts; null if invalid. */
function localDay(day: string): Date | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})/.exec(day)
  if (!match) return null
  const date = new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]))
  return Number.isNaN(date.getTime()) ? null : date
}

/** "Nov 6, 2026". */
export function formatDate(iso: string): string {
  return dateFormat({ dateStyle: 'medium' }).format(new Date(iso))
}

/** "November 6, 2026" (de: "6. November 2026"), for dates inside a sentence. */
export function formatLongDate(iso: string): string {
  return dateFormat({ dateStyle: 'long' }).format(new Date(iso))
}

/** A calendar day (`2026-11-03`) as "Nov 3, 2026"; an unparsable value stays as it came. */
export function formatDay(day: string): string {
  const date = localDay(day)
  return date ? dateFormat({ dateStyle: 'medium' }).format(date) : day
}

/** An upcoming calendar day as an exact weekday: "Fri, Nov 13". */
export function formatUpcomingDay(day: string): string {
  const date = localDay(day)
  return date ? dateFormat({ weekday: 'short', month: 'short', day: 'numeric' }).format(date) : day
}

/** How much of a release date is known (`releaseDatePrecision`; absent: the day). */
export type DatePrecision = 'month' | 'year'

/**
 * A release day (`2027-03-12`) only as precisely as it is known: a year alone ("2027"), a month
 * ("March 2027", de "März 2027"), else the day ("Mar 12", with the year when it is not this
 * one's). An unparsable value stays as it came.
 */
export function formatReleaseDay(
  day: string,
  precision?: DatePrecision | null,
  now: Date = new Date(),
): string {
  const date = localDay(day)
  if (!date) return day
  if (precision === 'year') return dateFormat({ year: 'numeric' }).format(date)
  if (precision === 'month') return dateFormat({ month: 'long', year: 'numeric' }).format(date)
  return dateFormat({
    month: 'short',
    day: 'numeric',
    ...(date.getFullYear() !== now.getFullYear() && { year: 'numeric' }),
  }).format(date)
}

/**
 * An upcoming instant as its local weekday and day: "Wed, Dec 16" (de: "Mi., 16. Dez."); within two
 * days with the time ("Sun, Dec 13, 10:05 PM"), in another year with the year.
 */
export function formatWeekday(iso: string, now: Date = new Date(), timeZone?: string): string {
  const date = new Date(iso)
  const soon = date.getTime() - now.getTime() < 2 * 86_400_000
  return dateFormat({
    weekday: 'short',
    month: 'short',
    day: 'numeric',
    ...(date.getFullYear() !== now.getFullYear() && { year: 'numeric' }),
    ...(soon && { hour: 'numeric', minute: '2-digit', hourCycle: hourCycle() }),
    ...zoned(timeZone),
  }).format(date)
}

/** "Nov 6": a day of the current stretch (journey steps). */
export function formatDayMonth(iso: string): string {
  return dateFormat({ month: 'short', day: 'numeric' }).format(new Date(iso))
}

/** "March 2021" (de: "März 2021"): the local month of an instant. */
export function formatMonth(iso: string): string {
  return dateFormat({ month: 'long', year: 'numeric' }).format(new Date(iso))
}

/** This year's stay without the year. */
const yearUnlessThis = (date: Date, now: Date): Intl.DateTimeFormatOptions =>
  date.getFullYear() === now.getFullYear() ? {} : { year: 'numeric' }

/** "December 19" (de: "19. Dezember") inside a sentence, in another year with the year. */
export function formatLongDayMonth(iso: string, now: Date = new Date()): string {
  const date = new Date(iso)
  return dateFormat({ month: 'long', day: 'numeric', ...yearUnlessThis(date, now) }).format(date)
}

/** "March" (de: "März") inside a sentence, in another year with the year. */
export function formatLongMonth(iso: string, now: Date = new Date()): string {
  const date = new Date(iso)
  return dateFormat({ month: 'long', ...yearUnlessThis(date, now) }).format(date)
}

/** A month (from 1) of a year, "August 2023", or the year alone: "2023". */
export function formatYearMonth(year: number, month?: number | null): string {
  const date = new Date(year, (month ?? 1) - 1, 1)
  return dateFormat({ year: 'numeric', ...(month && { month: 'long' }) }).format(date)
}

/** The local weekday of an instant: "Thursday". */
export function formatWeekdayOf(iso: string): string {
  return dateFormat({ weekday: 'long' }).format(new Date(iso))
}

/** "21:14" or "9:14 PM", in the user's hour cycle. */
export function formatTime(iso: string, timeZone?: string): string {
  return dateFormat({
    hour: 'numeric',
    minute: '2-digit',
    hourCycle: hourCycle(),
    ...zoned(timeZone),
  }).format(new Date(iso))
}

/**
 * Start and end of a part of the day (`01:00`, `06:00`): "1 AM" and "6 AM", de "1 Uhr" and "6 Uhr";
 * both with minutes if one has some.
 */
export function formatHours(start: string, end: string): [string, string] {
  const parts = [start, end].map((clock) => clock.split(':').map(Number) as [number, number])
  const full = parts.every(([, minute]) => minute === 0)
  const [from, to] = parts.map(([hour, minute]) =>
    full ? formatHour(hour) : formatTime(new Date(2026, 0, 1, hour, minute).toISOString()),
  )
  return [from, to]
}

/** A full hour of the day (0–23): "9 PM", "21:00", de "21 Uhr", in the user's hour cycle. */
export function formatHour(hour: number): string {
  const at = new Date(2026, 0, 1, hour)
  const cycle = hourCycle()
  const short = dateFormat({ hour: 'numeric', hourCycle: cycle }).format(at)
  return /^\d+$/.test(short)
    ? dateFormat({ hour: '2-digit', minute: '2-digit', hourCycle: cycle }).format(at)
    : short.replace(/^0(?=\d)/, '')
}

/** A day of the week by its place, Monday being 0: "Thursday", short "Thu". */
export function formatDayOfWeek(day: number, weekday: 'long' | 'short' = 'long'): string {
  // January 5, 2026 was a Monday.
  return dateFormat({ weekday }).format(new Date(2026, 0, 5 + day))
}

/** "Nov 6, 2026, 21:14". */
export function formatDateTime(iso: string): string {
  return dateFormat({ dateStyle: 'medium', timeStyle: 'short', hourCycle: hourCycle() }).format(
    new Date(iso),
  )
}

const UNITS: [Intl.RelativeTimeFormatUnit, number][] = [
  ['day', 86_400],
  ['hour', 3_600],
  ['minute', 60],
]

/** "5 minutes ago", "in 3 days", "now". */
export function formatRelative(iso: string, now: Date = new Date()): string {
  const relative = cached(
    'relative',
    { numeric: 'auto' },
    (lang) => new Intl.RelativeTimeFormat(lang, { numeric: 'auto' }),
  )
  const seconds = Math.round((new Date(iso).getTime() - now.getTime()) / 1000)
  for (const [unit, size] of UNITS) {
    if (Math.abs(seconds) >= size) return relative.format(Math.round(seconds / size), unit)
  }
  return relative.format(0, 'second')
}

/** Compares two texts as the UI language sorts them (numbers inside by value). */
export function compareText(a: string, b: string): number {
  return cached(
    'collator',
    { numeric: true },
    (lang) => new Intl.Collator(lang, { numeric: true, sensitivity: 'base' }),
  ).compare(a, b)
}

/** Alternatives as one phrase: "Jellyfin, Emby or Navidrome". */
export function formatOrList(items: string[]): string {
  return cached(
    'list',
    { type: 'disjunction' },
    (lang) => new Intl.ListFormat(lang, { type: 'disjunction' }),
  ).format(items)
}

/** Things that all apply as one phrase: "Movies, Series and Music". */
export function formatAndList(items: string[]): string {
  return cached(
    'list',
    { type: 'conjunction' },
    (lang) => new Intl.ListFormat(lang, { type: 'conjunction' }),
  ).format(items)
}

/** A count or decimal: "12,345.5". */
export function formatNumber(value: number, options?: Intl.NumberFormatOptions): string {
  return numberFormat(options).format(value)
}

/** A part of a whole as a percentage, with one decimal when it is small: "2.3%", "35%". */
export function formatShare(fraction: number): string {
  return numberFormat({ style: 'percent', maximumFractionDigits: fraction < 0.1 ? 1 : 0 }).format(
    fraction,
  )
}

/** A fraction 0–1 as a whole percentage: "35%". */
export function formatPercent(fraction: number): string {
  return numberFormat({ style: 'percent', maximumFractionDigits: 0 }).format(
    Math.min(1, Math.max(0, fraction)),
  )
}

/** A byte count in the largest fitting binary unit: "3.5 TB", "512 MB". */
export function formatBytes(bytes: number): string {
  const units = ['byte', 'kilobyte', 'megabyte', 'gigabyte', 'terabyte'] as const
  let value = bytes
  let unit = 0
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024
    unit += 1
  }
  return numberFormat({
    style: 'unit',
    unit: units[unit],
    unitDisplay: 'short',
    maximumFractionDigits: value < 10 ? 1 : 0,
  }).format(value)
}

/** A running time in whole minutes: "38 min", "1 h 12 min", "2 h" (never "1:12"). */
export function formatMinutes(total: number): string {
  const minutes = Math.max(0, Math.round(total))
  const hours = Math.floor(minutes / 60)
  const rest = minutes % 60
  const n = (value: number) => formatNumber(value)
  if (hours === 0) return i18n.t('format.minutes', { minutes: n(rest) })
  if (rest === 0) return i18n.t('format.hours', { hours: n(hours) })
  return i18n.t('format.hoursMinutes', { hours: n(hours), minutes: n(rest) })
}

/** A running time given in seconds (scenes, tracks): minutes, or "45 s" below one. */
export function formatSeconds(total: number): string {
  if (total < 60) {
    return i18n.t('format.seconds', {
      seconds: formatNumber(Math.max(0, Math.round(total))),
    })
  }
  return formatMinutes(total / 60)
}

/** A track's length: "4 min 23 s", "3 min", "42 s" (words, never "4:23"). */
export function formatTrackLength(total: number): string {
  const seconds = Math.max(0, Math.round(total))
  if (seconds < 60) return i18n.t('format.seconds', { seconds: formatNumber(seconds) })
  const minutes = Math.floor(seconds / 60)
  const rest = seconds % 60
  if (rest === 0) return i18n.t('format.minutes', { minutes: formatNumber(minutes) })
  return i18n.t('format.minutesSeconds', {
    minutes: formatNumber(minutes),
    seconds: formatNumber(rest),
  })
}

/** A language code (ISO 639-1) by name in the UI language: `ja` → "Japanese". */
export function formatLanguage(code: string): string {
  if (!code) return code
  try {
    return (
      cached('language', {}, (lang) => new Intl.DisplayNames(lang, { type: 'language' })).of(
        code,
      ) ?? code
    )
  } catch {
    // Not a valid code: show it as the catalog gave it.
    return code
  }
}

/** A country code (ISO 3166-1) by name in the UI language: `GB` → "United Kingdom"; `XW` → "Worldwide". */
export function formatRegion(code: string): string {
  if (!code) return code
  // MusicBrainz's own code for worldwide releases.
  if (code === 'XW') return i18n.t('format.worldwide')
  try {
    return (
      cached('region', {}, (lang) => new Intl.DisplayNames(lang, { type: 'region' })).of(code) ??
      code
    )
  } catch {
    // Not a valid code: show it as the catalog gave it.
    return code
  }
}

/** Compact time between two instants (job runs): "850 ms", "12.3 s", "4 min 2 s". */
export function formatElapsed(fromIso: string, toIso: string): string {
  const ms = Math.max(0, new Date(toIso).getTime() - new Date(fromIso).getTime())
  if (ms < 1000) return i18n.t('format.milliseconds', { ms: formatNumber(ms) })
  if (ms < 60_000) {
    return i18n.t('format.seconds', {
      seconds: formatNumber(ms / 1000, { maximumFractionDigits: 1 }),
    })
  }
  return i18n.t('format.minutesSeconds', {
    minutes: formatNumber(Math.floor(ms / 60_000)),
    seconds: formatNumber(Math.round((ms % 60_000) / 1000)),
  })
}

const BROWSERS: [string, string][] = [
  ['Edg/', 'Edge'],
  ['Firefox/', 'Firefox'],
  ['Chrome/', 'Chrome'],
  ['Safari/', 'Safari'],
]
const SYSTEMS: [RegExp, string][] = [
  [/iPhone|iPad/, 'iOS'],
  [/Android/, 'Android'],
  [/Mac OS X/, 'macOS'],
  [/Windows/, 'Windows'],
  [/Linux/, 'Linux'],
]

/** A short, readable device label from a User-Agent string, or null. */
export function deviceLabel(userAgent: string | null | undefined): string | null {
  if (!userAgent) return null
  const browser = BROWSERS.find(([marker]) => userAgent.includes(marker))?.[1]
  const os = SYSTEMS.find(([pattern]) => pattern.test(userAgent))?.[1]
  if (browser && os) return `${browser} · ${os}`
  return browser ?? os ?? userAgent.slice(0, 40)
}

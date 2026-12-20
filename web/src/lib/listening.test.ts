import { describe, expect, it } from 'vitest'

import type { ListeningSummary, TopPlays } from '@/api/plays'

import {
  artistsOverTime,
  bestYear,
  chartHours,
  comparableYears,
  forgotten,
  fullestDay,
  isThisYear,
  peakHour,
  rankings,
  step,
} from './listening'

const HOUR = 3_600_000
const year = (value: number, hours: number) => ({
  year: value,
  plays: hours * 15,
  msHeard: hours * HOUR,
})
const summary = (years: ListeningSummary['years']) =>
  ({
    plays: 1,
    msHeard: 1,
    songs: 1,
    artists: 1,
    firstPlay: null,
    years,
    artistYears: [],
    forgotten: [],
    onThisDay: [],
    missingAlbums: [],
  }) as ListeningSummary
const titles = (...plays: number[]) =>
  plays.map((n, i) => ({ title: `Song ${i}`, artist: 'The Placeholders', plays: n }))
const top = (over: Partial<TopPlays> = {}): TopPlays => ({
  plays: 50,
  msHeard: HOUR,
  songs: [],
  albums: [],
  artists: [],
  week: Array.from({ length: 7 }, () => Array<number>(24).fill(0)),
  ...over,
})

describe('artists over the years', () => {
  const told = (...artists: [string, ...number[]][]) =>
    artistsOverTime({
      ...summary([year(2020, 4), year(2021, 2), year(2022, 1)]),
      artistYears: artists.map(([name, ...hours]) => ({
        name,
        msHeard: hours.map((h) => h * HOUR),
      })),
    })

  it('come in the order of their best year, led by the one heard most in it', () => {
    const chart = told(['A', 1, 0, 9], ['B', 1, 0, 12], ['C', 3, 0, 3], ['D', 5, 0, 0])
    expect(chart?.years).toEqual([2020, 2021, 2022])
    expect(chart?.rows.map((row) => [row.name, row.bestYear])).toEqual([
      ['D', 2020],
      ['C', 2020],
      ['B', 2022],
      ['A', 2022],
    ])
    expect([chart?.first.name, chart?.last.name]).toEqual(['D', 'B'])
  })

  it('leave out who would be next to nothing in every year', () => {
    const chart = told(['A', 50, 0, 0], ['B', 0, 9, 0], ['C', 0, 0, 2], ['D', 0, 0, 1.9])
    expect(chart?.rows.map((row) => row.name)).toEqual(['A', 'B', 'C'])
  })

  it('are left out with two artists, two years or less than an hour', () => {
    expect(told(['A', 1, 0, 9], ['B', 1, 0, 12])).toBeNull()
    expect(told(['A', 0.9, 0, 0], ['B', 0, 0, 0.5], ['C', 0, 0, 0.2])).toBeNull()
    const artistYears = ['A', 'B', 'C'].map((name) => ({ name, msHeard: [HOUR, 0, HOUR] }))
    const years = [year(2020, 4), year(2021, 0), year(2022, 1)]
    expect(artistsOverTime({ ...summary(years), artistYears })).toBeNull()
  })
})

describe('what the figures are worth showing', () => {
  it('names forgotten songs from three on', () => {
    const song = { title: 'S', artist: 'A', plays: 20, lastPlayedAt: '2020-01-01T00:00:00Z' }
    expect(forgotten({ ...summary([]), forgotten: [song, song] })).toEqual([])
    expect(forgotten({ ...summary([]), forgotten: [song, song, song] })).toHaveLength(3)
  })

  it('tells of the day with the most plays, the latest of equals', () => {
    const day = (value: number, plays: number) =>
      ({ year: value, plays }) as ListeningSummary['onThisDay'][number]
    expect(fullestDay([])).toBeUndefined()
    expect(fullestDay([day(2023, 1), day(2022, 4), day(2020, 4)])?.year).toBe(2022)
  })

  it('compares years only when two have hours, gaps included', () => {
    expect(comparableYears(summary([year(2020, 4)]))).toBeNull()
    expect(comparableYears(summary([year(2020, 4), year(2021, 0)]))).toBeNull()
    expect(comparableYears(summary([year(2020, 4), year(2021, 0), year(2022, 1)]))).toHaveLength(3)
  })

  it('finds the best year, the earlier of two equals', () => {
    expect(bestYear([year(2020, 4), year(2021, 9), year(2022, 9)])?.year).toBe(2021)
    expect(bestYear([])).toBeUndefined()
    expect(isThisYear(2021, new Date(2021, 5, 1))).toBe(true)
    expect(isThisYear(2020, new Date(2021, 5, 1))).toBe(false)
  })

  it('ranks three or more, when the first was played more than once', () => {
    expect(rankings(top({ songs: titles(5, 4) }))).toEqual([])
    expect(rankings(top({ songs: titles(1, 1, 1) }))).toEqual([])
    const shown = rankings(top({ songs: titles(1, 1, 1), albums: titles(3, 1, 1) }))
    expect(shown.map(({ kind }) => kind)).toEqual(['albums'])
    expect(shown[0]?.entries[0]).toEqual({ name: 'Song 0', artist: 'The Placeholders', plays: 3 })
  })

  it('finds the hour of the week from fifty plays on', () => {
    const week = top().week
    week[3]![21] = HOUR
    expect(peakHour(top({ week }))).toBe(3 * 24 + 21)
    expect(peakHour(top({ week, plays: 49 }))).toBeNull()
    expect(peakHour(top({ msHeard: 0 }))).toBeNull()
  })

  it('puts amounts on five steps and rounds hours', () => {
    expect([0, 3, 4, 25, 50, 75, 100].map((n) => step(n, 100))).toEqual([0, 0, 1, 2, 3, 4, 4])
    expect(step(0, 0)).toBe(0)
    expect([0.04, 3.44, 9.99, 10.4].map((h) => chartHours(h * HOUR))).toEqual([0, 3.4, 10, 10])
  })
})

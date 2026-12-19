import { describe, expect, it } from 'vitest'

import type { ListeningSummary, TopPlays } from '@/api/plays'

import {
  bestYear,
  chartHours,
  comparableYears,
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
  ({ plays: 1, msHeard: 1, songs: 1, artists: 1, firstPlay: null, years }) as ListeningSummary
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

describe('what the figures are worth showing', () => {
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

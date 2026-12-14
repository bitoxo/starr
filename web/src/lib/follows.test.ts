import i18n from 'i18next'
import { beforeAll, describe, expect, it } from 'vitest'

import type { ReleaseType } from '@/api/discover'
import { loadLanguage } from '@/lib/language'

import { followBrings } from './follows'

const brings = (lang: 'en' | 'de', types: ReleaseType[], lookback = false) =>
  followBrings(types, i18n.getFixedT(lang, 'member'), lookback)

describe('followBrings', () => {
  beforeAll(() => loadLanguage('de'))

  it('names the offered release types in a short line', () => {
    expect(brings('en', ['album', 'ep'])).toBe('New albums and EPs')
    expect(brings('en', ['ep', 'single', 'album'])).toBe('New albums, EPs and singles')
    expect(brings('en', ['album'])).toBe('New albums')
    expect(brings('de', ['album', 'ep'])).toBe('Neue Alben und EPs')
    expect(brings('de', ['album', 'ep', 'single'])).toBe('Neue Alben, EPs und Singles')
  })

  it('adds the last 30 days before following', () => {
    expect(brings('en', ['album', 'ep', 'single'], true)).toBe(
      'New albums, EPs and singles, including the last 30 days',
    )
    expect(brings('de', ['album', 'ep', 'single'], true)).toBe(
      'Neue Alben, EPs und Singles – auch aus den letzten 30 Tagen',
    )
  })

  it('says every release when every type counts, nothing without types', () => {
    const every: ReleaseType[] = ['album', 'single', 'ep', 'broadcast', 'other']
    expect(brings('en', every)).toBe('Every new release')
    expect(brings('de', every)).toBe('Alle neuen Veröffentlichungen')
    expect(brings('en', [])).toBeNull()
  })
})

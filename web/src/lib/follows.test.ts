import i18n from 'i18next'
import { beforeAll, describe, expect, it } from 'vitest'

import type { ReleaseType } from '@/api/discover'
import { loadLanguage } from '@/lib/language'

import { followBrings } from './follows'

const brings = (lang: 'en' | 'de', types: ReleaseType[]) =>
  followBrings(types, i18n.getFixedT(lang, 'member'))

describe('followBrings', () => {
  beforeAll(() => loadLanguage('de'))

  it('names the offered release types and the last 30 days in a short line', () => {
    expect(brings('en', ['album', 'ep'])).toBe('New albums and EPs, including the last 30 days')
    expect(brings('en', ['ep', 'single', 'album'])).toBe(
      'New albums, EPs and singles, including the last 30 days',
    )
    expect(brings('en', ['album'])).toBe('New albums, including the last 30 days')
    expect(brings('de', ['album', 'ep'])).toBe('Neue Alben und EPs – auch aus den letzten 30 Tagen')
    expect(brings('de', ['album', 'ep', 'single'])).toBe(
      'Neue Alben, EPs und Singles – auch aus den letzten 30 Tagen',
    )
  })

  it('says every release when every type counts, nothing without types', () => {
    const every: ReleaseType[] = ['album', 'single', 'ep', 'broadcast', 'other']
    expect(brings('en', every)).toBe('Every new release, including the last 30 days')
    expect(brings('de', every)).toBe('Alle neuen Veröffentlichungen – auch aus den letzten 30 Tagen')
    expect(brings('en', [])).toBeNull()
  })
})

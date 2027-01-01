import { onTestFinished, expect, it } from 'vitest'

import type { WishlistAlbum } from '@/api/requests'
import i18n from '@/i18n'
import { loadLanguage } from '@/lib/language'
import { renderWithProviders } from '@/test/render'

import { ListedNotes } from './ListedNotes'

// Of this year, as only then the date ends with the month.
const year = new Date().getFullYear()

it.each([
  [undefined, 'Noch nicht erschienen (Termin: 31. Dez.).'],
  ['month', `Noch nicht erschienen (Termin: Dezember ${year}).`],
  ['year', `Noch nicht erschienen (Termin: ${year}).`],
] as const)(
  'ends with one full stop, also after a shortened month: %s',
  async (precision, text) => {
    onTestFinished(async () => {
      await i18n.changeLanguage('en')
    })
    await loadLanguage('de')
    await i18n.changeLanguage('de')
    const album = { releaseDate: `${year}-12-31`, releaseDatePrecision: precision } as WishlistAlbum
    const { container } = renderWithProviders(<ListedNotes album={album} wanted />)
    expect(container.textContent).toBe(text)
  },
)

import { screen } from '@testing-library/react'
import i18next from 'i18next'
import { afterEach, expect, it } from 'vitest'

import de from '@/locales/de'
import { AdminDocsLink } from '@/pages/admin/AdminDocsLink'
import { renderWithProviders } from '@/test/render'

import { DocsLink } from './DocsLink'

afterEach(() => i18next.changeLanguage('en'))

it('says what the page is about and that it opens in a new tab', () => {
  renderWithProviders(<DocsLink topic="myServices" />)
  const link = screen.getByRole('link', {
    name: 'About your services and your password (opens in a new tab)',
  })
  expect(link.getAttribute('href')).toBe(
    'https://bitoxo.github.io/starr/using-starr/#your-services-and-your-one-password',
  )
  expect(link.getAttribute('target')).toBe('_blank')
  expect(link.getAttribute('rel')).toBe('noreferrer')
})

it('says in German that the page is in English', async () => {
  for (const [ns, strings] of Object.entries(de)) i18next.addResourceBundle('de', ns, strings)
  await i18next.changeLanguage('de')
  renderWithProviders(<AdminDocsLink topic="goLive" />)
  expect(
    screen.getByRole('link', {
      name: 'Was passiert, wenn du live gehst (Englisch) (öffnet in einem neuen Tab)',
    }),
  ).toBeTruthy()
})

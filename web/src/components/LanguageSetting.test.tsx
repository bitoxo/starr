import { fireEvent, screen, waitFor } from '@testing-library/react'
import i18n from 'i18next'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { applyLanguage } from '@/lib/language'
import { fail, ok, renderWithProviders } from '@/test/render'

import { canChooseLanguage, LanguageSetting } from './LanguageSetting'

const api = vi.hoisted(() => ({ PATCH: vi.fn(), GET: vi.fn(() => new Promise(() => {})) }))
vi.mock('@/api/client', () => ({ api }))

// The pseudo-locale stands in for a second shipped language.
vi.mock('@/locales', async (original) => ({
  ...(await original<typeof import('@/locales')>()),
  languages: [
    { code: 'en', name: 'English' },
    { code: 'de', name: 'Deutsch' },
  ],
  loaders: { de: () => import('@/test/pseudo').then((m) => m.default()) },
}))

const TWO = [
  { code: 'en', name: 'English' },
  { code: 'de', name: 'Deutsch' },
]
const MEMBER = { kind: 'member', username: 'mia', displayName: 'Mia', language: 'en' }
const ADMIN = { kind: 'admin', username: 'root', displayName: 'Root', language: 'en' }

beforeEach(() => api.PATCH.mockReset())
afterEach(async () => {
  await applyLanguage('en')
})

describe('language setting', () => {
  it('stays hidden while English is the only language', () => {
    expect(canChooseLanguage([{ code: 'en', name: 'English' }])).toBe(false)
    renderWithProviders(<LanguageSetting languages={TWO.slice(0, 1)} />, { me: MEMBER })
    expect(screen.queryByRole('combobox')).toBeNull()
  })

  it('names each language in its own language', () => {
    renderWithProviders(<LanguageSetting languages={TWO} />, { me: MEMBER })
    const select = screen.getByRole('combobox', { name: 'Language' })
    const options = Array.from(select.querySelectorAll('option'))
    expect(options.map((o) => [o.textContent, o.lang])).toEqual([
      ['English', 'en'],
      ['Deutsch', 'de'],
    ])
    expect((select as HTMLSelectElement).value).toBe('en')
  })

  it('saves a member’s choice and shows it at once, without reload', async () => {
    api.PATCH.mockResolvedValueOnce(ok({ ...MEMBER, entitlements: [], language: 'de' }))
    renderWithProviders(<LanguageSetting languages={TWO} />, { me: MEMBER })
    fireEvent.change(screen.getByRole('combobox'), { target: { value: 'de' } })
    await waitFor(() => expect(i18n.resolvedLanguage).toBe('de'))
    expect(api.PATCH).toHaveBeenCalledWith('/api/v1/me', { body: { language: 'de' } })
    expect(document.documentElement.lang).toBe('de')
    // The page itself is now in the new language.
    expect(await screen.findByRole('combobox', { name: '⟦Language⟧' })).toBeTruthy()
  })

  it('saves an admin’s choice to the admin account', async () => {
    api.PATCH.mockResolvedValueOnce(ok({ language: 'de' }))
    renderWithProviders(<LanguageSetting languages={TWO} />, { me: ADMIN })
    fireEvent.change(screen.getByRole('combobox'), { target: { value: 'de' } })
    await waitFor(() => expect(i18n.resolvedLanguage).toBe('de'))
    expect(api.PATCH).toHaveBeenCalledWith('/api/v1/admin/me', { body: { language: 'de' } })
  })

  it('keeps the current language when saving fails', async () => {
    api.PATCH.mockResolvedValueOnce(fail('validation.language', 422))
    renderWithProviders(<LanguageSetting languages={TWO} />, { me: MEMBER })
    const select = screen.getByRole('combobox') as HTMLSelectElement
    fireEvent.change(select, { target: { value: 'de' } })
    await waitFor(() => expect(select.disabled).toBe(false))
    expect(i18n.resolvedLanguage).toBe('en')
    expect(select.value).toBe('en')
  })
})

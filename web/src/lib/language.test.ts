import { QueryClient } from '@tanstack/react-query'
import { waitFor } from '@testing-library/react'
import i18n from 'i18next'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { formatBytes, formatDate, formatNumber } from '@/lib/format'

import { applyLanguage, browserLanguage, followSessionLanguage } from './language'

// A second shipped language for these tests: the pseudo-locale under the code `de`, loaded through
// a dynamic import as a real language would be.
const loadGerman = vi.hoisted(() => vi.fn(() => import('@/test/pseudo').then((m) => m.default())))
vi.mock('@/locales', async (original) => ({
  ...(await original<typeof import('@/locales')>()),
  languages: [
    { code: 'en', name: 'English' },
    { code: 'de', name: 'Deutsch' },
  ],
  loaders: { de: loadGerman },
}))

afterEach(async () => {
  await applyLanguage('en')
})

describe('the UI language', () => {
  it('loads a language only when it is first shown, then switches without reload', async () => {
    expect(i18n.hasResourceBundle('de', 'common')).toBe(false)
    expect(loadGerman).not.toHaveBeenCalled()
    await applyLanguage('de')
    expect(loadGerman).toHaveBeenCalledTimes(1)
    expect(i18n.resolvedLanguage).toBe('de')
    expect(i18n.t('actions.save')).toBe('⟦Save⟧')
    expect(i18n.t('auth:fields.username')).toBe('⟦Username⟧')
    expect(document.documentElement.lang).toBe('de')

    await applyLanguage('en')
    expect(i18n.t('actions.save')).toBe('Save')
    expect(document.documentElement.lang).toBe('en')
    await applyLanguage('de')
    expect(loadGerman).toHaveBeenCalledTimes(1)
  })

  it('shows English for a language the UI does not ship', async () => {
    await applyLanguage('de')
    await applyLanguage('xx')
    expect(i18n.resolvedLanguage).toBe('en')
  })

  it('lets the last of overlapping switches win', async () => {
    i18n.removeResourceBundle('de', 'common')
    const slow = applyLanguage('de')
    const fast = applyLanguage('en')
    await Promise.all([slow, fast])
    expect(i18n.resolvedLanguage).toBe('en')
  })

  it('formats dates and numbers the German way once the UI is German', async () => {
    await applyLanguage('de')
    expect(formatDate(new Date(2026, 11, 11).toISOString())).toBe('11.12.2026')
    expect(formatNumber(1234.5)).toBe('1.234,5')
    expect(formatBytes(3.5 * 1024 ** 4)).toBe('3,5 TB')
    await applyLanguage('en')
    expect(formatBytes(3.5 * 1024 ** 4)).toBe('3.5 TB')
  })
})

describe('before sign-in, the browser language', () => {
  it('picks the first browser language the UI ships, regional variants included', () => {
    expect(browserLanguage(['fr-FR', 'de-AT', 'en'])).toBe('de')
    expect(browserLanguage(['DE'])).toBe('de')
    expect(browserLanguage(['en-GB', 'de'])).toBe('en')
  })

  it('falls back to English', () => {
    expect(browserLanguage(['fr', 'ja'])).toBe('en')
    expect(browserLanguage([])).toBe('en')
  })
})

describe('the session decides once signed in', () => {
  it('follows the browser while signed out and the saved choice after sign-in', async () => {
    vi.spyOn(navigator, 'languages', 'get').mockReturnValue(['de-DE', 'en'])
    const client = new QueryClient()
    const stop = followSessionLanguage(client)
    client.setQueryData(['auth', 'me'], null)
    await waitFor(() => expect(i18n.resolvedLanguage).toBe('de'))

    client.setQueryData(['auth', 'me'], { kind: 'member', language: 'en' })
    await waitFor(() => expect(i18n.resolvedLanguage).toBe('en'))

    client.setQueryData(['auth', 'me'], { kind: 'member', language: 'de' })
    await waitFor(() => expect(i18n.resolvedLanguage).toBe('de'))

    // Signed out again: the browser's language, here English.
    vi.spyOn(navigator, 'languages', 'get').mockReturnValue(['en-US'])
    client.setQueryData(['auth', 'me'], null)
    await waitFor(() => expect(i18n.resolvedLanguage).toBe('en'))
    stop()
    vi.restoreAllMocks()
  })

  it('waits for auth/me before switching, so a saved English never flashes German', async () => {
    vi.spyOn(navigator, 'languages', 'get').mockReturnValue(['de-DE'])
    i18n.removeResourceBundle('de', 'common')
    loadGerman.mockClear()
    const client = new QueryClient()
    const stop = followSessionLanguage(client)
    client.setQueryData(['auth', 'me'], { kind: 'admin', language: 'en' })
    await Promise.resolve()
    expect(loadGerman).not.toHaveBeenCalled()
    expect(i18n.resolvedLanguage).toBe('en')
    stop()
    vi.restoreAllMocks()
  })
})

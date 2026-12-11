import { fireEvent, screen } from '@testing-library/react'

import { Route, Routes } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { api } from '@/api/client'
import { setShortcutsEnabled } from '@/components/shell/prefs'
import { ok, renderWithProviders } from '@/test/render'

import ProfilePage, {
  ProfileAccount,
  ProfileNotifications,
  ProfilePreferences,
} from './ProfilePage'

vi.mock('@/api/client', () => ({ api: { GET: vi.fn(() => new Promise(() => {})) } }))

afterEach(() => {
  localStorage.clear()
  setShortcutsEnabled(true)
})

function renderAt(path: string) {
  return renderWithProviders(
    <Routes>
      <Route path="/profile" element={<ProfilePage />}>
        <Route index element={<ProfileAccount />} />
        <Route path="preferences" element={<ProfilePreferences />} />
        <Route path="notifications" element={<ProfileNotifications />} />
      </Route>
    </Routes>,
    { path },
  )
}

describe('Profile', () => {
  it('has its sections as routes, and My services for small screens', () => {
    renderAt('/profile/preferences')
    const nav = screen.getByRole('navigation', { name: 'Profile sections' })
    const links = Array.from(nav.querySelectorAll('a')).map((a) => a.getAttribute('href'))
    expect(links).toEqual([
      '/profile',
      '/profile/notifications',
      '/profile/sessions',
      '/profile/preferences',
      '/services',
    ])
    expect(screen.getByRole('link', { name: 'Preferences' }).getAttribute('aria-current')).toBe(
      'page',
    )
  })

  it('switches single-key shortcuts off for this browser (WCAG 2.1.4)', () => {
    renderAt('/profile/preferences')
    const toggle = screen.getByRole('switch', { name: 'Single-key shortcuts' })
    expect(toggle.getAttribute('aria-checked')).toBe('true')
    fireEvent.click(toggle)
    expect(toggle.getAttribute('aria-checked')).toBe('false')
    expect(localStorage.getItem('starr.shortcuts')).toBe('off')
  })

  it('adds the email choices only once the list above is there (no layout shift)', () => {
    renderAt('/profile/notifications')
    expect(screen.getByRole('heading', { name: 'All notifications' })).toBeTruthy()
    expect(screen.queryByRole('heading', { name: 'By email' })).toBeNull()
  })

  it('shows the email choices once the list is there', async () => {
    vi.mocked(api.GET).mockImplementation(((path: string) =>
      path === '/api/v1/notifications'
        ? Promise.resolve(ok({ items: [], unread: 0, nextBefore: null }))
        : new Promise(() => {})) as unknown as typeof api.GET)
    renderAt('/profile/notifications')
    expect(await screen.findByRole('heading', { name: 'By email' })).toBeTruthy()
  })

  it('says which services sign devices out on a new password and which keep them', async () => {
    const svc = (name: string, passwordChangeSignsOut: boolean) => ({
      serviceId: name.length,
      name,
      state: 'ready',
      username: null,
      serverAddress: null,
      usesStarrPassword: true,
      passwordChangeSignsOut,
      acceptsPassword: true,
      lockedByStarr: false,
    })
    vi.mocked(api.GET).mockImplementation(((path: string) =>
      path === '/api/v1/me/services'
        ? Promise.resolve(ok({ services: [svc('Kino', true), svc('Shelf', false)] }))
        : path === '/api/v1/me'
          ? Promise.resolve(
              ok({ username: 'anna', displayName: 'Anna', email: null, entitlements: [] }),
            )
          : new Promise(() => {})) as unknown as typeof api.GET)
    renderAt('/profile')
    expect(
      await screen.findByText(
        'Your new password also goes to Kino. Every device signed in there is signed out and needs the new password.',
      ),
    ).toBeTruthy()
    expect(
      screen.getByText(
        'Your new password also goes to Shelf. Devices already signed in there stay signed in.',
      ),
    ).toBeTruthy()
  })

  it('lists the categories the server names', async () => {
    vi.mocked(api.GET).mockImplementation(((path: string) =>
      path === '/api/v1/me'
        ? Promise.resolve(
            ok({
              username: 'anna',
              displayName: 'Anna',
              email: 'anna@example.org',
              entitlements: [{ category: 'movies', enabled: true, requestMode: 'approval' }],
            }),
          )
        : new Promise(() => {})) as unknown as typeof api.GET)
    renderAt('/profile')
    expect(await screen.findByText('Movies')).toBeTruthy()
  })

  it('lets the member pick from the shipped languages, German among them', async () => {
    vi.mocked(api.GET).mockImplementation(((path: string) =>
      path === '/api/v1/me'
        ? Promise.resolve(
            ok({ username: 'anna', displayName: 'Anna', email: null, entitlements: [] }),
          )
        : new Promise(() => {})) as unknown as typeof api.GET)
    renderWithProviders(<ProfileAccount />, {
      me: { kind: 'member', username: 'anna', displayName: 'Anna', language: 'en' },
    })
    const select = await screen.findByRole('combobox', { name: 'Language' })
    const options = Array.from(select.querySelectorAll('option'))
    expect(options.map((o) => o.textContent)).toEqual(['English', 'Deutsch'])
  })
})

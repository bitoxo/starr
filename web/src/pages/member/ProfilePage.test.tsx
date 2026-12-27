import { fireEvent, screen, waitFor } from '@testing-library/react'

import { Route, Routes } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { api } from '@/api/client'
import { setShortcutsEnabled } from '@/components/shell/prefs'
import { docsLinks } from '@/test/docs'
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

  it('makes the phone header and menu solid on this device', () => {
    renderAt('/profile/preferences')
    const toggle = screen.getByRole('switch', { name: 'Less transparency' })
    expect(toggle.getAttribute('aria-checked')).toBe('false')
    fireEvent.click(toggle)
    expect(toggle.getAttribute('aria-checked')).toBe('true')
    expect(localStorage.getItem('starr.transparency')).toBe('less')
  })

  it('switches single-key shortcuts off for this browser (WCAG 2.1.4)', () => {
    renderAt('/profile/preferences')
    const toggle = screen.getByRole('switch', { name: 'Single-key shortcuts' })
    expect(toggle.getAttribute('aria-checked')).toBe('true')
    fireEvent.click(toggle)
    expect(toggle.getAttribute('aria-checked')).toBe('false')
    expect(localStorage.getItem('starr.shortcuts')).toBe('off')
  })

  it('keeps the chosen app on this device, apart for watching and listening', async () => {
    vi.mocked(api.GET).mockImplementation(((path: string) =>
      path === '/api/v1/me/apps'
        ? Promise.resolve(ok({ apps: ['tempus', 'infuse', 'emby_android'] }))
        : new Promise(() => {})) as unknown as typeof api.GET)
    renderAt('/profile/preferences')
    const watch = await screen.findByRole<HTMLSelectElement>('combobox', {
      name: 'Movies and series',
    })
    expect(watch.value).toBe('')
    expect(Array.from(watch.options).map((o) => o.text)).toEqual([
      'In the browser',
      'Infuse (iPhone, iPad, Mac)',
      'Emby (Android), not tested yet',
    ])
    fireEvent.change(watch, { target: { value: 'infuse' } })
    expect(watch.value).toBe('infuse')
    expect(localStorage.getItem('starr.app.watch')).toBe('infuse')
    // Infuse opens titles from its library only; that is said where it is chosen.
    expect(screen.getByText(/direct mode/)).toBeTruthy()
    expect(docsLinks()).toEqual(['/using-starr/#open-titles-in-your-own-app'])
    const listen = screen.getByRole<HTMLSelectElement>('combobox', { name: 'Music' })
    expect(listen.value).toBe('')
    fireEvent.change(watch, { target: { value: '' } })
    expect(localStorage.getItem('starr.app.watch')).toBeNull()
  })

  it('says whom the browser contacts, only while trailers play here', async () => {
    const answer = (trailersPlayHere: boolean) =>
      vi.mocked(api.GET).mockImplementation(((path: string) =>
        path === '/api/v1/me'
          ? Promise.resolve(
              ok({
                username: 'anna',
                displayName: 'Anna',
                email: null,
                entitlements: [],
                trailersPlayHere,
              }),
            )
          : new Promise(() => {})) as unknown as typeof api.GET)
    answer(false)
    const { unmount } = renderAt('/profile/preferences')
    await waitFor(() => expect(api.GET).toHaveBeenCalledWith('/api/v1/me'))
    expect(screen.queryByRole('heading', { name: 'Trailer' })).toBeNull()
    unmount()

    answer(true)
    renderAt('/profile/preferences')
    expect(await screen.findByRole('heading', { name: 'Trailer' })).toBeTruthy()
    expect(screen.getByText(/contacts YouTube and Google only when you start one/)).toBeTruthy()
    expect(screen.getByRole('link', { name: "Google's Privacy Policy" })).toBeTruthy()
  })

  it('offers no app where none works with the servers', async () => {
    vi.mocked(api.GET).mockImplementation((() =>
      Promise.resolve(ok({ apps: [] }))) as unknown as typeof api.GET)
    renderAt('/profile/preferences')
    await waitFor(() => expect(api.GET).toHaveBeenCalledWith('/api/v1/me/apps'))
    expect(screen.queryByRole('heading', { name: 'Your own apps' })).toBeNull()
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
    const svc = (name: string, passwordChangeSignsOut: boolean, acceptsPassword = true) => ({
      serviceId: name.length,
      name,
      state: 'ready',
      username: null,
      serverAddress: null,
      usesStarrPassword: true,
      passwordChangeSignsOut,
      acceptsPassword,
      lockedByStarr: false,
    })
    vi.mocked(api.GET).mockImplementation(((path: string) =>
      path === '/api/v1/me/services'
        ? Promise.resolve(
            ok({
              // Nothing is written to Attic now: no promise about it.
              services: [svc('Kino', true), svc('Shelf', false), svc('Attic', true, false)],
            }),
          )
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

  it('shows "Your allowance" only when a category has a quota', async () => {
    const profile = ok({ username: 'anna', displayName: 'Anna', email: null, entitlements: [] })
    const quotas = (list: unknown[]) =>
      vi
        .mocked(api.GET)
        .mockImplementation(((path: string) =>
          path === '/api/v1/me'
            ? Promise.resolve(profile)
            : path === '/api/v1/me/quotas'
              ? Promise.resolve(ok({ quotas: list }))
              : new Promise(() => {})) as unknown as typeof api.GET)
    quotas([])
    const { unmount } = renderWithProviders(<ProfileAccount />)
    expect(await screen.findByRole('heading', { name: 'What you can request' })).toBeTruthy()
    expect(screen.queryByRole('heading', { name: 'Your allowance' })).toBeNull()
    unmount()

    quotas([
      {
        category: 'series',
        limit: 5,
        days: 7,
        used: 3,
        nextFreeAt: null,
        requestMode: 'auto',
      },
    ])
    renderWithProviders(<ProfileAccount />)
    expect(await screen.findByRole('heading', { name: 'Your allowance' })).toBeTruthy()
    expect(screen.getByText('3 of 5 used in the last 7 days')).toBeTruthy()
  })
})

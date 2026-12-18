import { QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import i18n from 'i18next'
import { createMemoryRouter, RouterProvider } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { queryClient } from '@/api/queryClient'
import { ME_KEY } from '@/auth/session'
import { TooltipProvider } from '@/components/ui/tooltip'
import { applyLanguage, followSessionLanguage } from '@/lib/language'
import type { Bundle } from '@/locales'
import { routes } from '@/router'
import { fail, ok } from '@/test/render'

/*
 * The public pages on the app's own routes, in a German browser: which language they are shown in,
 * and which one a new member gets.
 */

const api = vi.hoisted(() => ({ POST: vi.fn(), GET: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const loadGerman = vi.hoisted(() => vi.fn<() => Promise<Bundle>>())
vi.mock('@/locales', async (original) => ({
  ...(await original<typeof import('@/locales')>()),
  loaders: { de: loadGerman },
}))

const german = async () => (await import('@/locales/de')).default

const EXPIRES = '2026-11-14T10:00:00Z'
const SIGNED_OUT = () => fail('auth.unauthenticated', 401)

/** Answers `auth/me` with `me`; every link is valid. */
function serve(me: () => unknown) {
  api.GET.mockImplementation((path: string) => {
    if (path === '/api/v1/auth/me') return Promise.resolve(me())
    if (path === '/api/v1/setup/state') return Promise.resolve(ok({ needsSetup: false }))
    if (path === '/api/v1/invitations/{token}') {
      return Promise.resolve(
        ok({ presetUsername: 'mia', presetEmail: 'mia@example.org', expiresAt: EXPIRES }),
      )
    }
    if (path === '/api/v1/password-tokens/{token}') {
      return Promise.resolve(ok({ expiresAt: EXPIRES }))
    }
    return new Promise(() => {})
  })
}

function open(path: string) {
  const router = createMemoryRouter(routes, { initialEntries: [path] })
  render(
    <QueryClientProvider client={queryClient}>
      <TooltipProvider>
        <RouterProvider router={router} />
      </TooltipProvider>
    </QueryClientProvider>,
  )
  return router
}

/** Fills in the invitation form shown and returns the `language` it sends. */
async function acceptedLanguage(password: string, confirm: string, submit: string) {
  // The answer does not matter here: the form stays.
  api.POST.mockResolvedValueOnce(fail('invitation.expired', 409))
  fireEvent.change(screen.getByLabelText(password), { target: { value: 'a long new password' } })
  fireEvent.change(screen.getByLabelText(confirm), { target: { value: 'a long new password' } })
  fireEvent.click(screen.getByRole('button', { name: submit }))
  await waitFor(() => expect(api.POST).toHaveBeenCalled())
  await screen.findByRole('alert')
  const [, request] = api.POST.mock.calls[0] as [string, { body: { language?: string } }]
  return request.body.language
}

describe('public pages in a German browser', () => {
  let stop: () => void

  beforeEach(() => {
    vi.spyOn(navigator, 'languages', 'get').mockReturnValue(['de-DE', 'en'])
    api.GET.mockReset()
    api.POST.mockReset()
    loadGerman.mockReset()
    loadGerman.mockImplementation(german)
    stop = followSessionLanguage(queryClient)
  })

  afterEach(async () => {
    stop()
    queryClient.clear()
    await act(() => applyLanguage('en'))
    i18n.removeResourceBundle('de', 'common')
    vi.restoreAllMocks()
  })

  it('shows an invitation in German and makes German the new member’s language', async () => {
    serve(SIGNED_OUT)
    open('/invite/inv-1')
    expect(await screen.findByLabelText('Passwort bestätigen')).toBeTruthy()
    expect(document.documentElement.lang).toBe('de')
    expect(await acceptedLanguage('Passwort', 'Passwort bestätigen', 'Konto anlegen')).toBe('de')
  })

  it.each(['/set-password/tok-1', '/login', '/forgot-password'])(
    'shows %s in German',
    async (path) => {
      serve(SIGNED_OUT)
      open(path)
      await waitFor(() => expect(document.documentElement.lang).toBe('de'))
    },
  )

  it('offers no invitation form before a slow German has arrived', async () => {
    let arrive: (bundle: Bundle) => void = () => {}
    loadGerman.mockReturnValue(new Promise((resolve) => (arrive = resolve)))
    serve(SIGNED_OUT)
    open('/invite/inv-1')
    await waitFor(() => expect(loadGerman).toHaveBeenCalled())
    await act(() => new Promise((resolve) => setTimeout(resolve, 50)))
    expect(screen.queryByRole('button')).toBeNull()
    const bundle = await german()
    act(() => arrive(bundle))
    expect(await screen.findByRole('button', { name: 'Konto anlegen' })).toBeTruthy()
  })

  it('stays in English and works when German cannot be loaded', async () => {
    loadGerman.mockRejectedValue(new Error('offline'))
    serve(SIGNED_OUT)
    open('/invite/inv-1')
    await screen.findByLabelText('Confirm password')
    expect(await acceptedLanguage('Password', 'Confirm password', 'Create account')).toBe('en')
  })

  it('uses the browser’s language when the session check fails', async () => {
    serve(() => fail('internal', 500))
    open('/invite/inv-1')
    expect(await screen.findByRole('button', { name: 'Konto anlegen' })).toBeTruthy()
  })

  it('keeps a signed-in person’s saved English, without loading German', async () => {
    const admin = { kind: 'admin', username: 'root', displayName: 'Root', language: 'en' }
    serve(() => ok(admin))
    open('/invite/inv-1')
    expect(await screen.findByLabelText('Confirm password')).toBeTruthy()
    expect(loadGerman).not.toHaveBeenCalled()
    // Looking at the link leaves the session as it was.
    expect(queryClient.getQueryData(ME_KEY)).toEqual(admin)
  })

  it('asks an admin with TOTP for the code after a set-password link ended their session', async () => {
    const admin = { kind: 'admin', username: 'root', displayName: 'Root', language: 'en' }
    let signedIn = true
    serve(() => (signedIn ? ok(admin) : SIGNED_OUT()))
    const router = open('/set-password/tok-1')
    const password = await screen.findByLabelText('Password')
    api.POST.mockImplementationOnce(() => {
      signedIn = false
      return Promise.resolve(ok({ pendingToken: 'pending-1' }, 202))
    })
    fireEvent.change(password, { target: { value: 'a long new password' } })
    fireEvent.change(screen.getByLabelText('Confirm password'), {
      target: { value: 'a long new password' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Save password' }))
    await waitFor(() => expect(router.state.location.pathname).not.toBe('/set-password/tok-1'))
    expect(router.state.location.pathname).toBe('/login')
    expect(await screen.findByLabelText(/code/i)).toBeTruthy()
  })
})

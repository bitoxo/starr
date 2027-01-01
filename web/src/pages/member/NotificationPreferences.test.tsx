import { fireEvent, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { NotificationPreferences as Prefs } from '@/api/notifications'
import { ok, renderWithProviders } from '@/test/render'

import { NotificationPreferences } from './NotificationPreferences'

const api = vi.hoisted(() => ({ GET: vi.fn(), PUT: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const REQUEST_KINDS = [
  'account_activate',
  'request_approved',
  'request_rejected',
  'request_revoked',
  'request_partially_available',
  'request_available',
  'request_failed',
] as const

function prefs(over: Partial<Prefs>): Prefs {
  return {
    kinds: [...REQUEST_KINDS],
    follows: [],
    email: [],
    emailAvailable: true,
    emailAddress: 'ben@example.org',
    ...over,
  }
}

describe('notification preferences', () => {
  beforeEach(() => {
    api.GET.mockReset()
    api.PUT.mockReset()
  })

  it('lists only the kinds the server offers: nothing of follows or the weekly cap', async () => {
    api.GET.mockResolvedValue(ok(prefs({})))
    renderWithProviders(<NotificationPreferences />)
    expect(await screen.findByText('Ready to watch or listen to')).toBeTruthy()
    expect(screen.getAllByRole('switch')).toHaveLength(REQUEST_KINDS.length)
    expect(document.body.textContent).not.toMatch(/scene|performer|studio|weekly|follow/i)
  })

  it('says nothing that is untrue for music and podcasts', async () => {
    api.GET.mockResolvedValue(ok(prefs({})))
    renderWithProviders(<NotificationPreferences />)
    expect(await screen.findByText('Partly ready')).toBeTruthy()
    expect(document.body.textContent).not.toMatch(/watch(?! or listen)|episode|season/i)
  })

  it('names only what the member can follow', async () => {
    api.GET.mockResolvedValue(
      ok(prefs({ kinds: ['follow_requested', ...REQUEST_KINDS], follows: ['series'] })),
    )
    renderWithProviders(<NotificationPreferences />)
    expect(await screen.findByText('New season you follow')).toBeTruthy()
    expect(document.body.textContent).not.toMatch(/album|artist/i)
  })

  it('names the weekly cap of a followed label for a music member', async () => {
    api.GET.mockResolvedValue(
      ok(
        prefs({
          kinds: ['follow_requested', 'follow_capped', ...REQUEST_KINDS],
          follows: ['music'],
        }),
      ),
    )
    renderWithProviders(<NotificationPreferences />)
    expect(await screen.findByText('More new releases than your weekly limit')).toBeTruthy()
    expect(screen.getByText(/A followed label has more new releases/)).toBeTruthy()
    expect(document.body.textContent).not.toMatch(/scene|performer|studio/i)
  })

  it('saves the offered kinds in display order', async () => {
    api.GET.mockResolvedValue(ok(prefs({ email: ['request_available'] })))
    api.PUT.mockResolvedValue(ok(prefs({ email: ['request_approved', 'request_available'] })))
    renderWithProviders(<NotificationPreferences />)
    fireEvent.click(await screen.findByRole('switch', { name: 'Email for: Approved' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/me/notification-preferences', {
        body: { email: ['request_approved', 'request_available'], announcements: false },
      }),
    )
  })

  it('explains why email is off instead of showing dead switches', async () => {
    api.GET.mockResolvedValue(ok(prefs({ emailAvailable: false })))
    renderWithProviders(<NotificationPreferences />)
    expect(await screen.findByText('Ready to watch or listen to')).toBeTruthy()
    expect(screen.queryAllByRole('switch')).toHaveLength(0)
    expect(screen.getByText(/This server doesn't send email at the moment/)).toBeTruthy()
    expect(screen.getByText(/Ask your admin to switch on email/)).toBeTruthy()
    // Each kind says where it shows up now.
    expect(screen.getAllByText('In the bell')).toHaveLength(REQUEST_KINDS.length)
  })

  it('names the missing address as the next step', async () => {
    api.GET.mockResolvedValue(ok(prefs({ emailAddress: null })))
    renderWithProviders(<NotificationPreferences />)
    expect(await screen.findByText(/Your account has no email address/)).toBeTruthy()
    expect(screen.queryAllByRole('switch')).toHaveLength(0)
  })
})

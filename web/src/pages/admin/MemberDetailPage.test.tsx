import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { CATEGORY_FLOWS, fail, ok, renderWithProviders } from '@/test/render'

import MemberDetailPage from './MemberDetailPage'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn(), PUT: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const ENTITLEMENTS = [
  { category: 'movies', enabled: true, requestMode: 'approval' },
  { category: 'series', enabled: false, requestMode: 'approval' },
  { category: 'music', enabled: false, requestMode: 'approval' },
  { category: 'adult', enabled: false, requestMode: 'approval' },
  { category: 'podcasts', enabled: false, requestMode: 'approval' },
  { category: 'audiobooks', enabled: false, requestMode: 'approval' },
]

const BEN = {
  id: 4,
  username: 'ben',
  displayName: 'Ben',
  email: 'ben@example.org',
  status: 'active',
  passwordSet: true,
  createdAt: '2026-11-01T08:00:00Z',
  entitlements: ENTITLEMENTS,
  sessions: [],
  adultSince: null,
  quotas: ['movies', 'series', 'music', 'adult', 'podcasts'].map((category) => ({
    category,
    mode: 'inherit',
    quota: null,
    categoryDefault: category === 'movies' ? { limit: 5, days: 7 } : null,
    used: category === 'movies' ? 3 : 0,
    nextFreeAt: null,
  })),
}

function show(member: object) {
  api.GET.mockImplementation((path: string) =>
    Promise.resolve(
      path === '/api/v1/members/{id}'
        ? ok(member)
        : path === '/api/v1/categories'
          ? ok(CATEGORY_FLOWS)
          : ok([]),
    ),
  )
  renderWithProviders(
    <Routes>
      <Route path="/admin/people/members/:id" element={<MemberDetailPage />} />
    </Routes>,
    { path: '/admin/people/members/4' },
  )
}

describe('Member detail', () => {
  beforeEach(() => vi.resetAllMocks())

  it('asks in operator-statement words before switching Private on', async () => {
    show(BEN)
    const save = await screen.findByRole('button', { name: 'Save entitlements' })
    expect(save).toHaveProperty('disabled', true)
    fireEvent.click(screen.getByRole('switch', { name: 'Private enabled' }))
    const dialog = await screen.findByRole('alertdialog', { name: 'Switch Private on for Ben?' })
    expect(dialog.textContent).toMatch(/only for adults who want it/)
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(
      screen.getByRole('switch', { name: 'Private enabled' }).getAttribute('aria-checked'),
    ).toBe('false')
    expect(save).toHaveProperty('disabled', true)

    fireEvent.click(screen.getByRole('switch', { name: 'Private enabled' }))
    fireEvent.click(
      within(await screen.findByRole('alertdialog')).getByRole('button', {
        name: 'Switch on for this member',
      }),
    )
    await waitFor(() => expect(save).toHaveProperty('disabled', false))
  })

  it('grants podcasts and audiobooks without a request mode', async () => {
    show(BEN)
    const save = await screen.findByRole('button', { name: 'Save entitlements' })
    expect(await screen.findByRole('radiogroup', { name: /Movies/ })).toBeTruthy()
    for (const name of ['Podcasts', 'Audiobooks']) {
      expect(screen.getByRole('switch', { name: `${name} enabled` })).toBeTruthy()
      expect(screen.queryByRole('radiogroup', { name: new RegExp(name) })).toBeNull()
    }
    expect(screen.getByRole('radiogroup', { name: /Movies/ })).toBeTruthy()
    fireEvent.click(screen.getByRole('switch', { name: 'Podcasts enabled' }))
    await waitFor(() => expect(save).toHaveProperty('disabled', false))
  })

  it('says since when Private is on', async () => {
    const on = ENTITLEMENTS.map((e) => (e.category === 'adult' ? { ...e, enabled: true } : e))
    show({ ...BEN, entitlements: on, adultSince: '2026-11-03T10:00:00Z' })
    expect(await screen.findByText('On since Nov 3, 2026.')).toBeTruthy()
  })

  it('confirms before suspending', async () => {
    api.POST.mockResolvedValue(ok({ ...BEN, status: 'suspended' }))
    show(BEN)
    fireEvent.click(await screen.findByRole('button', { name: 'Suspend' }))
    expect(api.POST).not.toHaveBeenCalled()
    const dialog = await screen.findByRole('alertdialog', { name: 'Suspend Ben?' })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Suspend' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/members/{id}/suspend', {
        params: { path: { id: 4 } },
      }),
    )
  })

  it('describes reactivation for a suspended member, not suspension', async () => {
    show({ ...BEN, status: 'suspended' })
    expect(await screen.findByRole('button', { name: 'Reactivate' })).toBeTruthy()
    expect(screen.getByText(/Lets them sign in again/)).toBeTruthy()
    expect(screen.queryByText(/Signs them out everywhere/)).toBeNull()
  })

  it('overrides the category quota for the member', async () => {
    show(BEN)
    const section = (await screen.findByRole('heading', { name: 'Request quotas' })).closest(
      'section',
    )!
    const movies = within(section).getByRole('combobox', { name: 'Movies quota' })
    expect((movies as HTMLSelectElement).value).toBe('inherit')
    expect(
      within(movies).getByRole('option', { name: 'Category default (5 per 7 days)' }),
    ).toBeTruthy()
    expect(within(section).getByText('3 of 5 used in the last 7 days')).toBeTruthy()
    const series = within(section).getByRole('combobox', { name: 'Series quota' })
    expect(
      within(series).getByRole('option', { name: 'Category default (unlimited)' }),
    ).toBeTruthy()
    expect(within(section).queryByRole('combobox', { name: 'Audiobooks quota' })).toBeNull()

    const save = within(section).getByRole('button', { name: 'Save quotas' })
    expect(save).toHaveProperty('disabled', true)
    fireEvent.change(movies, { target: { value: 'unlimited' } })
    fireEvent.change(series, { target: { value: 'limited' } })
    api.PUT.mockResolvedValue(ok(BEN))
    fireEvent.click(save)
    await waitFor(() => expect(api.PUT).toHaveBeenCalledTimes(2))
    expect(api.PUT).toHaveBeenCalledWith('/api/v1/members/{id}/quotas/{category}', {
      params: { path: { id: 4, category: 'movies' } },
      body: { mode: 'unlimited', quota: null },
    })
    expect(api.PUT).toHaveBeenCalledWith('/api/v1/members/{id}/quotas/{category}', {
      params: { path: { id: 4, category: 'series' } },
      body: { mode: 'limited', quota: { limit: 5, days: 7 } },
    })
  })

  it('keeps the edits not saved when saving fails', async () => {
    show(BEN)
    const section = (await screen.findByRole('heading', { name: 'Request quotas' })).closest(
      'section',
    )!
    fireEvent.change(within(section).getByRole('combobox', { name: 'Movies quota' }), {
      target: { value: 'unlimited' },
    })
    fireEvent.change(within(section).getByRole('combobox', { name: 'Series quota' }), {
      target: { value: 'limited' },
    })
    fireEvent.change(within(section).getByRole('spinbutton', { name: 'Series quota: requests' }), {
      target: { value: '9' },
    })
    api.PUT.mockResolvedValueOnce(
      ok({
        ...BEN,
        quotas: BEN.quotas.map((q) => (q.category === 'movies' ? { ...q, mode: 'unlimited' } : q)),
      }),
    )
    api.PUT.mockResolvedValueOnce(fail('internal', 500))
    fireEvent.click(within(section).getByRole('button', { name: 'Save quotas' }))
    await waitFor(() => expect(api.PUT).toHaveBeenCalledTimes(2))
    await waitFor(() =>
      expect(
        (
          within(section).getByRole('spinbutton', {
            name: 'Series quota: requests',
          }) as HTMLInputElement
        ).value,
      ).toBe('9'),
    )
    expect(
      (within(section).getByRole('combobox', { name: 'Movies quota' }) as HTMLSelectElement).value,
    ).toBe('unlimited')
    expect(within(section).getByRole('button', { name: 'Save quotas' })).toHaveProperty(
      'disabled',
      false,
    )
  })
})

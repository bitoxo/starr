import { screen, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { fail, ok, renderWithProviders } from '@/test/render'

import SettingsOverviewPage from './SettingsOverviewPage'

const api = vi.hoisted(() => ({ GET: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const category = (name: string, patch: object) => ({
  category: name,
  enabled: true,
  requestFlow: true,
  requestsReady: true,
  catalogFlow: true,
  discoverReady: true,
  ...patch,
})

describe('SettingsOverviewPage', () => {
  beforeEach(() => api.GET.mockReset())

  it('leads to every category, with how it is, and to what is about Starr itself', async () => {
    api.GET.mockResolvedValue(
      ok([
        category('movies', {}),
        category('music', { requestsReady: false }),
        // On, but members see nothing in Discover yet.
        category('series', { discoverReady: false }),
        category('adult', { catalogFlow: false }),
        category('podcasts', { enabled: false, requestFlow: false }),
      ]),
    )
    renderWithProviders(<SettingsOverviewPage />, { path: '/admin/media/categories' })
    const entry = async (name: RegExp) => await screen.findByRole('link', { name })
    expect(within(await entry(/^Movies/)).getByText('On')).toBeTruthy()
    expect(within(await entry(/^Music/)).getByText('Requests closed')).toBeTruthy()
    expect(within(await entry(/^Series/)).getByText('Not finished')).toBeTruthy()
    expect(within(await entry(/^Private/)).getByText('Not finished')).toBeTruthy()
    expect(within(await entry(/^Podcasts/)).getByText('Off')).toBeTruthy()
    expect(screen.getAllByRole('link').map((link) => link.getAttribute('href'))).toEqual([
      '/admin/media/categories/movies',
      '/admin/media/categories/music',
      '/admin/media/categories/series',
      '/admin/media/categories/adult',
      '/admin/media/categories/podcasts',
      '/admin/system/notifications',
      '/admin/system/security',
      '/admin/system/runs',
      '/admin/system/about',
    ])
  })

  it('still leads to the rest when the categories cannot be read', async () => {
    api.GET.mockResolvedValue(fail('internal', 500))
    renderWithProviders(<SettingsOverviewPage />, { path: '/admin/media/categories' })
    expect(await screen.findByText(/could not be loaded/)).toBeTruthy()
    expect(screen.getByRole('link', { name: /^About/ })).toBeTruthy()
  })
})

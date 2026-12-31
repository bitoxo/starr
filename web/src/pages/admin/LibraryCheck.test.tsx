import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { Consumer } from '@/api/categories'
import { Toaster } from '@/components/ui/sonner'
import { ok, renderWithProviders } from '@/test/render'

import { LibraryCheck } from './LibraryCheck'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

type Scans = NonNullable<Consumer['scans']>

const NAVIDROME = 7

function serve(
  { readAt = null, scans }: { readAt?: string | null; scans?: Partial<Scans> } = {},
  wishlist = true,
) {
  api.GET.mockImplementation((path: string) => {
    if (path === '/api/v1/admin/attention') return Promise.resolve(ok({ wishlist, items: [] }))
    if (path === '/api/v1/categories') {
      const server = {
        id: 1,
        serviceId: NAVIDROME,
        serviceName: 'Navidrome',
        adapterType: 'navidrome',
        libraries: [],
        libraryReadAt: readAt,
        scans: scans && { on: true, paused: false, stage: 'idle', ...scans },
      }
      return Promise.resolve(ok([{ category: 'music', consumers: [server] }]))
    }
    throw new Error(`unexpected GET ${path}`)
  })
}

const render = (serviceId = NAVIDROME) =>
  renderWithProviders(
    <>
      <LibraryCheck serviceId={serviceId} />
      <Toaster />
    </>,
  )
const NAME = 'Check library: Navidrome'

describe('LibraryCheck', () => {
  beforeEach(() => {
    api.GET.mockReset()
    api.POST.mockReset()
  })

  it('reads the library once at a time, and says why it did not work', async () => {
    serve({ readAt: '2026-11-01T12:00:00Z' })
    const lists = api.GET.getMockImplementation()!
    let state = 'running'
    api.GET.mockImplementation((path: string) => {
      if (path === '/api/v1/runs') {
        const run = { id: 107, state, finishedAt: '2026-11-05T12:00:00Z', expectation: 'unmet' }
        return Promise.resolve(ok({ runs: [run] }))
      }
      if (path === '/api/v1/runs/{id}') {
        const items = [{ target: 'Navidrome', outcome: 'failed', code: 'transient' }]
        return Promise.resolve(ok({ state, report: { items } }))
      }
      return lists(path) as unknown
    })
    api.POST.mockResolvedValue(ok({ jobId: 107 }))
    render()
    const button = await screen.findByRole('button', { name: NAME })
    expect(screen.getByText(/^Library last read/).getAttribute('datetime')).toBe(
      '2026-11-01T12:00:00Z',
    )
    fireEvent.click(button)
    await waitFor(() => expect(button.getAttribute('aria-busy')).toBe('true'))
    fireEvent.click(button)
    expect(api.POST.mock.calls).toEqual([
      ['/api/v1/services/{id}/library-check', { params: { path: { id: NAVIDROME } } }],
    ])
    state = 'succeeded'
    await waitFor(() => expect(button.getAttribute('aria-busy')).toBeNull(), { timeout: 3000 })
    // On the page, not in a message that goes away: Starr knows no more than before.
    const told = within(await screen.findByRole('alert'))
    expect(told.getByText(/^Navidrome couldn't be read\. Starr could not reach/)).toBeTruthy()
    // The next press begins anew.
    state = 'running'
    fireEvent.click(button)
    await waitFor(() => expect(screen.queryByText(/couldn't be read/)).toBeNull())
  })

  it('says it when Starr could not even ask', async () => {
    serve()
    api.POST.mockRejectedValue(new Error('gone'))
    render()
    const button = await screen.findByRole('button', { name: NAME })
    expect(screen.getByText('Library not read yet')).toBeTruthy()
    fireEvent.click(button)
    expect(await screen.findByRole('listitem')).toBeTruthy()
    expect(button.getAttribute('aria-busy')).toBeNull()
  })

  it.each([
    [{ stage: 'running' as const }, /^Navidrome is scanning/],
    [{ stage: 'wanted' as const }, /^Navidrome was read as it is/],
    [{ error: 'rejected' }, /^Navidrome didn't scan\./],
  ])('says how the scan is going: %o', async (scans, text) => {
    serve({ scans })
    render()
    expect(await screen.findByText(text)).toBeTruthy()
  })

  it('says nothing of a scan nobody asks for any more', async () => {
    serve({ scans: { on: false, error: 'rejected' } })
    render()
    await screen.findByRole('button', { name: NAME })
    expect(screen.queryByText(/didn't scan/)).toBeNull()
  })

  it('is at music servers only, and only while Starr waits for albums', async () => {
    serve()
    const other = render(8)
    await waitFor(() => expect(api.GET).toHaveBeenCalledWith('/api/v1/categories'))
    expect(screen.queryByRole('button', { name: /^Check library/ })).toBeNull()
    other.unmount()
    serve({}, false)
    render()
    await waitFor(() => expect(api.GET).toHaveBeenCalledWith('/api/v1/admin/attention'))
    expect(screen.queryByRole('button', { name: /^Check library/ })).toBeNull()
  })
})

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { docsLinks } from '@/test/docs'
import { nothingAt, ok, renderWithProviders } from '@/test/render'

import { OwnMusic } from './OwnMusic'

const api = vi.hoisted(() => ({
  GET: vi.fn(),
  POST: vi.fn(),
  PUT: vi.fn(),
  PATCH: vi.fn(),
  DELETE: vi.fn(),
}))
vi.mock('@/api/client', () => ({ api }))

const WISHLIST_SOURCE = {
  id: 21,
  serviceId: 20,
  serviceName: 'Starr wishlist',
  adapterType: 'wishlist',
}
const LIDARR_SOURCE = { id: 22, serviceId: 5, serviceName: 'Lidarr', adapterType: 'lidarr' }

beforeEach(() => {
  for (const mock of Object.values(api)) mock.mockReset()
})

describe('Services: get and sort music', () => {
  const SERVICES = '/api/v1/admin/acquisition-services'
  const service = (id: number, name: string, patch: object = {}) => ({
    id,
    name,
    role: 'adapter',
    state: 'connected',
    keyCreatedAt: '2026-12-01T10:00:00Z',
    lastUsedAt: '2026-12-02T10:00:00Z',
    orders: 0,
    ...patch,
  })
  const serve = (source: unknown, services: unknown[] | null, enabled = true) =>
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(
        path === SERVICES && !services
          ? { data: undefined, error: { code: 'internal' }, response: { status: 500 } }
          : ok(
              path === SERVICES
                ? services
                : path === `${SERVICES}/quality`
                  ? { quality: 'best' }
                  : path === '/api/v1/categories'
                    ? [{ category: 'music', enabled, catalogs: [], consumers: [], source }]
                    : nothingAt(path),
            ),
      ),
    )
  const show = () => renderWithProviders(<OwnMusic />, { path: '/admin/media/services' })
  /** What was answered is drawn. */
  const settled = () => act(() => new Promise((done) => setTimeout(done, 20)))
  const section = async () =>
    within(await screen.findByRole('region', { name: 'Services you run' }))
  const row = async (name: string) => within((await section()).getByRole('listitem', { name }))
  const choose = async (name: string, action: string) => {
    const more = (await row(name)).getByRole('button', { name: `More for ${name}` })
    fireEvent.keyDown(more, { key: 'Enter' })
    fireEvent.click(await screen.findByRole('menuitem', { name: action }))
  }

  it('adds one by name and shows its key once', async () => {
    serve(WISHLIST_SOURCE, [])
    api.POST.mockResolvedValue(ok({ id: 1, key: 'one-time-key' }))
    show()
    expect((await section()).queryByText(/acquisition\/wanted/)).toBeNull()
    fireEvent.click((await section()).getByRole('button', { name: 'Connect your own service' }))
    const ask = within(await screen.findByRole('dialog'))
    fireEvent.click(ask.getByRole('button', { name: 'Create key' }))
    expect(api.POST).not.toHaveBeenCalled()
    fireEvent.change(ask.getByRole('textbox', { name: /Name/ }), { target: { value: ' First ' } })
    fireEvent.click(ask.getByRole('button', { name: 'Create key' }))
    expect(await screen.findByText('one-time-key')).toBeTruthy()
    expect(api.POST).toHaveBeenCalledWith(SERVICES, { body: { name: 'First', role: 'adapter' } })
    expect(screen.getByText(/\/api\/v1\/acquisition\/wanted$/)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))
    await waitFor(() => expect(document.body.textContent).not.toContain('one-time-key'))
  })

  it('shows how each one is, and the address at any time', async () => {
    serve(WISHLIST_SOURCE, [
      service(1, 'First', { orders: 2, version: '1.4' }),
      service(2, 'Second', { state: 'attention', message: '<b>login</b> expired' }),
    ])
    show()
    const first = await row('First')
    expect(first.getByText('Connected')).toBeTruthy()
    expect(first.getByText(/Last call .* · 2 albums · Version 1\.4/)).toBeTruthy()
    const second = await row('Second')
    expect(second.getByText('Needs attention')).toBeTruthy()
    expect(second.getByText('<b>login</b> expired')).toBeTruthy()
    expect((await section()).getByText(/\/api\/v1\/acquisition\/wanted$/)).toBeTruthy()
  })

  it('puts them in another order', async () => {
    serve(WISHLIST_SOURCE, [service(1, 'First'), service(2, 'Second'), service(3, 'Third')])
    api.PUT.mockResolvedValue(ok(undefined))
    show()
    const up = (await row('First')).getByRole<HTMLButtonElement>('button', {
      name: 'Move First up',
    })
    expect(up.disabled).toBe(true)
    fireEvent.click((await row('Third')).getByRole('button', { name: 'Move Third up' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith(`${SERVICES}/order`, { body: { ids: [1, 3, 2] } }),
    )
  })

  it('pauses at once and asks before it removes', async () => {
    serve(WISHLIST_SOURCE, [service(1, 'First')])
    api.PATCH.mockResolvedValue(ok(undefined))
    api.DELETE.mockResolvedValue(ok(undefined))
    show()
    const params = { path: { id: 1 } }
    await choose('First', 'Pause')
    await waitFor(() =>
      expect(api.PATCH).toHaveBeenCalledWith(`${SERVICES}/{id}`, {
        params,
        body: { paused: true },
      }),
    )
    await choose('First', 'Remove')
    const confirm = within(await screen.findByRole('alertdialog'))
    expect(api.DELETE).not.toHaveBeenCalled()
    fireEvent.click(confirm.getByRole('button', { name: 'Remove' }))
    await waitFor(() => expect(api.DELETE).toHaveBeenCalledWith(`${SERVICES}/{id}`, { params }))
  })

  it('says so when it cannot tell which there are', async () => {
    serve(WISHLIST_SOURCE, null)
    show()
    expect(await screen.findByText(/can't say right now/)).toBeTruthy()
    serve(WISHLIST_SOURCE, [service(1, 'First')])
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }))
    expect((await row('First')).getByText('Connected')).toBeTruthy()
  })

  it('is absent for who gets music by Lidarr, but a service that is left stays removable', async () => {
    serve(LIDARR_SOURCE, [])
    const first = show()
    await waitFor(() => expect(api.GET).toHaveBeenCalledWith(SERVICES))
    await settled()
    expect(screen.queryByRole('region', { name: 'Get and sort music' })).toBeNull()
    first.unmount()

    serve(LIDARR_SOURCE, [service(1, 'First')])
    show()
    expect((await section()).getByText(/still get the albums that are left/)).toBeTruthy()
    expect(docsLinks().filter((page) => page === '/own-service/')).toHaveLength(1)
    expect((await row('First')).getByRole('button', { name: 'More for First' })).toBeTruthy()
    // They still go by it, and music's own settings show Lidarr's.
    expect((await section()).getByRole('combobox', { name: 'Quality' })).toBeTruthy()
    expect(screen.queryByRole('region', { name: 'Sorter' })).toBeNull()
  })

  it('has the quality only where music is set up', async () => {
    serve(WISHLIST_SOURCE, [service(1, 'First')])
    show()
    await row('First')
    expect(screen.queryByRole('combobox', { name: 'Quality' })).toBeNull()
  })

  it('says where to begin while nobody brings the albums', async () => {
    serve(null, [])
    show()
    const link = await screen.findByRole('link', { name: 'Open music settings' })
    expect(link.getAttribute('href')).toBe('/admin/media/categories/music')
    expect(screen.queryByRole('region', { name: 'Services you run' })).toBeNull()
  })

  it('says nothing about music nobody offers', async () => {
    serve(null, [], false)
    show()
    await waitFor(() => expect(api.GET).toHaveBeenCalledWith(SERVICES))
    await settled()
    expect(screen.queryByText('Get and sort music')).toBeNull()
  })

  describe("Starr's sorter", () => {
    const sorter = (patch: object = {}) => service(9, 'My tagger', { role: 'sorter', ...patch })
    const block = async () => within(await screen.findByRole('region', { name: 'Sorter' }))

    it('is a part of its own, not one of the services', async () => {
      serve(WISHLIST_SOURCE, [sorter()])
      show()
      expect((await block()).getByText('Running')).toBeTruthy()
      expect(screen.queryByText('My tagger')).toBeNull()
      const services = await section()
      expect(services.queryByRole('listitem')).toBeNull()
      // Without a service there is nothing to tell a quality or an address.
      expect(services.queryByRole('combobox')).toBeNull()
      expect(services.queryByText(/acquisition\/wanted/)).toBeNull()
    })

    it('is set up here with a key shown once', async () => {
      serve(WISHLIST_SOURCE, [])
      api.POST.mockResolvedValue(ok({ id: 9, key: 'one-time-key' }))
      show()
      expect((await block()).getByText('Not set up')).toBeTruthy()
      // That both are optional is said once, above them.
      expect(screen.getAllByText(/^Starr keeps the list.*Both are optional/)).toHaveLength(1)
      expect(docsLinks().filter((page) => page.includes('lidarr'))).toEqual([])
      fireEvent.click((await block()).getByRole('button', { name: 'Set up the sorter' }))
      const ask = within(await screen.findByRole('alertdialog'))
      expect(ask.getByText(/delivered albums wait for the sorter/)).toBeTruthy()
      expect(api.POST).not.toHaveBeenCalled()
      fireEvent.click(ask.getByRole('button', { name: 'Create key' }))
      expect(await screen.findByText('one-time-key')).toBeTruthy()
      expect(api.POST).toHaveBeenCalledWith(SERVICES, {
        body: { name: 'Sorter', role: 'sorter' },
      })
      // Where its container finds Starr, not the list the other services read.
      expect(screen.getByText('http://starr:7979')).toBeTruthy()
      fireEvent.click(screen.getByRole('button', { name: 'Done' }))
      await waitFor(() => expect(document.body.textContent).not.toContain('one-time-key'))
    })

    it('takes another name when a service has its own', async () => {
      serve(WISHLIST_SOURCE, [service(1, 'sorter')])
      api.POST.mockResolvedValue(ok({ id: 9, key: 'one-time-key' }))
      show()
      fireEvent.click((await block()).getByRole('button', { name: 'Set up the sorter' }))
      fireEvent.click(await screen.findByRole('button', { name: 'Create key' }))
      await waitFor(() =>
        expect(api.POST).toHaveBeenCalledWith(SERVICES, {
          body: { name: 'Starr Sorter', role: 'sorter' },
        }),
      )
    })

    it.each([
      ['new', 'Waiting for its first call', /Now start its container/, true],
      ['connected', 'Running', /Last call .* · 2 albums not finished yet · Version 1\.4/, false],
      ['silent', 'Silent', /Check that its container is running/, true],
      ['paused', 'Paused', /wait until you resume it/, false],
      ['attention', 'Needs attention', /“<b>\/music<\/b> is not mounted”/, false],
    ])('says how it is: %s', async (state, chip, text, address) => {
      serve(WISHLIST_SOURCE, [
        sorter({
          state,
          orders: 2,
          version: '1.4',
          ...(state === 'new' && { lastUsedAt: null }),
          ...(state === 'attention' && { message: '<b>/music</b> is not mounted' }),
        }),
      ])
      show()
      const now = await block()
      expect(now.getByText(chip)).toBeTruthy()
      expect(now.getByText(text)).toBeTruthy()
      expect(now.queryByText('http://starr:7979') !== null).toBe(address)
      expect(now.queryByRole('button', { name: /set up/i })).toBeNull()
    })

    it('is paused, resumed and removed here, and gets a new key', async () => {
      serve(WISHLIST_SOURCE, [sorter({ state: 'paused' })])
      api.PATCH.mockResolvedValue(ok(undefined))
      api.DELETE.mockResolvedValue(ok(undefined))
      api.POST.mockResolvedValue(ok({ id: 9, key: 'another-key' }))
      show()
      const params = { path: { id: 9 } }
      fireEvent.click((await block()).getByRole('button', { name: 'Resume' }))
      await waitFor(() =>
        expect(api.PATCH).toHaveBeenCalledWith(`${SERVICES}/{id}`, {
          params,
          body: { paused: false },
        }),
      )
      fireEvent.click((await block()).getByRole('button', { name: 'New key' }))
      const replace = within(await screen.findByRole('alertdialog'))
      fireEvent.click(replace.getByRole('button', { name: 'New key' }))
      expect(await screen.findByText('another-key')).toBeTruthy()
      expect(api.POST).toHaveBeenCalledWith(`${SERVICES}/{id}/key`, { params })
      fireEvent.click(screen.getByRole('button', { name: 'Done' }))
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
      fireEvent.click((await block()).getByRole('button', { name: 'Remove' }))
      const confirm = within(await screen.findByRole('alertdialog'))
      expect(api.DELETE).not.toHaveBeenCalled()
      fireEvent.click(confirm.getByRole('button', { name: 'Remove' }))
      await waitFor(() => expect(api.DELETE).toHaveBeenCalledWith(`${SERVICES}/{id}`, { params }))
    })

    it('stays in its place when nobody knows how it is', async () => {
      serve(WISHLIST_SOURCE, null)
      show()
      expect((await block()).getByText('Not known')).toBeTruthy()
      expect((await block()).queryByRole('button')).toBeNull()
    })

    it('asks who it is first, and says why it got no key', async () => {
      serve(WISHLIST_SOURCE, [])
      const refusal = (code: string, status: number) => ({
        data: undefined,
        error: { code },
        response: new Response(null, { status }),
      })
      let elevated = false
      api.POST.mockImplementation((path: string) => {
        if (path === '/api/v1/auth/elevate') {
          elevated = true
          return Promise.resolve(ok({}))
        }
        return Promise.resolve(
          elevated
            ? refusal('acquisition.sorter_taken', 409)
            : refusal('auth.elevation_required', 403),
        )
      })
      show()
      fireEvent.click((await block()).getByRole('button', { name: 'Set up the sorter' }))
      fireEvent.click(await screen.findByRole('button', { name: 'Create key' }))
      const password = await screen.findByLabelText(/password/i)
      fireEvent.change(password, { target: { value: 'secret' } })
      fireEvent.submit(password.closest('form')!)
      await waitFor(() =>
        expect(api.POST.mock.calls.filter(([path]) => path === SERVICES)).toHaveLength(2),
      )
      expect(screen.queryByText('The key for the sorter')).toBeNull()
      expect((await block()).getByText('Not set up')).toBeTruthy()
    })

    it('keeps a new key on show when reading the services fails after it', async () => {
      serve(LIDARR_SOURCE, [sorter()])
      api.POST.mockImplementation(() => {
        serve(LIDARR_SOURCE, null)
        return Promise.resolve(ok({ id: 9, key: 'another-key' }))
      })
      const { client } = show()
      fireEvent.click((await block()).getByRole('button', { name: 'New key' }))
      const ask = within(await screen.findByRole('alertdialog'))
      fireEvent.click(ask.getByRole('button', { name: 'New key' }))
      expect(await screen.findByText('another-key')).toBeTruthy()
      await waitFor(() =>
        expect(client.getQueryState(['acquisition-services'])?.status).toBe('error'),
      )
      expect(screen.getByText('another-key')).toBeTruthy()
    })

    it('stays removable while Lidarr is the source again', async () => {
      serve(LIDARR_SOURCE, [sorter()])
      show()
      expect((await block()).getByText(/still finishes the albums/)).toBeTruthy()
      expect((await block()).getByRole('button', { name: 'Remove' })).toBeTruthy()
      expect(screen.queryByRole('region', { name: 'Services you run' })).toBeNull()
    })
  })
})

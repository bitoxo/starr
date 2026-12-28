import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { Consumer } from '@/api/categories'
import type { WishlistAlbum } from '@/api/requests'
import { Toaster } from '@/components/ui/sonner'
import { docsLinks } from '@/test/docs'
import { ok, renderWithProviders } from '@/test/render'

import WishlistPage from './WishlistPage'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const mia = { id: 1, username: 'mia', displayName: 'Mia' }
const noah = { id: 2, username: 'noah', displayName: 'Noah' }

function album(id: number, title: string, over: Partial<WishlistAlbum> = {}): WishlistAlbum {
  return {
    id,
    artist: 'The Placeholders',
    title,
    cover: null,
    primaryType: 'album',
    secondaryTypes: [],
    releaseDate: '1997-05-21',
    released: true,
    state: 'submitted',
    since: '2026-11-01T12:00:00Z',
    requests: [{ id: 10 + id, member: mia, otherAlbums: 0 }],
    notRecognised: false,
    needsAttention: false,
    musicbrainzUrl: `https://musicbrainz.org/release-group/${id}`,
    ...over,
  }
}

type Scans = NonNullable<Consumer['scans']>

const server = (
  serviceId: number,
  serviceName: string,
  libraryReadAt: string | null,
  scans?: Partial<Scans>,
) => ({
  id: serviceId,
  serviceId,
  serviceName,
  adapterType: 'navidrome',
  libraries: [],
  libraryReadAt,
  scans: scans && { on: true, paused: false, stage: 'idle', ...scans },
})

function serve(
  albums: WishlistAlbum[],
  adapterType = 'wishlist',
  consumers: ReturnType<typeof server>[] = [],
) {
  api.GET.mockImplementation((path: string) => {
    if (path === '/api/v1/admin/wishlist') return Promise.resolve(ok(albums))
    if (path === '/api/v1/categories')
      return Promise.resolve(ok([{ category: 'music', source: { adapterType }, consumers }]))
    throw new Error(`unexpected GET ${path}`)
  })
}

const render = (path = '/admin/wishlist') => renderWithProviders(<WishlistPage />, { path })
const row = (title: string) => within(screen.getByText(title).closest('tr') as HTMLElement)

describe('WishlistPage', () => {
  beforeEach(() => {
    api.GET.mockReset()
    api.POST.mockReset()
    api.DELETE.mockReset()
  })

  it('shows what is on the list, for whom, and where to look it up', async () => {
    serve([
      album(1, 'First Light'),
      album(2, 'Still to Come', {
        primaryType: 'ep',
        secondaryTypes: ['live'],
        releaseDate: '2099-01-01',
        releaseDatePrecision: 'year',
        released: false,
        state: 'partially_available',
        tracks: { have: 11, total: 12 },
        requests: [
          { id: 12, member: mia, otherAlbums: 0 },
          { id: 13, member: noah, otherAlbums: 0 },
        ],
      }),
    ])
    render()
    await screen.findByText('First Light')
    const first = row('First Light')
    expect(first.getByText('The Placeholders')).toBeTruthy()
    expect(first.getByText('May 21, 1997')).toBeTruthy()
    expect(first.getByText('On the list')).toBeTruthy()
    expect(
      first.getByRole('link', { name: /First Light at MusicBrainz/ }).getAttribute('href'),
    ).toBe('https://musicbrainz.org/release-group/1')
    const second = row('Still to Come')
    expect(second.getByText('EP · Live')).toBeTruthy()
    // Only the year is known: no made-up day.
    expect(second.getByText('2099')).toBeTruthy()
    expect(second.getByText('11 of 12 tracks')).toBeTruthy()
    expect(second.getByText('Mia')).toBeTruthy()
    expect(second.getByText('Noah')).toBeTruthy()
    expect(document.body.textContent).not.toMatch(/Searching|Downloading/)
  })

  it('filters by what is out and what is not, in the URL', async () => {
    serve([album(1, 'First Light'), album(2, 'Still to Come', { released: false })])
    render('/admin/wishlist?show=upcoming')
    expect(await screen.findByText('Still to Come')).toBeTruthy()
    expect(screen.queryByText('First Light')).toBeNull()
    fireEvent.click(screen.getByRole('radio', { name: 'Released' }))
    expect(await screen.findByText('First Light')).toBeTruthy()
    expect(screen.queryByText('Still to Come')).toBeNull()
  })

  it('revokes every request for an album and names the other albums that go with them', async () => {
    serve([
      album(1, 'First Light', {
        requests: [
          { id: 11, member: mia, otherAlbums: 2 },
          { id: 12, member: noah, otherAlbums: 0 },
        ],
      }),
    ])
    api.POST.mockResolvedValue(ok({ revoked: [11, 12], skipped: [] }))
    render()
    fireEvent.click(
      await screen.findByRole('button', { name: 'Revoke the requests for First Light' }),
    )
    const dialog = within(await screen.findByRole('dialog'))
    expect(dialog.getByText(/These requests also cover other albums/)).toBeTruthy()
    expect(dialog.queryByText(/download|monitoring/)).toBeNull()
    fireEvent.change(dialog.getByRole('textbox'), { target: { value: 'Not this one' } })
    fireEvent.click(dialog.getByRole('button', { name: 'Revoke 2 requests' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/requests/revoke', {
        body: {
          requests: [
            { id: 11, memberId: 1 },
            { id: 12, memberId: 2 },
          ],
          reason: 'Not this one',
        },
      }),
    )
  })

  it('says when music has another source, whose requests do not come here', async () => {
    serve([album(1, 'First Light')], 'lidarr')
    render()
    expect(await screen.findByText(/isn't the source for music/)).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Open the music category' }).getAttribute('href')).toBe(
      '/admin/media/categories/music',
    )
  })

  it('has an empty state', async () => {
    serve([])
    render()
    expect(await screen.findByText(/Nothing on the list/)).toBeTruthy()
    expect(screen.queryByText(/isn't the source/)).toBeNull()
  })

  it('marks an album as arrived, with the likely reasons and where to read more', async () => {
    serve([album(1, 'First Light', { state: 'partially_available' })])
    api.POST.mockResolvedValue(ok(undefined))
    render()
    fireEvent.click(await screen.findByRole('button', { name: 'Mark First Light as arrived' }))
    const dialog = within(await screen.findByRole('alertdialog'))
    expect(dialog.getByText(/fewer tracks than MusicBrainz counts.*likely here/)).toBeTruthy()
    expect(dialog.getByText(/no MusicBrainz tags/)).toBeTruthy()
    expect(docsLinks()).toEqual(['/music-without-lidarr/#tag-your-files'])
    fireEvent.click(dialog.getByRole('button', { name: 'Mark as arrived' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/wishlist/{id}/arrived', {
        params: { path: { id: 1 } },
      }),
    )
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
  })

  it('keeps marked albums apart, says who marked them, and takes it back', async () => {
    serve([
      album(1, 'First Light'),
      album(2, 'Second Light', {
        state: 'available',
        marked: { by: 'root', at: '2026-11-02T12:00:00Z' },
      }),
    ])
    api.DELETE.mockResolvedValue(ok(undefined))
    render()
    await screen.findByText('First Light')
    expect(screen.queryByText('Second Light')).toBeNull()
    fireEvent.click(screen.getByRole('radio', { name: 'By hand' }))
    await screen.findByText('Second Light')
    expect(screen.queryByText('First Light')).toBeNull()
    expect(row('Second Light').getByText(/Marked by root/)).toBeTruthy()
    expect(row('Second Light').queryByRole('button', { name: /Revoke/ })).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Put Second Light back on the list' }))
    await waitFor(() =>
      expect(api.DELETE).toHaveBeenCalledWith('/api/v1/admin/wishlist/{id}/arrived', {
        params: { path: { id: 2 } },
      }),
    )
  })

  it('shows what Starr matched on its own apart from that, with an undo', async () => {
    const found = { service: 'Navidrome', artist: 'The Placeholders', title: 'second light' }
    const marked = { by: 'Starr', at: '2026-11-02T12:00:00Z' }
    serve([
      album(1, 'First Light'),
      album(2, 'Second Light', {
        state: 'available',
        marked,
        matched: { ...found, automatic: true, year: 1997, tracks: 12 },
      }),
      album(3, 'Third Light', {
        state: 'available',
        marked: { ...marked, by: 'root' },
        matched: { ...found, title: 'Third Light (Deluxe)', automatic: false },
      }),
    ])
    api.DELETE.mockResolvedValue(ok(undefined))
    render()
    await screen.findByText('First Light')
    expect(screen.queryByText('Second Light')).toBeNull()
    fireEvent.click(screen.getByRole('radio', { name: 'Matched' }))
    await screen.findByText('Second Light')
    expect(screen.queryByText('Third Light')).toBeNull()
    const second = row('Second Light')
    expect(
      second.getByText('Recognised as “second light” on Navidrome (1997, 12 tracks)'),
    ).toBeTruthy()
    expect(second.queryByText(/Marked by/)).toBeNull()
    fireEvent.click(second.getByRole('button', { name: 'Undo the match for Second Light' }))
    await waitFor(() =>
      expect(api.DELETE).toHaveBeenCalledWith('/api/v1/admin/wishlist/{id}/arrived', {
        params: { path: { id: 2 } },
      }),
    )
    // An admin's yes is a mark by hand.
    fireEvent.click(screen.getByRole('radio', { name: 'By hand' }))
    await screen.findByText('Third Light')
    expect(
      row('Third Light').getByText('Recognised as “Third Light (Deluxe)” on Navidrome'),
    ).toBeTruthy()
    expect(row('Third Light').getByText(/Marked by root/)).toBeTruthy()
  })

  it('has no view for marked albums while there are none', async () => {
    serve([album(1, 'First Light')])
    render()
    await screen.findByText('First Light')
    expect(screen.queryByRole('radio', { name: 'By hand' })).toBeNull()
  })

  it('copies exactly what the page shows, without the members', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined)
    Object.assign(navigator, { clipboard: { writeText } })
    serve([
      album(1, 'First Light'),
      album(2, 'Still to Come', { released: false }),
      album(3, 'Another Light', { releaseGroup: 'aaaaaaaa-0000-4000-8000-000000000003' }),
    ])
    render('/admin/wishlist?show=released&q=another')
    await screen.findByText('Another Light')
    // Radix opens menus on pointer down or a key.
    fireEvent.keyDown(screen.getByRole('button', { name: 'Export' }), { key: 'Enter' })
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Copy the list' }))
    await waitFor(() => expect(writeText).toHaveBeenCalledOnce())
    expect(writeText.mock.calls[0][0]).toBe(
      'The Placeholders – Another Light (Album, 1997-05-21, aaaaaaaa-0000-4000-8000-000000000003) https://musicbrainz.org/release-group/3\n',
    )
  })

  it('shows what a service of the admin reported, its words as plain text', async () => {
    const at = '2026-11-02T12:00:00Z'
    serve([
      album(1, 'On Its Way', {
        report: { status: 'downloading', progress: 0.6, message: '<b>slow</b> source', at },
      }),
      album(2, 'Nowhere', { report: { status: 'not_found', at } }),
      album(3, 'Stuck', { report: { status: 'failed', message: 'disk full', at } }),
      // Beside what the music server has.
      album(4, 'Partly', {
        state: 'partially_available',
        report: { status: 'failed', message: 'login expired', at },
      }),
      album(5, 'Half', { state: 'partially_available', report: { status: 'accepted', at } }),
      album(6, 'Nobody', { report: { status: 'unavailable', at } }),
      album(7, 'Rest', { state: 'partially_available', report: { status: 'unavailable', at } }),
    ])
    render()
    await screen.findByText('On Its Way')
    const first = row('On Its Way')
    expect(first.getByText('Downloading 60%')).toBeTruthy()
    expect(first.getByText('<b>slow</b> source')).toBeTruthy()
    expect(first.getByText(/^Reported /)).toBeTruthy()
    expect(row('Nowhere').getByText('Nothing found')).toBeTruthy()
    expect(row('Stuck').getByText('Needs attention')).toBeTruthy()
    expect(row('Stuck').getByText('disk full')).toBeTruthy()
    expect(row('Partly').getByText('Partly available')).toBeTruthy()
    expect(row('Partly').getByText('Needs attention')).toBeTruthy()
    expect(row('Partly').getByText('login expired')).toBeTruthy()
    // "On the list" would contradict it.
    expect(row('Half').getByText('Your service has taken it on')).toBeTruthy()
    expect(row('Half').queryByText('On the list')).toBeNull()
    expect(row('Nobody').getByText('On the list')).toBeTruthy()
    expect(row('Nobody').getByText(/^No service can get it/)).toBeTruthy()
    expect(row('Nobody').queryByText('Searching')).toBeNull()
    expect(row('Rest').getByText(/^No service can get it/)).toBeTruthy()
    expect(row('Rest').queryByText('On the list')).toBeNull()
  })

  it('finds the albums nothing was found for and those that need the admin', async () => {
    const at = '2026-11-02T12:00:00Z'
    serve([
      album(1, 'Fine'),
      album(2, 'Nowhere', { report: { status: 'not_found', at } }),
      album(3, 'Stuck', { report: { status: 'unclear', at }, needsAttention: true }),
      album(4, 'Untagged', {
        deliveredAt: at,
        notRecognised: true,
        needsAttention: true,
        report: { status: 'not_found', at },
      }),
    ])
    render('/admin/wishlist?show=attention')
    await screen.findByText('Stuck')
    expect(row('Untagged').getByText(/^Delivered .* not recognised.*MusicBrainz tags/)).toBeTruthy()
    expect(screen.queryByText('Nowhere')).toBeNull()
    expect(screen.queryByText('Fine')).toBeNull()
    fireEvent.click(screen.getByRole('radio', { name: 'Nothing found' }))
    await screen.findByText('Nowhere')
    expect(screen.queryByText('Stuck')).toBeNull()
    // The files are there: that nothing was found the next time is beside the point.
    expect(screen.queryByText('Untagged')).toBeNull()
  })

  it('offers those filters only while they show something', async () => {
    serve([album(1, 'Fine')])
    render()
    await screen.findByText('Fine')
    expect(screen.getAllByRole('radio').map((r) => r.textContent)).toEqual([
      'All',
      'Released',
      'Not out yet',
    ])
  })

  it('has every music server read, once at a time, and says how it went', async () => {
    const servers = [
      server(7, 'Navidrome', '2026-11-02T12:00:00Z'),
      server(8, 'Jellyfin', '2026-11-01T12:00:00Z'),
      server(9, 'Emby', '2026-11-03T12:00:00Z'),
      // Starr read it on its own after the failure.
      server(10, 'Emby Two', '2026-11-06T12:00:00Z'),
    ]
    const reports: Record<number, unknown> = {
      108: { items: [{ target: 'Jellyfin', outcome: 'failed', code: 'transient' }] },
      // Read, but not all of it.
      109: { items: [{ target: 'Emby', outcome: 'succeeded' }] },
    }
    serve([album(1, 'First Light')], 'wishlist', servers)
    const lists = api.GET.getMockImplementation()!
    let state = 'running'
    api.GET.mockImplementation(
      (path: string, options?: { params: { query: { jobId: number }; path: { id: number } } }) =>
        path === '/api/v1/runs'
          ? Promise.resolve(
              ok({
                runs: [
                  {
                    id: options?.params.query.jobId,
                    state,
                    finishedAt: '2026-11-05T12:00:00Z',
                    expectation: options?.params.query.jobId === 107 ? 'met' : 'unmet',
                  },
                ],
              }),
            )
          : path === '/api/v1/runs/{id}'
            ? Promise.resolve(ok({ state, report: reports[options?.params.path.id ?? 0] }))
            : (lists(path) as unknown),
    )
    api.POST.mockImplementation((_: string, o: { params: { path: { id: number } } }) =>
      Promise.resolve(ok({ jobId: 100 + o.params.path.id })),
    )
    renderWithProviders(
      <>
        <WishlistPage />
        <Toaster />
      </>,
      { path: '/admin/wishlist' },
    )
    const button = await screen.findByRole('button', { name: 'Check now' })
    // The one read longest ago counts.
    expect(screen.getByText(/^Library last read/).getAttribute('datetime')).toBe(
      '2026-11-01T12:00:00Z',
    )
    fireEvent.click(button)
    await waitFor(() => expect(button.getAttribute('aria-busy')).toBe('true'))
    fireEvent.click(button)
    await waitFor(() => expect(api.POST).toHaveBeenCalledTimes(4))
    expect(api.POST.mock.calls.map((c) => c[1].params)).toEqual([
      { path: { id: 7 } },
      { path: { id: 8 } },
      { path: { id: 9 } },
      { path: { id: 10 } },
    ])
    state = 'succeeded'
    await waitFor(() => expect(button.getAttribute('aria-busy')).toBeNull(), { timeout: 3000 })
    // On the page, not in a message that goes away: the list is as old as before.
    const told = within(await screen.findByRole('alert'))
    expect(told.getByText(/^Jellyfin couldn't be read\. Starr could not reach/)).toBeTruthy()
    expect(told.getByText(/^Emby couldn't be read completely/)).toBeTruthy()
    expect(told.queryByText(/^Navidrome couldn't/)).toBeNull()
    expect(told.queryByText(/^Emby Two couldn't/)).toBeNull()
    expect(told.getByRole('link', { name: 'Open services' }).getAttribute('href')).toBe(
      '/admin/media/services',
    )
    // The next press begins anew.
    state = 'running'
    fireEvent.click(button)
    await waitFor(() => expect(screen.queryByText(/couldn't be read/)).toBeNull())
  })

  it('watches the servers it could ask when another refuses', async () => {
    serve([album(1, 'First Light')], 'wishlist', [
      server(7, 'Navidrome', null),
      server(8, 'Jellyfin', null),
    ])
    const lists = api.GET.getMockImplementation()!
    api.GET.mockImplementation((path: string) =>
      path === '/api/v1/runs'
        ? Promise.resolve(ok({ runs: [{ state: 'running' }] }))
        : (lists(path) as unknown),
    )
    api.POST.mockImplementation((_: string, o: { params: { path: { id: number } } }) =>
      o.params.path.id === 8
        ? Promise.reject(new Error('gone'))
        : Promise.resolve(ok({ jobId: 107 })),
    )
    render()
    const button = await screen.findByRole('button', { name: 'Check now' })
    expect(screen.getByText('Library not read yet')).toBeTruthy()
    fireEvent.click(button)
    await waitFor(() =>
      expect(api.GET).toHaveBeenCalledWith(
        '/api/v1/runs',
        expect.objectContaining({ params: { query: expect.objectContaining({ jobId: 107 }) } }),
      ),
    )
    expect(button.getAttribute('aria-busy')).toBe('true')
  })

  it('says how the scans are going, and what it means for an album', async () => {
    serve(
      [
        album(1, 'Untagged', {
          deliveredAt: '2026-11-02T12:00:00Z',
          notRecognised: true,
          scannedAt: '2026-12-28T12:00:00Z',
          needsAttention: true,
        }),
      ],
      'wishlist',
      [
        server(7, 'Navidrome', null, { stage: 'running' }),
        server(8, 'Jellyfin', null, { stage: 'wanted' }),
        server(9, 'Emby', null, { error: 'rejected' }),
        // Nobody asks it any more.
        server(10, 'Emby Two', null, { on: false, error: 'rejected' }),
      ],
    )
    render()
    await screen.findByText('Untagged')
    expect(row('Untagged').getByText(/has scanned since and doesn't show it/)).toBeTruthy()
    expect(screen.getByText(/^Navidrome is scanning/)).toBeTruthy()
    expect(screen.getByText(/^Jellyfin was read as it is/)).toBeTruthy()
    expect(screen.queryByText(/^Navidrome was read/)).toBeNull()
    expect(screen.getByText(/^Emby didn't scan\./)).toBeTruthy()
    expect(screen.queryByText(/^Emby Two/)).toBeNull()
  })

  it('has nothing to check without a music server', async () => {
    serve([album(1, 'First Light')])
    render()
    await screen.findByText('First Light')
    expect(screen.queryByRole('button', { name: 'Check now' })).toBeNull()
  })
})

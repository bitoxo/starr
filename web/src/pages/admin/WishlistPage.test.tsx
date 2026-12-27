import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { WishlistAlbum } from '@/api/requests'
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
    musicbrainzUrl: `https://musicbrainz.org/release-group/${id}`,
    ...over,
  }
}

function serve(albums: WishlistAlbum[], adapterType = 'wishlist') {
  api.GET.mockImplementation((path: string) => {
    if (path === '/api/v1/admin/wishlist') return Promise.resolve(ok(albums))
    if (path === '/api/v1/categories')
      return Promise.resolve(ok([{ category: 'music', source: { adapterType } }]))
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
      // What the music server has says more.
      album(4, 'Partly', { state: 'partially_available', report: { status: 'searching', at } }),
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
    expect(row('Partly').queryByText(/^Reported /)).toBeNull()
  })
})

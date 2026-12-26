import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { AdminAlbumNote } from '@/api/albumNotes'
import { ok, renderWithProviders } from '@/test/render'

import AlbumNotesPage from './AlbumNotesPage'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn(), PUT: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const member = (id: number, displayName: string) => ({
  member: { id, username: displayName.toLowerCase(), displayName },
  state: 'waiting' as const,
  since: '2026-12-01T10:00:00Z',
})

const note = (id: number, title: string | null, over: Partial<AdminAlbumNote> = {}) =>
  ({
    id,
    title,
    artistId: 'a1',
    artist: 'The Placeholders',
    state: 'open',
    members: [member(1, 'Mia')],
    suggestions: [],
    nextCheckAt: '2099-01-01T00:00:00Z',
    createdAt: '2026-12-01T10:00:00Z',
    ...over,
  }) satisfies AdminAlbumNote

const suggestion = {
  id: 'rg-1',
  title: 'Night Harbor',
  artist: 'The Placeholders',
  foundBy: 'title' as const,
}

function serve(notes: AdminAlbumNote[]) {
  api.GET.mockResolvedValue(
    ok({
      notes,
      numbers: { made: 12, found: 5, foundWithin30Days: 3, foundWithin90Days: 4, open: 6 },
    }),
  )
}

const render = (path = '/admin/album-notes') => renderWithProviders(<AlbumNotesPage />, { path })
const done = ok(undefined, 204)

beforeEach(() => {
  api.GET.mockReset()
  api.POST.mockReset().mockResolvedValue(done)
  api.PUT.mockReset().mockResolvedValue(done)
})

describe('AlbumNotesPage', () => {
  it('counts what came of the notes and shows who misses what', async () => {
    serve([
      note(1, 'Night Harbour', { members: [member(1, 'Mia'), member(2, 'Noah')] }),
      note(2, 'Tide', { state: 'closed', nextCheckAt: null }),
    ])
    render()
    const row = within((await screen.findByText('Night Harbour')).closest('tr') as HTMLElement)
    expect(row.getByText('Mia')).toBeTruthy()
    expect(row.getByText('Noah')).toBeTruthy()
    expect(screen.queryByText('Tide')).toBeNull()
    const numbers = within(screen.getByRole('region', { name: 'What came of the notes' }))
    expect(numbers.getByText('Found within 30 days').nextSibling?.textContent).toBe('3')
    fireEvent.click(screen.getByRole('radio', { name: 'Closed' }))
    expect(await screen.findByText('Tide')).toBeTruthy()
  })

  it('confirms and refuses a suggestion', async () => {
    serve([note(1, 'Night Harbour', { suggestions: [suggestion] })])
    render('/admin/album-notes?open=1')
    const dialog = within(await screen.findByRole('dialog'))
    fireEvent.click(dialog.getByRole('button', { name: 'Night Harbor is not the album' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/album-notes/{id}/refuse', {
        params: { path: { id: 1 } },
        body: { albumId: 'rg-1' },
      }),
    )
    fireEvent.click(dialog.getByRole('button', { name: 'Night Harbor is the album' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/album-notes/{id}/match', {
        params: { path: { id: 1 } },
        body: { album: 'rg-1' },
      }),
    )
  })

  it('never fills a form with what Deezer says', async () => {
    serve([
      note(1, 'Harbour Lights', { deezerUrl: 'https://www.deezer.com/album/42' }),
      note(2, 'My words', { barcode: '00000000' }),
    ])
    const { unmount } = render('/admin/album-notes?open=1')
    fireEvent.click(await screen.findByRole('button', { name: 'Correct' }))
    expect(screen.getByLabelText<HTMLInputElement>(/^Title/).value).toBe('')
    unmount()
    render('/admin/album-notes?open=2')
    fireEvent.click(await screen.findByRole('button', { name: 'Correct' }))
    expect(screen.getByLabelText<HTMLInputElement>(/^Title/).value).toBe('My words')
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/admin/album-notes/{id}', {
        params: { path: { id: 2 } },
        body: { title: 'My words', barcode: '00000000' },
      }),
    )
  })

  it('joins only notes by the same artist, and closes with an optional reason', async () => {
    serve([
      note(1, 'Night Harbour'),
      note(2, 'Night Harbor'),
      note(3, 'Elsewhere', { artistId: 'a2' }),
    ])
    render('/admin/album-notes?open=1')
    fireEvent.click(await screen.findByRole('button', { name: 'Join with another' }))
    const into = screen.getByLabelText('Note that stays')
    expect(within(into).queryByText('Elsewhere')).toBeNull()
    fireEvent.change(into, { target: { value: '2' } })
    fireEvent.click(screen.getByRole('button', { name: 'Join with another' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/album-notes/{id}/join', {
        params: { path: { id: 1 } },
        body: { into: 2 },
      }),
    )
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    fireEvent.click(screen.getByRole('button', { name: 'Open the note about Night Harbour' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Close note' }))
    fireEvent.click(screen.getByRole('button', { name: 'Close note' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/album-notes/{id}/close', {
        params: { path: { id: 1 } },
        body: { reason: null },
      }),
    )
  })

  it('says why a title is missing', async () => {
    serve([note(1, null, { noTitle: 'no_deezer', deezerUrl: 'https://www.deezer.com/album/42' })])
    render('/admin/album-notes?open=1')
    expect(await screen.findByText(/Deezer is no longer a music catalog here/)).toBeTruthy()
  })
})

import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { MyAlbumNote, SimilarAlbums } from '@/api/albumNotes'
import { fail, ok, renderWithProviders } from '@/test/render'

import { MissingAlbumButton, MissingAlbums, NoteThisAlbum } from './MissingAlbums'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const ARTIST = { id: '00000000-0000-0000-0000-0000000000a1', name: 'The Placeholders' }
const MEMBER = { kind: 'member', username: 'mia', displayName: 'Mia' }
const ADMIN = { ...MEMBER, switchedFrom: { username: 'root', displayName: 'Root' } }

const note = (over: Partial<MyAlbumNote> = {}): MyAlbumNote => ({
  id: 1,
  artistId: ARTIST.id,
  artist: ARTIST.name,
  title: 'Night Harbour',
  released: '2026-11',
  trackCount: 9,
  releaseType: 'album',
  state: 'looking',
  since: '2026-12-01T10:00:00Z',
  ...over,
})

const nothing: SimilarAlbums = { artist: ARTIST, facts: null, albums: [], checked: true, notes: [] }

function serve(answers: { similar?: SimilarAlbums; mine?: MyAlbumNote[]; artists?: unknown[] }) {
  api.GET.mockImplementation((path: string) => {
    if (path === '/api/v1/album-notes') return Promise.resolve(ok(answers.mine ?? []))
    if (path === '/api/v1/album-notes/similar')
      return Promise.resolve(ok(answers.similar ?? nothing))
    if (path === '/api/v1/album-notes/artists') return Promise.resolve(ok(answers.artists ?? []))
    throw new Error(`unexpected GET ${path}`)
  })
}

const dialog = async () => within(await screen.findByRole('dialog'))

beforeEach(() => {
  api.GET.mockReset()
  api.POST.mockReset()
  api.DELETE.mockReset()
})

describe('noting an album from an artist page', () => {
  it('always asks first whether it is one that can be requested', async () => {
    serve({
      similar: {
        ...nothing,
        albums: [
          {
            kind: 'album',
            id: 'rg-1',
            title: 'Night Harbour (Live)',
            releaseType: 'album',
            secondaryTypes: ['live'],
            year: 2026,
            status: 'none',
            requestedByMe: false,
            genres: [],
            journeys: [],
          } as unknown as SimilarAlbums['albums'][number],
        ],
      },
    })
    api.POST.mockResolvedValue(ok(note(), 201))
    renderWithProviders(<MissingAlbumButton artist={ARTIST} />, { me: MEMBER })
    fireEvent.click(screen.getByRole('button', { name: 'An album is missing' }))
    const steps = await dialog()
    fireEvent.change(steps.getByLabelText(/^Title/), { target: { value: ' Night Harbour ' } })
    fireEvent.click(steps.getByRole('button', { name: 'Continue' }))
    expect(await steps.findByText('Night Harbour (Live)')).toBeTruthy()
    // The next step says where it is, also to a screen reader.
    await waitFor(() => expect(document.activeElement?.textContent).toBe('Is it one of these?'))
    expect(api.POST).not.toHaveBeenCalled()
    fireEvent.click(steps.getByRole('button', { name: 'None of these, note it' }))
    expect(await steps.findByText('Noted')).toBeTruthy()
    expect(api.POST).toHaveBeenCalledWith('/api/v1/album-notes', {
      body: { artistId: ARTIST.id, title: 'Night Harbour' },
    })
    const link = steps.getByRole('link', { name: 'Add it to MusicBrainz' })
    expect(link.getAttribute('href')).toBe(
      `https://musicbrainz.org/release/add?artist=${ARTIST.id}`,
    )
    expect(link.getAttribute('rel')).toContain('noreferrer')
    // Copying and the reason are for admins.
    expect(steps.queryByRole('button', { name: /^Copy/ })).toBeNull()
    expect(steps.queryByText(/Lidarr/)).toBeNull()
  })

  it('says at the field what cannot be right, and sends nothing', async () => {
    serve({})
    renderWithProviders(<MissingAlbumButton artist={ARTIST} />, { me: MEMBER })
    fireEvent.click(screen.getByRole('button', { name: 'An album is missing' }))
    const steps = await dialog()
    fireEvent.change(steps.getByLabelText('Year or date'), { target: { value: 'autumn' } })
    fireEvent.click(steps.getByRole('button', { name: 'Continue' }))
    expect(steps.getByText('Enter a title of up to 200 characters.')).toBeTruthy()
    expect(steps.getByText(/^Enter a year/)).toBeTruthy()
    expect(document.activeElement).toBe(steps.getByLabelText(/^Title/))
    expect(api.GET).not.toHaveBeenCalled()
  })

  it('offers what somebody noted, without who, and joins only when asked', async () => {
    serve({
      similar: { ...nothing, notes: [{ id: 7, title: 'Night Harbor', mine: false }] },
    })
    api.POST.mockResolvedValue(ok(note({ id: 7 }), 201))
    renderWithProviders(<MissingAlbumButton artist={ARTIST} />, { me: MEMBER })
    fireEvent.click(screen.getByRole('button', { name: 'An album is missing' }))
    const steps = await dialog()
    fireEvent.change(steps.getByLabelText(/^Title/), { target: { value: 'Night Harbour' } })
    fireEvent.click(steps.getByRole('button', { name: 'Continue' }))
    expect(await steps.findByText('Someone already misses this. Is it the same?')).toBeTruthy()
    fireEvent.click(steps.getByRole('button', { name: 'Night Harbor is the same album' }))
    await steps.findByText('Noted')
    expect(api.POST).toHaveBeenCalledWith('/api/v1/album-notes', {
      body: { artistId: ARTIST.id, title: 'Night Harbour', joinNote: 7 },
    })
  })

  it('shows markup in a title as text', async () => {
    serve({
      mine: [note({ title: '<img src=x onerror=alert(1)>' })],
    })
    renderWithProviders(<MissingAlbums />, { me: MEMBER })
    expect(
      await screen.findByRole('heading', { name: '<img src=x onerror=alert(1)>' }),
    ).toBeTruthy()
    expect(document.querySelector('img')).toBeNull()
  })
})

describe('noting an album from a search', () => {
  it('asks whose album it is first', async () => {
    serve({ artists: [{ mbid: ARTIST.id, name: ARTIST.name, country: 'AT' }] })
    renderWithProviders(<MissingAlbumButton />, { me: MEMBER })
    fireEvent.click(screen.getByRole('button', { name: 'An album is missing' }))
    const steps = await dialog()
    fireEvent.change(steps.getByLabelText('Artist'), { target: { value: 'placeholders' } })
    fireEvent.click(steps.getByRole('button', { name: 'Search' }))
    fireEvent.click(await steps.findByRole('button', { name: /The Placeholders/ }))
    expect(await steps.findByText(/^An album by The Placeholders/)).toBeTruthy()
  })
})

describe('noting the album of a Deezer page', () => {
  const facts = { title: 'Harbour Lights', releaseType: 'ep', released: '2026-11-20' } as const

  it('takes one tap and sends the number alone', async () => {
    serve({ similar: { ...nothing, facts } })
    api.POST.mockResolvedValue(ok(note({ ...facts, deezerId: 42 }), 201))
    renderWithProviders(<NoteThisAlbum deezerId={42} />, { me: ADMIN })
    fireEvent.click(screen.getByRole('button', { name: 'Note this album' }))
    const steps = await dialog()
    expect(await steps.findByText('Harbour Lights')).toBeTruthy()
    fireEvent.click(steps.getByRole('button', { name: 'Note this album' }))
    await steps.findByText('Noted')
    expect(api.POST).toHaveBeenCalledWith('/api/v1/album-notes', {
      body: { artistId: ARTIST.id, deezerId: 42 },
    })
    // An admin in member view can carry title and date over.
    expect(steps.getByRole('button', { name: 'Copy: Title' })).toBeTruthy()
    expect(steps.getByRole('button', { name: 'Copy: Date' })).toBeTruthy()
    expect(steps.getByText(/neither Lidarr nor your own services/)).toBeTruthy()
  })

  it('starts empty when the member would rather describe it', async () => {
    serve({ similar: { ...nothing, facts } })
    api.POST.mockResolvedValue(ok(note(), 201))
    renderWithProviders(<NoteThisAlbum deezerId={42} />, { me: MEMBER })
    fireEvent.click(screen.getByRole('button', { name: 'Note this album' }))
    const steps = await dialog()
    fireEvent.click(await steps.findByRole('button', { name: 'Change details' }))
    const title = steps.getByLabelText<HTMLInputElement>(/^Title/)
    expect(title.value).toBe('')
    expect(steps.getByLabelText<HTMLInputElement>('Year or date').value).toBe('')
    fireEvent.change(title, { target: { value: 'My words' } })
    fireEvent.click(steps.getByRole('button', { name: 'Continue' }))
    fireEvent.click(await steps.findByRole('button', { name: 'Note this album' }))
    await steps.findByText('Noted')
    expect(api.POST).toHaveBeenCalledWith('/api/v1/album-notes', {
      body: { artistId: ARTIST.id, title: 'My words' },
    })
  })

  it('says why nothing was noted', async () => {
    serve({ similar: { ...nothing, facts } })
    api.POST.mockResolvedValue(fail('album_notes.too_many', 409))
    renderWithProviders(<NoteThisAlbum deezerId={42} />, { me: MEMBER })
    fireEvent.click(screen.getByRole('button', { name: 'Note this album' }))
    const steps = await dialog()
    await steps.findByText('Harbour Lights')
    fireEvent.click(steps.getByRole('button', { name: 'Note this album' }))
    expect(await steps.findByText(/You already miss 10 albums/)).toBeTruthy()
  })

  it('hands the focus to the note once its button is gone', async () => {
    serve({ similar: { ...nothing, facts } })
    const noted = note({ ...facts, deezerId: 42 })
    api.POST.mockImplementation(() => {
      serve({ similar: { ...nothing, facts }, mine: [noted] })
      return Promise.resolve(ok(noted, 201))
    })
    renderWithProviders(<NoteThisAlbum deezerId={42} />, { me: MEMBER })
    fireEvent.click(screen.getByRole('button', { name: 'Note this album' }))
    const steps = await dialog()
    await steps.findByText('Harbour Lights')
    fireEvent.click(steps.getByRole('button', { name: 'Note this album' }))
    await steps.findByText('Noted')
    fireEvent.click(steps.getAllByRole('button', { name: 'Close' })[0]!)
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(document.activeElement?.textContent).toMatch(/^Noted/)
  })

  it('says that the member noted it already', async () => {
    serve({ mine: [note({ deezerId: 42 })] })
    renderWithProviders(<NoteThisAlbum deezerId={42} />, { me: MEMBER })
    expect(await screen.findByText('Noted')).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Note this album' })).toBeNull()
  })
})

describe("the member's missing albums", () => {
  it('says where each one stands and takes a note back', async () => {
    serve({
      mine: [
        note({ id: 1 }),
        note({ id: 2, title: null, noTitle: 'unreachable' }),
        note({ id: 3, title: 'Tide', state: 'over_quota', albumId: 'rg-3' }),
        note({ id: 4, title: 'Ebb', state: 'closed', closedReason: 'Never came out' }),
      ],
    })
    api.DELETE.mockResolvedValue(ok(undefined, 204))
    renderWithProviders(<MissingAlbums />, { me: MEMBER })
    expect(await screen.findByText('Title not available right now')).toBeTruthy()
    expect(screen.getByText(/Your quota is used up/)).toBeTruthy()
    expect(screen.getByText('Closed: Never came out')).toBeTruthy()
    expect(screen.getByRole('button', { name: 'Remove Ebb from the list' })).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Stop looking for Night Harbour' }))
    await waitFor(() =>
      expect(api.DELETE).toHaveBeenCalledWith('/api/v1/album-notes/{id}', {
        params: { path: { id: 1 } },
      }),
    )
  })

  it("shows only the artist's on their page, and nothing without any", async () => {
    serve({ mine: [note(), note({ id: 2, artistId: 'other', title: 'Elsewhere' })] })
    const { unmount } = renderWithProviders(<MissingAlbums artistId={ARTIST.id} />, { me: MEMBER })
    expect(await screen.findByText('Night Harbour')).toBeTruthy()
    expect(screen.queryByText('Elsewhere')).toBeNull()
    unmount()
    serve({ mine: [] })
    const { container } = renderWithProviders(<MissingAlbums artistId="nobody" />, { me: MEMBER })
    await waitFor(() => expect(api.GET).toHaveBeenCalled())
    expect(container.textContent).toBe('')
  })
})

import { screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'

import { api } from '@/api/client'
import type { components } from '@/api/schema'
import { Dialog, DialogContent } from '@/components/ui/dialog'
import { ok, renderWithProviders } from '@/test/render'

import { AlbumDetail } from './MusicDetail'

vi.mock('@/api/client', async (original) => ({
  ...(await original<typeof import('@/api/client')>()),
  api: { GET: vi.fn(), POST: vi.fn(), PUT: vi.fn(), DELETE: vi.fn() },
}))

afterEach(() => vi.clearAllMocks())

const album = (byWord: components['schemas']['ByWord'] | undefined) =>
  ({
    id: 'a1',
    title: 'Night Bus',
    artist: 'The Samples',
    attributions: [],
    category: 'music',
    disambiguation: '',
    genres: [],
    journeys: [
      {
        album: 'a1',
        journey: {
          library: 'Server A',
          wishlist: true,
          byWord,
          steps: [
            { step: 'requested', status: 'done' },
            { step: 'ready', status: 'done' },
          ],
        },
      },
    ],
    openIn: [],
    requestable: true,
    requestedByMe: true,
    secondaryTypes: [],
    status: 'available',
    tracks: [],
  }) satisfies components['schemas']['AlbumDetails']

it.each([
  [undefined, null],
  ['matched', null],
  ['marked', "An admin says it's there."],
  ['gone', "It was in Server A, but can't be found there right now."],
] as const)('calls an album that is there by %s no more than it is', async (word, says) => {
  vi.mocked(api.GET).mockImplementation(((path: string) =>
    Promise.resolve(ok(path.includes('/albums/') ? album(word) : []))) as never)
  renderWithProviders(
    <Dialog open>
      <DialogContent>
        <AlbumDetail id="a1" />
      </DialogContent>
    </Dialog>,
  )
  // The word once, and beside it only what it leaves out.
  expect(await screen.findAllByText('There')).toHaveLength(1)
  if (says) expect(screen.getByText(says)).toBeTruthy()
  else expect(screen.queryByText(/Server A|admin/)).toBeNull()
})

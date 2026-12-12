import { screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

import type { TitleCard } from '@/api/discover'
import { QuickRequest } from '@/components/QuickRequest'
import { renderWithProviders } from '@/test/render'

vi.mock('@/api/client', () => ({ api: { GET: vi.fn(), POST: vi.fn() } }))

const card = (kind: TitleCard['kind']): TitleCard => ({
  kind,
  id: 'id',
  title: 'Title',
  status: 'new',
  requestedByMe: false,
  journeys: [],
  genres: [],
})

describe('QuickRequest', () => {
  it('offers Request for an album, never for an artist or a label (info strip and preview card)', () => {
    for (const [kind, offered] of [
      ['album', true],
      ['artist', false],
      ['label', false],
    ] as const) {
      const { unmount } = renderWithProviders(
        <QuickRequest card={card(kind)} requestable onOpen={() => {}} />,
      )
      expect(screen.queryByRole('button', { name: /request/i }) !== null).toBe(offered)
      unmount()
    }
  })
})

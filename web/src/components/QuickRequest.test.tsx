import { fireEvent, screen, waitFor } from '@testing-library/react'
import { useRef, useState } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { api } from '@/api/client'
import type { TitleCard } from '@/api/discover'
import { QuickRequest } from '@/components/QuickRequest'
import { fail, renderWithProviders } from '@/test/render'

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

describe('from press to result', () => {
  const answer = { data: { request: { state: 'pending_approval' } }, response: new Response() }
  let respond: (value: unknown) => void
  beforeEach(() => {
    vi.mocked(api.POST).mockReset()
    vi.mocked(api.POST).mockImplementation(
      () => new Promise((resolve) => (respond = resolve)) as never,
    )
  })

  function Row() {
    const details = useRef<HTMLButtonElement>(null)
    return (
      <div>
        <QuickRequest card={card('movie')} requestable onOpen={() => {}} focusAfter={details} />
        <button ref={details}>Details</button>
      </div>
    )
  }

  it('asks once, then the state takes the place of the button and focus moves on', async () => {
    renderWithProviders(<Row />)
    const button = screen.getByRole('button', { name: 'Request' })
    button.focus()
    fireEvent.click(button)
    await waitFor(() => expect(button.getAttribute('aria-busy')).toBe('true'))
    fireEvent.click(button)
    expect(api.POST).toHaveBeenCalledTimes(1)
    // Nothing is claimed before the answer.
    expect(screen.queryByText('Waiting for approval')).toBeNull()
    expect(document.activeElement).toBe(button)
    respond(answer)
    const state = await screen.findByText('Waiting for approval')
    expect(state.closest('.result-in')).not.toBeNull()
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Details' }))
  })

  it('leaves the focus where the member has moved it meanwhile', async () => {
    renderWithProviders(
      <>
        <Row />
        <button>Elsewhere</button>
      </>,
    )
    const button = screen.getByRole('button', { name: 'Request' })
    button.focus()
    fireEvent.click(button)
    const elsewhere = screen.getByRole('button', { name: 'Elsewhere' })
    elsewhere.focus()
    await waitFor(() => expect(api.POST).toHaveBeenCalled())
    respond(answer)
    await screen.findByText('Waiting for approval')
    expect(document.activeElement).toBe(elsewhere)
  })

  it('is the button again after an error', async () => {
    renderWithProviders(<Row />)
    const button = screen.getByRole('button', { name: 'Request' })
    button.focus()
    fireEvent.click(button)
    await waitFor(() => expect(button.getAttribute('aria-busy')).toBe('true'))
    respond(fail('internal', 500))
    await waitFor(() => expect(button.getAttribute('aria-busy')).toBeNull())
    expect(document.activeElement).toBe(button)
    fireEvent.click(button)
    await waitFor(() => expect(api.POST).toHaveBeenCalledTimes(2))
  })

  it('forgets a failed press: a state that comes later from elsewhere just stands there', async () => {
    function Lane() {
      const [there, setThere] = useState(false)
      const shown = { ...card('movie'), ...(there && { status: 'available' as const }) }
      return (
        <>
          <QuickRequest card={shown} requestable onOpen={() => {}} />
          <button onClick={() => setThere(true)}>Elsewhere</button>
        </>
      )
    }
    renderWithProviders(<Lane />)
    const button = screen.getByRole('button', { name: 'Request' })
    fireEvent.click(button)
    await waitFor(() => expect(button.getAttribute('aria-busy')).toBe('true'))
    respond(fail('internal', 500))
    await waitFor(() => expect(button.getAttribute('aria-busy')).toBeNull())
    fireEvent.click(screen.getByRole('button', { name: 'Elsewhere' }))
    expect(screen.queryByRole('button', { name: 'Request' })).toBeNull()
    expect(document.querySelector('.result-in')).toBeNull()
  })

  it('shows a state that was there before without any arrival', () => {
    renderWithProviders(
      <QuickRequest
        card={{ ...card('movie'), status: 'available' }}
        requestable
        onOpen={() => {}}
      />,
    )
    expect(document.querySelector('.result-in')).toBeNull()
  })
})

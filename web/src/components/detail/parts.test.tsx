import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { api } from '@/api/client'
import { mockReducedMotion } from '@/test/motion'
import { ok, renderWithProviders } from '@/test/render'

import { ArtistPicture, DetailHeader, DetailTabs, FollowButton, SelectionBar } from './parts'

vi.mock('@/api/client', async (original) => ({
  ...(await original<typeof import('@/api/client')>()),
  api: { GET: vi.fn(), POST: vi.fn(), PUT: vi.fn(), DELETE: vi.fn() },
}))

describe('FollowButton', () => {
  it('has both words in the page from the start and takes one press at a time', async () => {
    vi.mocked(api.GET).mockResolvedValue(ok([]) as never)
    vi.mocked(api.POST).mockReturnValue(new Promise(() => {}) as never)
    renderWithProviders(<FollowButton titleRef={{ kind: 'artist', id: 'a1' }} name="Sample Trio" />)
    const button = await screen.findByRole('button', { name: 'Follow' })
    await waitFor(() => expect(button).toHaveProperty('disabled', false))
    // The longer word keeps its room, so the button does not grow when it turns.
    expect(screen.getByText('Following').getAttribute('aria-hidden')).toBe('true')
    button.focus()
    fireEvent.click(button)
    await waitFor(() => expect(button.getAttribute('aria-busy')).toBe('true'))
    fireEvent.click(button)
    expect(api.POST).toHaveBeenCalledTimes(1)
    expect(document.activeElement).toBe(button)
  })
})

describe('DetailTabs', () => {
  it('never scrolls vertically: only the overlay below the tab bar scrolls', () => {
    renderWithProviders(
      <DetailTabs
        value="overview"
        onValueChange={vi.fn()}
        tabs={[
          { value: 'overview', label: 'Overview', content: 'Plot' },
          { value: 'cast', label: 'Cast', content: 'People' },
        ]}
      />,
    )
    const list = screen.getByRole('tablist')
    // `overflow-x: auto` alone turns overflow-y into `auto` too, so a tab that pokes 1 px into
    // the list's border made the row a vertical scroller of its own that swallowed the wheel.
    expect(list.className).toContain('overflow-x-auto')
    expect(list.className).toContain('overflow-y-hidden')
    // The divider is drawn inside the list's box, so the 44 px tabs fit it exactly.
    expect(list.className).not.toMatch(/(^| )border-b( |$)/)
    for (const tab of screen.getAllByRole('tab')) {
      expect(tab.className).not.toContain('-mb-px')
    }
  })
})

describe('SelectionBar', () => {
  it('is a quiet line after the list while it carries no action', () => {
    const { container } = renderWithProviders(
      <SelectionBar quota="2 of 5 left">Select the seasons you want to request.</SelectionBar>,
    )
    const bar = container.querySelector<HTMLElement>('[data-selection-bar]')
    expect(bar?.getAttribute('tabindex')).toBe('-1')
    // Nothing floats over the tiles: no sticky card without a button.
    expect(bar?.className).not.toMatch(/(^| )sticky( |$)/)
    expect(screen.getByText('Select the seasons you want to request.')).toBeTruthy()
    expect(screen.getByText('2 of 5 left')).toBeTruthy()
  })

  it('sticks to the bottom as a card once it carries the request', () => {
    const { container } = renderWithProviders(
      <SelectionBar quota="2 of 5 left" action={<button type="button">Request 1 season</button>}>
        1 season selected
      </SelectionBar>,
    )
    const bar = container.querySelector<HTMLElement>('[data-selection-bar]')
    expect(bar?.getAttribute('tabindex')).toBe('-1')
    expect(bar?.className).toMatch(/(^| )sticky( |$)/)
    expect(screen.getByRole('button', { name: 'Request 1 season' })).toBeTruthy()
    expect(screen.getByText('2 of 5 left')).toBeTruthy()
  })

  describe('on its way', () => {
    beforeEach(() => vi.useFakeTimers())
    afterEach(() => {
      vi.useRealTimers()
      vi.unstubAllGlobals()
    })

    const view = (count: number) => (
      <SelectionBar action={count > 0 && <button type="button">Request {count}</button>}>
        {count > 0 ? `${count} selected` : 'Select something.'}
      </SelectionBar>
    )
    const bar = () => document.querySelector('[data-selection-bar]') as HTMLElement
    const card = () => bar().querySelector<HTMLElement>('.selection-card')
    const settle = () => act(() => vi.advanceTimersByTime(320))

    it('keeps its place free from the start, so choosing moves nothing', () => {
      const { rerender } = render(view(0))
      const before = bar()
      const hint = before.firstElementChild
      // The one element in the list's flow, its height reserved in CSS for both states.
      expect(before.className).toContain('selection-bar')
      rerender(view(1))
      expect(bar()).toBe(before)
      expect(bar().className).toContain('selection-bar')
      expect(card()?.hasAttribute('data-moving')).toBe(true)
      // A new element, or the browser would have nothing to let it rise from.
      expect(card()).not.toBe(hint)
      expect(screen.queryByText('Select something.')).toBeNull()
    })

    it('can be used at once, while it still rises', () => {
      const { rerender } = render(view(0))
      rerender(view(1))
      expect(card()?.hasAttribute('inert')).toBe(false)
      expect(screen.getByRole('button', { name: 'Request 1' })).toBeTruthy()
    })

    it('goes as it was, out of reach, then leaves the hint', () => {
      const { rerender } = render(view(2))
      rerender(view(0))
      expect(card()?.textContent).toBe('2 selectedRequest 2')
      expect(card()?.hasAttribute('inert')).toBe(true)
      expect(bar().className).toMatch(/(^| )sticky( |$)/)
      settle()
      expect(card()).toBeNull()
      expect(screen.getByText('Select something.')).toBeTruthy()
      expect(bar().className).not.toMatch(/(^| )sticky( |$)/)
    })

    it('comes back up on the way down, with what is chosen now', () => {
      const { rerender } = render(view(2))
      rerender(view(0))
      act(() => vi.advanceTimersByTime(100))
      rerender(view(1))
      settle()
      expect(card()?.textContent).toBe('1 selectedRequest 1')
      expect(card()?.hasAttribute('inert')).toBe(false)
    })

    it('takes the focus of a button that goes, never leaving it to the page', () => {
      const { rerender } = render(view(1))
      act(() => screen.getByRole('button').focus())
      rerender(view(0))
      expect(document.activeElement).toBe(bar())
      settle()
      expect(document.activeElement).toBe(bar())
    })

    it('switches at once with reduced motion', () => {
      mockReducedMotion(true)
      const { rerender } = render(view(0))
      rerender(view(1))
      expect(card()?.hasAttribute('data-moving')).toBe(false)
      rerender(view(0))
      expect(card()).toBeNull()
      expect(screen.getByText('Select something.')).toBeTruthy()
    })
  })
})

describe('images', () => {
  it('fades the backdrop in, with nothing in its place when it fails', () => {
    const { container } = render(
      <DetailHeader backdrop={{ src: '/b.jpg', srcSet: '/b.jpg 1280w' }} cover={null}>
        Title
      </DetailHeader>,
    )
    const img = container.querySelector('.detail-backdrop img') as HTMLImageElement
    expect(img.dataset.fade).toBe('wait')
    fireEvent.load(img)
    expect(img.dataset.fade).toBe('in')
  })

  it('shows an artist’s picture on its placeholder, the monogram when it fails', () => {
    const { container } = render(
      <ArtistPicture name="Mira Holm" picture="deezer:x:1" sizes="1px" />,
    )
    const img = container.querySelector('img') as HTMLImageElement
    expect(img.dataset.fade).toBe('wait')
    expect(img.closest('[data-image-frame]')?.className).toContain('rounded-full')
    fireEvent.error(img)
    expect(screen.getByText('MH')).toBeTruthy()
  })
})

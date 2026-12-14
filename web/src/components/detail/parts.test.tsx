import { screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

import { renderWithProviders } from '@/test/render'

import { DetailTabs, SelectionBar } from './parts'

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
})

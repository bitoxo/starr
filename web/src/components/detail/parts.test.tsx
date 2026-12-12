import { screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

import { renderWithProviders } from '@/test/render'

import { DetailTabs } from './parts'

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

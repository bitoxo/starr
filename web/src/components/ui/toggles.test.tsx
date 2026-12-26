import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'

import { Checkbox } from './checkbox'
import { Switch } from './switch'

describe('Checkbox', () => {
  it('keeps its tick in place, so it can fade both ways', () => {
    render(<Checkbox aria-label="Season 3" />)
    const box = screen.getByRole('checkbox', { name: 'Season 3' })
    const indicator = box.querySelector('[data-slot="checkbox-indicator"]')
    expect(indicator?.getAttribute('data-state')).toBe('unchecked')
    fireEvent.click(box)
    expect(box.querySelector('[data-slot="checkbox-indicator"]')).toBe(indicator)
    expect(indicator?.getAttribute('data-state')).toBe('checked')
  })
})

describe('Switch', () => {
  it('glides with the toggle duration and jumps under reduced motion', () => {
    render(<Switch aria-label="New seasons" />)
    const thumb = screen.getByRole('switch').firstElementChild
    expect(thumb?.className).toContain('duration-(--dur-2)')
    expect(thumb?.className).toContain('motion-reduce:transition-none')
  })
})

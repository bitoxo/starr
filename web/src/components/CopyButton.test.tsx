import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { CopyButton } from './CopyButton'

afterEach(() => vi.unstubAllGlobals())

describe('CopyButton', () => {
  it('fades the icon into a tick without swapping the elements', async () => {
    vi.stubGlobal('navigator', { clipboard: { writeText: () => Promise.resolve() } })
    render(<CopyButton value="x" label="Copy address" />)
    const button = screen.getByRole('button', { name: 'Copy address' })
    const icons = Array.from(button.querySelectorAll('svg'))
    expect(icons).toHaveLength(2)
    const swap = button.querySelector('[data-slot="icon-swap"]')
    expect(swap?.hasAttribute('data-swapped')).toBe(false)
    await act(async () => fireEvent.click(button))
    expect(swap?.hasAttribute('data-swapped')).toBe(true)
    expect(Array.from(button.querySelectorAll('svg'))).toEqual(icons)
    expect(screen.getByRole('status').textContent).toBe('Copied.')
  })
})

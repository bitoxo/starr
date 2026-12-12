import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

import { SelectField } from '@/components/MultiSelect'

import { NativeSelect } from './native-select'

describe('NativeSelect', () => {
  it('draws its own chevron, inset like the field’s text, instead of the browser’s', () => {
    const { container } = render(
      <NativeSelect aria-label="Sort" defaultValue="a">
        <option value="a">A</option>
      </NativeSelect>,
    )
    const select = screen.getByRole('combobox', { name: 'Sort' })
    expect(select.className).toContain('appearance-none')
    // Text starts 12 px in like an Input; the chevron sits 12 px from the right edge and the
    // text stops before it.
    expect(select.className).toMatch(/(^| )pl-3( |$)/)
    expect(select.className).toMatch(/(^| )pr-9( |$)/)
    const chevron = container.querySelector('svg') as SVGElement
    expect(chevron.getAttribute('aria-hidden')).toBe('true')
    expect(chevron.getAttribute('class')).toMatch(/right-3/)
    expect(chevron.getAttribute('class')).toMatch(/top-1\/2/)
    expect(chevron.getAttribute('class')).toMatch(/pointer-events-none/)
  })

  it('is a 44 px touch target below 1024 px', () => {
    render(
      <NativeSelect aria-label="Sort" className="h-9 rounded-full">
        <option>A</option>
      </NativeSelect>,
    )
    const select = screen.getByRole('combobox', { name: 'Sort' })
    expect(select.className).toContain('max-lg:h-11')
    // A pill variant replaces the field shape instead of fighting it.
    expect(select.className).toContain('rounded-full')
    expect(select.className).not.toContain('rounded-control')
    expect(select.className).not.toMatch(/(^| )h-10( |$)/)
  })
})

describe('SelectField', () => {
  it('labels the select, reports changes and uses the shared chevron', () => {
    const onChange = vi.fn()
    const { container } = render(
      <SelectField label="Language" value="en" onChange={onChange}>
        <option value="en">English</option>
        <option value="de">Deutsch</option>
      </SelectField>,
    )
    const select = screen.getByRole('combobox', { name: 'Language' })
    expect(select.className).toContain('max-lg:h-11')
    expect(container.querySelector('svg')).not.toBeNull()
    fireEvent.change(select, { target: { value: 'de' } })
    expect(onChange).toHaveBeenCalledWith('de')
  })
})

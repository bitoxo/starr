import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'

import { Button } from './button'

/** The classes that scale the button while it is pressed. */
function press(name: string) {
  const classes = screen.getByRole(name === 'Link' ? 'link' : 'button', { name }).className
  return classes.split(' ').filter((c) => c.includes('active:scale'))
}

describe('Button', () => {
  it('gives way when pressed, only with motion allowed and never while it is off', () => {
    render(
      <>
        <Button>Request</Button>
        <Button size="icon" aria-label="Hide" />
        <Button asChild>
          <a href="/x">Link</a>
        </Button>
      </>,
    )
    for (const name of ['Request', 'Hide', 'Link']) {
      const [only, ...more] = press(name)
      expect(more).toEqual([])
      expect(only).toMatch(/^motion-safe:/)
      expect(only).toContain('not-disabled:')
      expect(only).toContain('not-aria-disabled:')
    }
  })

  it('stands still as an open trigger, so its layer is placed on the full size', () => {
    render(<Button data-state="open">Menu</Button>)
    expect(press('Menu')[0]).toContain('not-data-[state=open]:')
  })
})

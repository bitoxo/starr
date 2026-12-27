import { render } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'

import { pillRoom } from './pillRoom'

const room = () => document.documentElement.style.getPropertyValue('--pill-room')

afterEach(() => vi.restoreAllMocks())

it('is what the header takes beyond its line, and goes with it', () => {
  const height = vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockReturnValue(98)
  const first = render(<header ref={pillRoom} />)
  expect(room()).toBe('42px')
  first.unmount()
  expect(room()).toBe('')
  height.mockReturnValue(56)
  render(<header ref={pillRoom} />)
  expect(room()).toBe('')
})

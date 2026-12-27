import { render } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { toastsAbove } from './toastsAbove'

const room = () => document.documentElement.style.getPropertyValue('--over-selection')

afterEach(() => vi.restoreAllMocks())

describe('toastsAbove', () => {
  it('makes room over a selection bar while it shows', () => {
    vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockReturnValue(60)
    const bar = <div ref={toastsAbove} style={{ position: 'sticky', bottom: 73 }} />
    const { rerender } = render(bar)
    expect(room()).toBe('145px')
    rerender(<div key="none" />)
    expect(room()).toBe('')
  })
})

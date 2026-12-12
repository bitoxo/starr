import { describe, expect, it } from 'vitest'

import { cn } from './utils'

describe('cn', () => {
  it('lets a later radius token win over an earlier radius', () => {
    expect(cn('rounded-full', 'rounded-card')).toBe('rounded-card')
    expect(cn('rounded-card', 'rounded-full')).toBe('rounded-full')
    expect(cn('rounded-control', 'rounded-panel')).toBe('rounded-panel')
  })

  it('lets a later easing token win over an earlier easing', () => {
    expect(cn('ease-out', 'ease-playful')).toBe('ease-playful')
  })

  it('keeps a size and a colour on the same text', () => {
    expect(cn('text-sm', 'text-text-2')).toBe('text-sm text-text-2')
  })
})

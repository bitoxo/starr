import { act, renderHook, waitFor } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'

import { safeInsets, useEdgePadding } from './safeArea'

const root = document.documentElement
const SIDES = ['top', 'right', 'bottom', 'left'] as const

function turn(insets: Partial<Record<(typeof SIDES)[number], number>>) {
  for (const side of SIDES) root.style.setProperty(`--safe-${side}`, `${insets[side] ?? 0}px`)
  act(() => void window.dispatchEvent(new Event('resize')))
}

describe('useEdgePadding', () => {
  afterEach(() => turn({}))

  it('is the plain padding on a screen that keeps nothing for itself', () => {
    const { result } = renderHook(() => useEdgePadding(16))
    expect(result.current).toEqual({ top: 16, right: 16, bottom: 16, left: 16 })
  })

  it('follows the screen when it turns, also while no layer is there', () => {
    turn({ top: 59, bottom: 34 })
    const { result } = renderHook(() => useEdgePadding(16))
    expect(result.current).toEqual({ top: 75, right: 16, bottom: 50, left: 16 })
    turn({ left: 59, right: 59, bottom: 21 })
    expect(result.current).toEqual({ top: 16, right: 75, bottom: 37, left: 75 })
    expect(safeInsets()).toEqual({ top: 0, right: 59, bottom: 21, left: 59 })
  })

  it('takes insets that come only after the browser announced the turn', async () => {
    const { result } = renderHook(() => useEdgePadding(0))
    act(() => void window.dispatchEvent(new Event('resize')))
    root.style.setProperty('--safe-left', '59px')
    await waitFor(() => expect(result.current.left).toBe(59))
  })
})

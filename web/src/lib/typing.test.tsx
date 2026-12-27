import { act, render, renderHook, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { useTyping } from './typing'

const frame = () => act(() => new Promise((done) => requestAnimationFrame(() => done(undefined))))

afterEach(() => vi.unstubAllGlobals())

function show() {
  render(
    <>
      <input aria-label="name" />
      <textarea aria-label="note" />
      <input type="checkbox" aria-label="tick" />
      <input readOnly aria-label="address" />
      <button type="button">save</button>
    </>,
  )
  const hook = renderHook(({ page }) => useTyping(page), { initialProps: { page: 'a' } })
  const focus = async (name: string) => {
    act(() => (screen.queryByLabelText(name) ?? screen.getByText(name)).focus())
    await frame()
    return hook.result.current
  }
  return { hook, focus }
}

describe('useTyping', () => {
  it('is on in a text field and off elsewhere', async () => {
    const { focus } = show()
    expect(await focus('name')).toBe(true)
    expect(await focus('note')).toBe(true)
    expect(await focus('save')).toBe(false)
    expect(await focus('tick')).toBe(false)
    expect(await focus('address')).toBe(false)
  })

  it('ends with a page whose field went away', async () => {
    const { hook, focus } = show()
    const { unmount } = render(<input aria-label="search" />)
    expect(await focus('search')).toBe(true)
    unmount()
    hook.rerender({ page: 'b' })
    await frame()
    expect(hook.result.current).toBe(false)
  })

  it('ends when the keyboard is closed while the field keeps the focus', async () => {
    const viewport = Object.assign(new EventTarget(), { height: 300, scale: 1 })
    vi.stubGlobal('visualViewport', viewport)
    vi.stubGlobal('innerHeight', 800)
    const { hook, focus } = show()
    await focus('name')
    act(() => void viewport.dispatchEvent(new Event('resize')))
    expect(hook.result.current).toBe(true)
    // The search has put its words into the address meanwhile.
    hook.rerender({ page: 'b' })
    await frame()
    expect(hook.result.current).toBe(true)
    viewport.height = 800
    act(() => void viewport.dispatchEvent(new Event('resize')))
    expect(hook.result.current).toBe(false)
    // A tap elsewhere, on the menu that is back for example, is no typing.
    act(() => void document.dispatchEvent(new Event('pointerdown', { bubbles: true })))
    hook.rerender({ page: 'c' })
    await frame()
    expect(hook.result.current).toBe(false)
  })
})

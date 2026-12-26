import { act, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { mockReducedMotion } from '@/test/motion'

import { MAX_CHANGES, MAX_ROWS, useRows } from './rows'

type Item = { id: number; name?: string }
const some = (...ids: number[]): Item[] => ids.map((id) => ({ id }))
const upTo = (n: number) => some(...Array.from({ length: n }, (_, i) => i + 1))

function List({
  items,
  scope,
  opens,
}: {
  items: Item[]
  scope?: string
  opens?: (item: Item, before: readonly Item[]) => boolean
}) {
  const rows = useRows(items, ({ id }) => id, { scope, opens })
  return rows.map(({ key, item, motion }) => (
    <i key={key}>{`${item.id}${item.name ?? ''}${motion === 'still' ? '' : `:${motion}`} `}</i>
  ))
}

function list(items: Item[]) {
  const { container, rerender } = render(<List items={items} />)
  return {
    text: () => container.textContent?.trim(),
    show: (next: Item[], props: Omit<Parameters<typeof List>[0], 'items'> = {}) =>
      rerender(<List items={next} {...props} />),
  }
}

describe('useRows', () => {
  beforeEach(() => vi.useFakeTimers())
  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
  })
  const settle = () => act(() => vi.advanceTimersByTime(320))

  it('starts still, keeps a row that went in its place for a moment, then lets it go', () => {
    const { text, show } = list(some(1, 2, 3))
    expect(text()).toBe('1 2 3')
    show(some(1, 3))
    expect(text()).toBe('1 2:leaving 3')
    settle()
    expect(text()).toBe('1 3')
  })

  it('keeps the first and the last in their places too, with what they said last', () => {
    const { text, show } = list([{ id: 1, name: 'a' }, { id: 2 }, { id: 3, name: 'c' }])
    show([{ id: 2, name: 'new' }])
    expect(text()).toBe('1a:leaving 2new 3c:leaving')
  })

  it('opens the place again for a row that comes back, while it leaves and after', () => {
    const { text, show } = list(some(1, 2, 3))
    show(some(1, 3))
    show(some(1, 2, 3))
    expect(text()).toBe('1 2:opening 3')
    settle()
    expect(text()).toBe('1 2 3')
    show(some(1, 3))
    settle()
    show(some(1, 2, 3))
    expect(text()).toBe('1 2:opening 3')
  })

  it('shows a new row at once, and opens its place only when asked to', () => {
    const { text, show } = list(some(1))
    show(some(2, 1))
    expect(text()).toBe('2 1')
    show(some(3, 2, 1), { opens: ({ id }, before) => id === 3 && before.length === 2 })
    expect(text()).toBe('3:opening 2 1')
  })

  it('takes new contents of the same rows without a move', () => {
    const { text, show } = list([{ id: 1, name: 'a' }])
    show([{ id: 1, name: 'b' }])
    expect(text()).toBe('1b')
  })

  it('switches without motion when what is shown was changed as a whole', () => {
    const { text, show } = list(some(1, 2))
    show(some(2), { scope: 'music' })
    expect(text()).toBe('2')
  })

  it('switches without motion when much changes or the list is long', () => {
    const many = MAX_CHANGES + 1
    const big = list(upTo(many + 1))
    big.show(some(many + 1))
    expect(big.text()).toBe(`${many + 1}`)
    const long = list(upTo(MAX_ROWS + 1))
    long.show(upTo(MAX_ROWS))
    expect(long.text()).toBe(
      upTo(MAX_ROWS)
        .map(({ id }) => id)
        .join(' '),
    )
  })

  it('has no leaving rows with reduced motion', () => {
    mockReducedMotion(true)
    const { text, show } = list(some(1, 2))
    show(some(1))
    expect(text()).toBe('1')
    show(some(1, 2))
    expect(text()).toBe('1 2')
  })
})

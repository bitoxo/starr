import { useEffect, useState } from 'react'

import { duration, useReducedMotion } from './motion'

/*
 * Rows that leave and arrive (design README A2): one that went stays for a moment as it was, and
 * `MotionRow` fades it out and closes its place; one that comes back or that the user asked for
 * opens its place. The data is never held back: what is there shows at once, and a row that is
 * leaving is only a picture, inert and hidden from assistive technology.
 */

export type RowMotion = 'still' | 'opening' | 'leaving'
export interface ListRow<T> {
  key: string | number
  item: T
  motion: RowMotion
}

/** With more rows than this, or more of them changing at once, the list just switches. */
export const MAX_ROWS = 100
export const MAX_CHANGES = 6

interface Shown<T> {
  items: readonly T[]
  scope: string
  rows: ListRow<T>[]
  /** Every row there was: one of them that is new again came back. */
  known: ReadonlySet<string | number>
}

export function useRows<T>(
  items: readonly T[],
  keyOf: (item: T) => string | number,
  {
    scope = '',
    opens,
  }: {
    /** What is listed (filter, "Show hidden"): another one switches without motion. */
    scope?: string
    /** Whether a new row opens its place because the user did something. Others are just there. */
    opens?: (item: T, before: readonly T[]) => boolean
  } = {},
): ListRow<T>[] {
  const reduced = useReducedMotion()
  const still = (): ListRow<T>[] =>
    items.map((item) => ({ key: keyOf(item), item, motion: 'still' }))
  const start = (): Shown<T> => {
    const rows = still()
    return { items, scope, rows, known: new Set(rows.map(({ key }) => key)) }
  }
  const [last, setShown] = useState(start)
  let shown = last
  if (shown.scope !== scope) {
    shown = start()
    setShown(shown)
  } else if (!sameItems(shown.items, items)) {
    const { items: before, known, rows: old } = shown
    const mayOpen = (item: T) => known.has(keyOf(item)) || (opens?.(item, before) ?? false)
    const rows = (!reduced && moved(old, still(), mayOpen)) || still()
    shown = { items, scope, rows, known: new Set([...known, ...rows.map(({ key }) => key)]) }
    setShown(shown)
  }

  const { rows } = shown
  useEffect(() => {
    if (rows.every(({ motion }) => motion === 'still')) return
    const timer = window.setTimeout(
      () =>
        setShown((now) => ({
          ...now,
          rows: now.rows
            .filter(({ motion }) => motion !== 'leaving')
            .map((row) => (row.motion === 'still' ? row : { ...row, motion: 'still' })),
        })),
      duration('--dur-3'),
    )
    return () => window.clearTimeout(timer)
  }, [rows])
  return rows
}

function sameItems<T>(a: readonly T[], b: readonly T[]): boolean {
  return a === b || (a.length === b.length && a.every((item, i) => item === b[i]))
}

/** The rows now, with those that went in their old places; `null`: too much for motion. */
function moved<T>(
  old: ListRow<T>[],
  now: ListRow<T>[],
  opens: (item: T) => boolean,
): ListRow<T>[] | null {
  const before = new Map(old.map((row) => [row.key, row.motion]))
  const live = new Set(now.map(({ key }) => key))
  const changes =
    now.filter(({ key }) => !before.has(key)).length +
    old.filter(({ key, motion }) => motion !== 'leaving' && !live.has(key)).length
  if (Math.max(old.length, now.length) > MAX_ROWS || changes > MAX_CHANGES) return null

  const rows = now.map((row): ListRow<T> => {
    const motion = before.get(row.key)
    if (motion === 'leaving') return { ...row, motion: 'opening' }
    if (motion !== undefined) return { ...row, motion }
    return opens(row.item) ? { ...row, motion: 'opening' } : row
  })
  // Each one that went, right after the row it stood after.
  let at = -1
  for (const row of old) {
    if (live.has(row.key)) at = rows.findIndex(({ key }) => key === row.key)
    else rows.splice(++at, 0, { ...row, motion: 'leaving' })
  }
  return rows
}

/** What all rows of a section do, and so the section with them. */
export function commonMotion(rows: ListRow<unknown>[]): RowMotion {
  const [first] = rows
  return first && rows.every(({ motion }) => motion === first.motion) ? first.motion : 'still'
}

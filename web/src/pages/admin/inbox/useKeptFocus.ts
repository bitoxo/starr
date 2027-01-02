import { type RefObject, useEffect, useRef } from 'react'

import type { AttentionItem } from '@/api/attention'
import { nextAfter, type Place, PLACES } from '@/lib/inbox'
import { focusElement } from '@/lib/returnFocus'

/** The row of an entry; not one that is fading out. */
export const rowOf = (id: string) =>
  document.querySelector<HTMLElement>(`[data-item="${CSS.escape(id)}"]:not([inert])`)

/** What a row can be used by. */
const CONTROL = ':is(button:not([disabled]), a[href], input)'

export const focusRow = (row: HTMLElement, control = CONTROL) =>
  focusElement(row.querySelector<HTMLElement>(control) ?? row)

interface Was {
  element: Element
  item: string | undefined
  /** The button for several it was on, by its place. */
  together: string | undefined
}

function was(target: EventTarget | null): Was | null {
  if (!(target instanceof Element) || !target.closest('main, [data-item], [data-together]')) {
    return null
  }
  return {
    element: target,
    item: target.closest<HTMLElement>('[data-item]')?.dataset.item,
    together: target.closest<HTMLElement>('[data-together]')?.dataset.together,
  }
}

/**
 * The list changes by itself: an entry goes, changes its place, or a button for several is no
 * longer needed. If the focus was on what goes, it moves to the entry's new row, else to the next
 * one, else to `heading`. To the row itself: a key meant for what went must not act on another one.
 */
export function useKeptFocus(
  places: Record<Place, AttentionItem[]>,
  heading: RefObject<HTMLElement | null>,
) {
  const last = useRef<Was | null>(null)
  const before = useRef<AttentionItem[]>([])
  useEffect(() => {
    const onFocus = (e: FocusEvent) => {
      last.current = was(e.target)
    }
    // A press beside everything takes the focus away on purpose.
    const onPress = (e: PointerEvent) => {
      const control =
        e.target instanceof Element ? e.target.closest('button, a[href], input') : null
      last.current = was(control)
    }
    document.addEventListener('focusin', onFocus)
    document.addEventListener('pointerdown', onPress)
    return () => {
      document.removeEventListener('focusin', onFocus)
      document.removeEventListener('pointerdown', onPress)
    }
  }, [])
  useEffect(() => {
    const ordered = PLACES.flatMap((place) => places[place])
    const old = before.current
    before.current = ordered
    const from = last.current
    const active = document.activeElement
    if (!from || (active && active !== document.body && !active.closest('[inert]'))) return
    if (from.element.isConnected && !from.element.closest('[inert]')) return
    last.current = null
    const left = new Set(ordered.map(({ id }) => id))
    const gone = new Set(old.filter(({ id }) => !left.has(id)).map(({ id }) => id))
    const next = from.item
      ? left.has(from.item)
        ? from.item
        : nextAfter(old, from.item, gone)
      : (PLACES.flatMap((place) => (place === from.together ? places[place] : []))[0] ?? ordered[0])
          ?.id
    const row = next ? rowOf(next) : null
    const to = row ?? heading.current
    if (to) focusElement(to, { quiet: true })
  })
}

import {
  type MouseEvent,
  type PointerEvent,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
} from 'react'

import { duration, prefersReducedMotion } from '@/lib/motion'

/*
 * The lens of the phone's menu (design README, "Glass"): it marks the chosen item, glides to the
 * next one and follows a dragging finger. Its place is one number, `--at`, in items from the first
 * one; `index.css` moves every layer with it, by `translate` alone. Dragging is an extra: a tap,
 * the keyboard and screen readers use the links below, which know nothing of it.
 */

/** So far a finger may move and still tap. */
const DRAG_FROM = 8
/** The lens has caught up with a finger that took it up from elsewhere. */
const CATCH_UP_MS = 120
/** A click this soon after a drag belongs to the drag. */
const SWALLOW_MS = 400
/** The speed, in px per ms, at which the lens is squashed most. */
const FAST = 1.2

/** Where `x` is in a row of `count` equal items, in items from the middle of the first one. */
export function placeAt(x: number, row: { left: number; width: number }, count: number): number {
  return ((x - row.left) / row.width) * count - 0.5
}

/** The lens stays in the row; `over` says how hard the finger pulls beyond an end, -1 to 1. */
export function follow(place: number, count: number): { at: number; over: number } {
  const at = Math.max(0, Math.min(count - 1, place))
  return { at, over: Math.max(-1, Math.min(1, place - at)) }
}

/** The item a lens at `place` opens. */
export function nearest(place: number, count: number): number {
  return Math.round(follow(place, count).at)
}

interface Gesture {
  pointer: number
  startX: number
  startY: number
  row: { left: number; width: number }
  count: number
  dragging: boolean
  place: number
  lastX: number
  lastTime: number
  squash: number
}

/**
 * `row` holds `count` equal items (`data-item`), `capsule` lies around it and takes the handlers.
 * `index` is the chosen item, -1 for none of them.
 */
export function useLens(count: number, index: number) {
  const capsule = useRef<HTMLDivElement>(null)
  const row = useRef<HTMLDivElement>(null)
  const gesture = useRef<Gesture | null>(null)
  const chosen = useRef({ count: 0, index: -1 })
  const lowering = useRef(0)
  const catching = useRef(0)
  const slowing = useRef(0)
  const draggedAt = useRef(-Infinity)

  /** To the chosen item, and down again once it is there. */
  const settle = useCallback(() => {
    const el = capsule.current
    if (!el) return
    const { index } = chosen.current
    if (index >= 0) el.style.setProperty('--at', String(index))
    el.toggleAttribute('data-off', index < 0)
    window.clearTimeout(lowering.current)
    lowering.current = window.setTimeout(
      () => el.removeAttribute('data-lifted'),
      prefersReducedMotion() ? 0 : duration('--dur-3'),
    )
  }, [])

  useLayoutEffect(() => {
    const before = chosen.current
    chosen.current = { count, index }
    const el = capsule.current
    if (!el || gesture.current?.dragging) return
    const glides = before.count === count && before.index >= 0 && index >= 0
    if (glides && before.index !== index && !prefersReducedMotion()) {
      el.setAttribute('data-lifted', '')
    }
    settle()
  }, [count, index, settle])

  useEffect(
    () => () => {
      for (const timer of [lowering, catching, slowing]) window.clearTimeout(timer.current)
    },
    [],
  )

  const end = (open: boolean) => {
    const was = gesture.current
    const el = capsule.current
    gesture.current = null
    if (!was || !el) return
    el.removeAttribute('data-held')
    if (!was.dragging) return
    draggedAt.current = performance.now()
    window.clearTimeout(catching.current)
    window.clearTimeout(slowing.current)
    el.removeAttribute('data-dragging')
    for (const name of ['--pull', '--stretch', '--squash']) el.style.removeProperty(name)
    const target = nearest(was.place, count)
    const item = row.current?.querySelectorAll<HTMLElement>('[data-item]')[target]
    // With another number of items the place means another one.
    if (open && was.count === count && item && target !== chosen.current.index) {
      // The lens stays at that item; the click moves it on, or back if nothing comes of it.
      el.style.setProperty('--at', String(target))
      item.click()
      window.clearTimeout(lowering.current)
      lowering.current = window.setTimeout(settle, duration('--dur-3'))
    } else settle()
  }

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (!event.isPrimary || event.button !== 0 || !row.current) return
    end(false)
    draggedAt.current = -Infinity
    // Read once: nothing below it changes its place during the gesture.
    const { left, width } = row.current.getBoundingClientRect()
    if (width === 0) return
    gesture.current = {
      pointer: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      row: { left, width },
      count,
      dragging: false,
      place: 0,
      lastX: event.clientX,
      lastTime: event.timeStamp,
      squash: 0,
    }
    const el = event.currentTarget
    el.style.setProperty('--finger', String((event.clientX - left) / width))
    el.setAttribute('data-held', '')
  }

  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const now = gesture.current
    if (!now || event.pointerId !== now.pointer) return
    // The button came up where nobody told us.
    if (event.buttons === 0) return end(false)
    const el = event.currentTarget
    if (!now.dragging) {
      const dx = Math.abs(event.clientX - now.startX)
      if (dx < DRAG_FROM || dx < Math.abs(event.clientY - now.startY)) return
      now.dragging = true
      // Only now: captured from the start, the pointer's click would miss the link.
      el.setPointerCapture?.(event.pointerId)
      window.clearTimeout(lowering.current)
      el.removeAttribute('data-off')
      el.setAttribute('data-lifted', '')
      el.setAttribute('data-dragging', 'catching-up')
      catching.current = window.setTimeout(() => el.setAttribute('data-dragging', ''), CATCH_UP_MS)
    }
    now.place = placeAt(event.clientX, now.row, count)
    const { at, over } = follow(now.place, count)
    const speed =
      Math.abs(event.clientX - now.lastX) / Math.max(1, event.timeStamp - now.lastTime) / FAST
    now.squash = now.squash * 0.6 + Math.min(1, speed) * 0.4
    now.lastX = event.clientX
    now.lastTime = event.timeStamp
    el.style.setProperty('--at', at.toFixed(4))
    el.style.setProperty('--finger', ((event.clientX - now.row.left) / now.row.width).toFixed(4))
    el.style.setProperty('--pull', over.toFixed(3))
    el.style.setProperty('--stretch', Math.abs(over).toFixed(3))
    el.style.setProperty('--squash', now.squash.toFixed(2))
    // A finger that rests sends nothing.
    window.clearTimeout(slowing.current)
    slowing.current = window.setTimeout(() => {
      now.squash = 0
      el.style.setProperty('--squash', '0')
    }, 80)
  }

  const onlyMine = (then: () => void) => (event: PointerEvent<HTMLDivElement>) => {
    if (gesture.current?.pointer === event.pointerId) then()
  }

  return {
    capsule,
    row,
    handlers: {
      onPointerDown,
      onPointerMove,
      onPointerUp: onlyMine(() => end(true)),
      onPointerCancel: onlyMine(() => end(false)),
      onLostPointerCapture: (event: PointerEvent<HTMLDivElement>) => {
        // A finger belongs to the link it touched until the capsule takes it over.
        if (event.target === event.currentTarget) onlyMine(() => end(false))(event)
      },
      onPointerLeave: onlyMine(() => {
        if (!gesture.current?.dragging) end(false)
      }),
      onClickCapture: (event: MouseEvent<HTMLDivElement>) => {
        // `detail` is 0 for the keyboard and for the click of `end`.
        if (event.detail === 0 || performance.now() - draggedAt.current > SWALLOW_MS) return
        event.preventDefault()
        event.stopPropagation()
      },
    },
  }
}

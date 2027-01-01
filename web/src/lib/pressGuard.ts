/*
 * A second press does nothing (design README A2). After an action its row or button may go, and what
 * follows slides or jumps under the pointer, or gets the focus: the second press of a double click,
 * a second tap or a key held down would act on that instead. Such a press is dropped.
 */

/** For a control that takes one press of a double click even where it stays. */
export const ONE_PRESS = { 'data-one-press': '' }

/** Presses closer together than this are one: a double click takes up to 500 ms. */
const SAME_PRESS = 550

/** What follows takes its place within `--dur-3`: nobody has meant it before. */
const SETTLED = 350

/** A double click or double tap hits the same spot, give or take a finger. */
const SAME_SPOT = 24

const CONTROL =
  'a[href], button, input, label, select, summary, textarea, [role="button"], [role="option"], [role^="menuitem"]'

/** In a row that is fading out, or in a layer that is closing and already lets presses through. */
const LEAVING =
  '[inert], :is([role="dialog"], [role="alertdialog"], [role="menu"], [data-slot$="overlay"], [data-slot$="veil"])[data-state="closed"]'

/**
 * For a place that stays while what it is about changes, like a detail panel: another `subject`
 * makes its buttons other ones.
 */
export const pressSubject = (subject: string) => ({ 'data-press-subject': subject })

const subjectOf = (control: Element) =>
  control.closest('[data-press-subject]')?.getAttribute('data-press-subject')

interface Press {
  control: Element
  subject: string | null | undefined
  /** The pointer was on it; not so for a box whose label was clicked. */
  inside: boolean
  x: number
  y: number
  /** Until when another one belongs to it. */
  until: number
}

type Click = Pick<
  MouseEvent,
  | 'isTrusted'
  | 'detail'
  | 'clientX'
  | 'clientY'
  | 'target'
  | 'preventDefault'
  | 'stopImmediatePropagation'
>

/** Still there, but no longer where it was pressed: its row moved, another one took its place. */
function away({ control, x, y }: Pick<Press, 'control' | 'x' | 'y'>) {
  const { left, right, top, bottom } = control.getBoundingClientRect()
  return (
    x < left - SAME_SPOT || x > right + SAME_SPOT || y < top - SAME_SPOT || y > bottom + SAME_SPOT
  )
}

/** The control is no longer there for a second press. */
const gone = ({ control, subject }: Press) =>
  !control.isConnected || control.closest(LEAVING) !== null || subjectOf(control) !== subject

type Key = Pick<
  KeyboardEvent,
  'key' | 'repeat' | 'target' | 'preventDefault' | 'stopImmediatePropagation'
>

function drop(event: Pick<Event, 'preventDefault' | 'stopImmediatePropagation'>) {
  event.preventDefault()
  event.stopImmediatePropagation()
}

export function pressGuard() {
  let last: Press | null = null
  /** Where the Enter or Space that is down was pressed. */
  let held: EventTarget | null = null
  const leaving = new MutationObserver(() => {
    if (!last || !gone(last)) return
    last.until = Math.max(last.until, performance.now() + SETTLED)
    leaving.disconnect()
  })

  return {
    onClick(event: Click) {
      // `element.click()` is no press.
      if (!event.isTrusted || !(event.target instanceof Element)) return
      const { detail, clientX: x, clientY: y } = event
      const now = performance.now()
      // Without a click count it came from the keyboard, which has no spot.
      const near = (press: Press) =>
        detail === 0 || Math.hypot(x - press.x, y - press.y) <= SAME_SPOT
      const control = event.target.closest(CONTROL) ?? event.target
      const again = (press: Press) =>
        gone(press) ||
        (detail > 0 && press.inside && away(press)) ||
        (press.control === control && control.matches('[data-one-press]'))
      if (last && now < last.until && near(last) && again(last)) {
        drop(event)
        last.until = now + SAME_PRESS
        return
      }
      last = {
        control,
        subject: subjectOf(control),
        inside: detail > 0 && !away({ control, x, y }),
        x,
        y,
        until: now + SAME_PRESS,
      }
      leaving.observe(document, {
        subtree: true,
        childList: true,
        attributes: true,
        attributeFilter: ['inert', 'data-state', 'data-press-subject'],
      })
    },
    onKeyDown(event: Key) {
      const press = event.key === 'Enter' || event.key === ' '
      if (press && event.repeat) {
        // Held down it is still the same press, and the focus has moved on. Menus act on the key.
        if (event.target !== held) drop(event)
        else if (last) last.until = performance.now() + SAME_PRESS
        return
      }
      held = press ? event.target : null
      // Any other key: the user has moved on.
      if (last && (!press || performance.now() >= last.until)) last = null
    },
  }
}

/** For the whole app, before anything else sees the press. */
export function guardPresses() {
  const { onClick, onKeyDown } = pressGuard()
  window.addEventListener('click', onClick, { capture: true })
  window.addEventListener('keydown', onKeyDown, { capture: true })
}

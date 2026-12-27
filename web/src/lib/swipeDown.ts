/** So far a finger may move and still tap. */
const DRAG_FROM = 8
/** Let go beyond this, or faster than that (px per ms), the sheet goes. */
const FAR = 90
const FAST = 0.5
/** After this long without a move (ms) the finger rests. */
const RESTS = 80

/**
 * The `ref` of a sheet that came from below: it follows a finger that pulls it down, and `close`s
 * when let go far enough down or fast. Pulling scrolls as usual while the part below the finger is
 * scrolled. An extra: the sheet has a button and answers to Escape.
 */
export function swipeDown(sheet: HTMLElement, close: () => void): () => void {
  let from: { x: number; y: number } | null = null
  let last = { y: 0, time: 0, speed: 0 }
  let dragging = false

  const scrolled = (target: EventTarget | null) => {
    let el = target instanceof Element ? target : null
    for (; el && sheet.contains(el); el = el.parentElement) if (el.scrollTop > 0) return true
    return false
  }
  const end = (closes: boolean) => {
    if (dragging) {
      sheet.removeAttribute('data-dragging')
      // Closing, it leaves from where the finger let go of it.
      if (closes) close()
      else sheet.style.removeProperty('translate')
    }
    from = null
    dragging = false
  }

  const onStart = (event: TouchEvent) => {
    end(false)
    const finger = event.touches[0]
    if (event.touches.length !== 1 || !finger || scrolled(event.target)) return
    from = { x: finger.clientX, y: finger.clientY }
    last = { y: finger.clientY, time: event.timeStamp, speed: 0 }
  }
  const onMove = (event: TouchEvent) => {
    const finger = event.touches[0]
    if (!from || !finger) return
    const down = finger.clientY - from.y
    if (!dragging) {
      // Upwards it scrolls, sideways it is nothing.
      if (down < 0 || Math.abs(finger.clientX - from.x) > Math.max(down, DRAG_FROM)) {
        from = null
        return
      }
      // From the first move on, or the browser starts to scroll and keeps the gesture.
      if (event.cancelable) event.preventDefault()
      if (down < DRAG_FROM) return
      dragging = true
      sheet.setAttribute('data-dragging', '')
    }
    if (event.cancelable) event.preventDefault()
    const passed = Math.max(1, event.timeStamp - last.time)
    last = { y: finger.clientY, time: event.timeStamp, speed: (finger.clientY - last.y) / passed }
    sheet.style.setProperty('translate', `0 ${Math.max(0, down)}px`)
  }
  const onEnd = (event: TouchEvent) => {
    const down = from ? last.y - from.y : 0
    // A finger that rests sends nothing.
    const speed = event.timeStamp - last.time > RESTS ? 0 : last.speed
    end(down > FAR || (down > DRAG_FROM && speed > FAST))
  }
  const onCancel = () => end(false)

  sheet.addEventListener('touchstart', onStart, { passive: true })
  sheet.addEventListener('touchmove', onMove, { passive: false })
  sheet.addEventListener('touchend', onEnd)
  sheet.addEventListener('touchcancel', onCancel)
  return () => {
    sheet.removeEventListener('touchstart', onStart)
    sheet.removeEventListener('touchmove', onMove)
    sheet.removeEventListener('touchend', onEnd)
    sheet.removeEventListener('touchcancel', onCancel)
  }
}

import { useEffect, useState } from 'react'

/*
 * Whether a text field has the focus, for what makes room for the keyboard. Phones lay the
 * keyboard over the page and leave fixed elements where they are, below it.
 */

const FIELD =
  'textarea:not([readonly]), [contenteditable]:not([contenteditable="false"]), input:not([readonly], [type="checkbox"], [type="radio"], [type="range"], [type="button"], [type="submit"], [type="reset"], [type="file"], [type="color"], [type="image"])'

const inField = () => document.activeElement?.matches(FIELD) ?? false

/** `page` changes with every page: a field that went away with its page tells nobody. */
export function useTyping(page: string): boolean {
  const [typing, setTyping] = useState(false)
  useEffect(() => {
    let frame = 0
    // A frame later: on the way from one field to the next neither has the focus.
    const look = () => {
      cancelAnimationFrame(frame)
      frame = requestAnimationFrame(() => setTyping(inField()))
    }
    // Android's Back closes the keyboard and leaves the focus in the field.
    const viewport = window.visualViewport
    const isCovered = () =>
      !!viewport && viewport.height * viewport.scale < window.innerHeight * 0.8
    let keyboard = isCovered()
    const onViewport = () => {
      const covered = isCovered()
      if (covered === keyboard) return
      keyboard = covered
      setTyping(covered && inField())
    }
    look()
    document.addEventListener('focusin', look)
    document.addEventListener('focusout', look)
    viewport?.addEventListener('resize', onViewport)
    return () => {
      cancelAnimationFrame(frame)
      document.removeEventListener('focusin', look)
      document.removeEventListener('focusout', look)
      viewport?.removeEventListener('resize', onViewport)
    }
  }, [])
  // Only ends it: a search changes the address while its field has the focus.
  useEffect(() => {
    const frame = requestAnimationFrame(() => {
      if (!inField()) setTyping(false)
    })
    return () => cancelAnimationFrame(frame)
  }, [page])
  return typing
}

import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

/**
 * Puts `text` on the clipboard and says whether it got there. Over plain HTTP browsers have no
 * `navigator.clipboard`; there the older copy command does it, which works only within a click.
 */
export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text)
    return true
  } catch {
    // No clipboard (plain HTTP) or not allowed.
    return copyBySelection(text)
  }
}

/**
 * Selects a hidden element rather than a textarea: that takes no focus, which a dialog would
 * fight over. WebKit copies nothing without a selection.
 */
function copyBySelection(text: string): boolean {
  const source = document.createElement('span')
  source.textContent = text
  source.ariaHidden = 'true'
  source.style.cssText =
    'position:fixed;top:0;opacity:0;white-space:pre;-webkit-user-select:text;user-select:text'
  // The text alone, without the styles a selection takes along.
  let copied = false
  const onCopy = (event: ClipboardEvent) => {
    event.preventDefault()
    event.stopImmediatePropagation()
    event.clipboardData?.setData('text/plain', text)
    copied = true
  }
  document.body.append(source)
  document.addEventListener('copy', onCopy, true)
  try {
    selectText(source)
    return document.execCommand('copy') && copied
  } catch {
    return false
  } finally {
    document.removeEventListener('copy', onCopy, true)
    getSelection()?.removeAllRanges()
    source.remove()
  }
}

/** Selects `text` where it stands on its own inside `element`, else everything in it. */
export function selectText(element: Element, text?: string) {
  const nodes = document.createTreeWalker(element, NodeFilter.SHOW_TEXT)
  let node = nodes.nextNode()
  while (node && node.nodeValue !== text) node = nodes.nextNode()
  const range = document.createRange()
  range.selectNodeContents(node ?? element)
  getSelection()?.removeAllRanges()
  getSelection()?.addRange(range)
}

/** How to copy a selection by hand on this device. */
function byHand(): 'touch' | 'mac' | 'other' {
  if (window.matchMedia?.('(pointer: coarse)').matches) return 'touch'
  return /^Mac/.test(navigator.platform) ? 'mac' : 'other'
}

/**
 * For a button that copies a text the page shows. If copying fails, `select` selects that text.
 * `message` belongs into a live region: that it is copied, for a moment, or how to do it by hand.
 */
export function useCopy() {
  const { t } = useTranslation()
  const [said, setSaid] = useState<'done' | ReturnType<typeof byHand> | null>(null)
  const timer = useRef<number | undefined>(undefined)
  useEffect(() => () => window.clearTimeout(timer.current), [])
  const copy = async (text: string, select: () => void) => {
    window.clearTimeout(timer.current)
    // Emptied first, so that a live region says the same words again.
    setSaid(null)
    const done = await copyText(text)
    if (!done) select()
    setSaid(done ? 'done' : byHand())
    // Instructions stay long enough to follow them, but not until the selection is long gone.
    timer.current = window.setTimeout(() => setSaid(null), done ? 3000 : 20_000)
  }
  return {
    copy,
    copied: said === 'done',
    failed: said !== null && said !== 'done',
    message: said && t(`copy.${said}`),
  }
}

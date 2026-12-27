let region: HTMLElement | null = null
let clearing = 0

/** Long enough to be read out; nothing stale stays at the end of the page. */
const CLEAR_AFTER = 3000

/**
 * One region of the page's own, outside React: the control the news is about may be gone by the
 * time it is read. `aria-live`, not `role="status"`: an open dialog hides everything from
 * screen readers that does not carry the attribute.
 */
function theRegion(): HTMLElement {
  if (!region?.isConnected) {
    region = document.createElement('p')
    region.dataset.announcer = ''
    region.className = 'sr-only'
    region.setAttribute('aria-live', 'polite')
    document.body.append(region)
  }
  return region
}
// There from the start: what comes together with its region often goes unread.
theRegion()

/**
 * Say something once to screen readers; the same words from a second control at the same time (a
 * button and the dialog it opened) are one piece of news. Never a title or a name: private content.
 */
export function announce(text: string) {
  const el = theRegion()
  window.clearTimeout(clearing)
  clearing = window.setTimeout(() => el.replaceChildren(), CLEAR_AFTER)
  if (el.textContent !== text) el.textContent = text
}

import { prefersReducedMotion } from '@/lib/motion'

/*
 * The poster that opens a title flies into the detail cover (design README A7), through the
 * browser's view transition. Two things keep it whole while the title loads: the element that flies
 * is one of its own, which moves from the skeleton to the cover (a transition ends when its element
 * goes), and the picture stays below both until the cover's own image is there.
 */

/** The view-transition name the opening poster and the detail cover share. */
const COVER_MORPH = 'detail-cover'

/** How long the name is held at most. The flight takes 250 ms, plus a slow start. */
const HELD = 1000

/** The loaded picture of the poster that opened a title (its `?title=`). */
let flown: { title: string; src: string; radius: string } | null = null
let flyer: HTMLElement | null = null

/** The picture that flew into the detail cover of `title`, if one did. */
export function flownCover(title: string | null): string | null {
  return flown !== null && flown.title === title ? flown.src : null
}

/** The open view gives way to another of the same title (Deezer's to MusicBrainz's). */
export function passFlownCover(from: string | null, to: string) {
  if (flown !== null && flown.title === from) flown.title = to
}

/** The detail view closed: opened again without a poster (Forward), its cover enters as usual. */
export function forgetFlownCover() {
  flown = null
}

/**
 * Lends the opening poster's image the shared name, so the browser morphs it into the cover of
 * `title` (View Transitions, only with motion allowed). The detail cover takes the name back from it
 * while the new view renders (`landCover`): two elements may not share it.
 */
export function lendCoverMorph(title: string): boolean {
  flown = null
  flyer?.remove()
  flyer = null
  if (typeof document.startViewTransition !== 'function' || prefersReducedMotion()) return false
  const opener = document.activeElement
  const img = opener instanceof HTMLElement ? opener.querySelector('img') : null
  if (!img) return false
  // Not loaded yet, the image is transparent: its placeholder flies instead.
  const waiting = img.dataset.fade === 'wait'
  const image = waiting ? img.closest<HTMLElement>('[data-image-frame]') : img
  if (!image) return false
  if (!waiting) {
    flown = { title, src: img.currentSrc || img.src, radius: getComputedStyle(img).borderRadius }
  }
  image.style.setProperty('view-transition-name', COVER_MORPH)
  image.dataset.coverMorph = ''
  // Nothing took it (no cover rendered): give it up, so the next open has no duplicate name.
  window.setTimeout(() => {
    if (image.dataset.coverMorph === undefined) return
    image.style.removeProperty('view-transition-name')
    delete image.dataset.coverMorph
  }, HELD)
  return true
}

/** Takes the shared name from the poster that lent it; true when a morph is under way. */
function takeCoverMorph(): boolean {
  const lent = document.querySelectorAll<HTMLElement>('[data-cover-morph]')
  lent.forEach((el) => {
    el.style.removeProperty('view-transition-name')
    delete el.dataset.coverMorph
  })
  return lent.length > 0
}

/**
 * Lets the poster of `title` land on `target`: its skeleton first, then the cover that takes the
 * skeleton's place, also in mid-flight. Without a loaded picture the target itself takes the name.
 */
export function landCover(target: HTMLElement, title: string | null) {
  if (takeCoverMorph()) {
    if (!flown || flown.title !== title) {
      target.style.setProperty('view-transition-name', COVER_MORPH)
      window.setTimeout(() => target.style.removeProperty('view-transition-name'), HELD)
      return
    }
    const landing = document.createElement('span')
    landing.className = 'cover-flyer'
    landing.style.backgroundImage = cssUrl(flown.src)
    landing.style.borderRadius = flown.radius
    landing.style.setProperty('view-transition-name', COVER_MORPH)
    flyer = landing
    afterFlight(() => {
      landing.remove()
      if (flyer === landing) flyer = null
    })
  }
  if (flyer && flown?.title === title) target.append(flyer)
}

/** Then the cover itself shows. Nothing tells when a transition another module started is over. */
function afterFlight(done: () => void) {
  const started = performance.now()
  const flying = () =>
    document
      .getAnimations?.()
      .some(
        ({ effect }) =>
          effect instanceof KeyframeEffect && effect.pseudoElement?.includes(`(${COVER_MORPH})`),
      ) ?? false
  const check = () => {
    if (flying() && performance.now() - started < HELD) window.setTimeout(check, 50)
    else done()
  }
  window.setTimeout(check, 350)
}

export function cssUrl(src: string): string {
  return `url(${JSON.stringify(src)})`
}

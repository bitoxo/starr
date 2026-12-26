import { type ComponentPropsWithoutRef, useLayoutEffect, useRef } from 'react'

import { cn } from '@/lib/utils'

/** Addresses that were shown since the page was opened: nobody waits for them to fade in again. */
const loadedOnce = new Set<string>()

// The browser remembers 250 requests by default; a long visit loads more covers than that.
performance.setResourceTimingBufferSize?.(5000)

/** How often the waiting images are looked at, in case a load event never came. */
const RECHECK = 1000
const waiting = new Set<() => void>()
let recheck: number | undefined

/** Has `check` called now and then until it is taken off again; one timer for all images. */
function watch(check: () => void) {
  waiting.add(check)
  recheck ??= window.setInterval(() => waiting.forEach((each) => each()), RECHECK)
}

function unwatch(check: () => void) {
  waiting.delete(check)
  if (waiting.size > 0) return
  window.clearInterval(recheck)
  recheck = undefined
}

function isLoaded(img: HTMLImageElement): boolean {
  return img.complete && img.naturalWidth > 0
}

/**
 * Whether a just loaded image came out of the browser's cache, also after asking whether it is
 * still current: less went over the network than the image is long.
 */
function fromCache(url: string): boolean {
  if (loadedOnce.has(url)) return true
  const entry = performance.getEntriesByName?.(url, 'resource').at(-1) as
    PerformanceResourceTiming | undefined
  return entry !== undefined && entry.transferSize < entry.encodedBodySize
}

/**
 * An image that fades in once it is loaded (opacity only, `--dur-2`; at once under reduced motion).
 * One from the browser's cache is there at once. Until then, and when it fails, it is transparent:
 * what lies below it shows (`FramedImage` brings that along). It is only ever hidden while
 * it demonstrably is not loaded, so a missed load event cannot leave it invisible.
 */
export function FadeImage(props: ComponentPropsWithoutRef<'img'>) {
  // A new address is a new image: the old one must not stand in for it.
  return <Fade key={`${props.src} ${props.srcSet}`} {...props} />
}

function Fade({ className, ...props }: ComponentPropsWithoutRef<'img'>) {
  const node = useRef<HTMLImageElement>(null)
  // Straight on the element: no second render per image, and no frame in between.
  useLayoutEffect(() => {
    const img = node.current
    if (!img) return
    const show = (fade: boolean) => {
      stop()
      if (fade) img.dataset.fade = 'in'
      else delete img.dataset.fade
      loadedOnce.add(img.currentSrc || img.src)
    }
    const onLoad = () => show(!fromCache(img.currentSrc || img.src))
    const check = () => {
      if (isLoaded(img)) show(false)
    }
    // It failed: there is nothing to wait for (a later load still shows it).
    const onError = () => unwatch(check)
    let stopped = false
    const stop = () => {
      stopped = true
      unwatch(check)
      img.removeEventListener('load', onLoad)
      img.removeEventListener('error', onError)
    }
    img.dataset.fade = 'wait'
    img.addEventListener('load', onLoad)
    img.addEventListener('error', onError)
    watch(check)
    check()
    // With a `srcset` even an image in memory is only chosen in a microtask, still before the
    // next frame.
    queueMicrotask(() => {
      if (!stopped) check()
    })
    return stop
  }, [])
  return (
    <img
      {...props}
      ref={node}
      className={cn(
        'data-[fade=wait]:opacity-0 motion-safe:data-[fade=in]:transition-opacity motion-safe:data-[fade=in]:duration-(--dur-2) motion-safe:data-[fade=in]:ease-out',
        className,
      )}
    />
  )
}

/**
 * A `FadeImage` on its placeholder, a plain `night-2` tile. `className` gives the tile its size,
 * shape and corners; the image fills it.
 */
export function FramedImage({ className, ...props }: ComponentPropsWithoutRef<'img'>) {
  return (
    <span data-image-frame className={cn('relative block bg-night-2', className)}>
      <FadeImage {...props} className="absolute inset-0 size-full rounded-[inherit] object-cover" />
    </span>
  )
}

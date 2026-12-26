import { act, fireEvent, render } from '@testing-library/react'
import { StrictMode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { FadeImage, FramedImage } from './FadeImage'

/** jsdom loads nothing: says for every image whether the browser has it already. */
let there = false
let entries: Partial<PerformanceResourceTiming>[] = []

beforeEach(() => {
  there = false
  entries = []
  vi.spyOn(HTMLImageElement.prototype, 'complete', 'get').mockImplementation(() => there)
  vi.spyOn(HTMLImageElement.prototype, 'naturalWidth', 'get').mockImplementation(() =>
    there ? 342 : 0,
  )
  performance.getEntriesByName = () => entries as PerformanceEntryList
})

afterEach(() => {
  vi.restoreAllMocks()
  vi.useRealTimers()
  // @ts-expect-error -- back to the prototype's own
  delete performance.getEntriesByName
})

function show(src: string) {
  const { container, ...view } = render(<FadeImage src={src} alt="" />)
  return { ...view, img: () => container.querySelector('img') as HTMLImageElement }
}

describe('FadeImage', () => {
  it('waits transparent, then fades in once loaded, opacity only', () => {
    const { img } = show('/fresh.jpg')
    expect(img().dataset.fade).toBe('wait')
    expect(img().className).toContain('data-[fade=wait]:opacity-0')
    fireEvent.load(img())
    expect(img().dataset.fade).toBe('in')
    // Only with motion allowed: reduced motion shows it at once.
    expect(img().className).toContain('motion-safe:data-[fade=in]:transition-opacity')
    expect(img().className).not.toMatch(/(^|\s)(data-\[fade=in\]:)?transition/)
  })

  it('shows an image the browser already has at once, without a load event', () => {
    there = true
    const { img } = show('/in-memory.jpg')
    expect(img().dataset.fade).toBeUndefined()
  })

  it('shows an image at once whose srcset the browser resolves only in a microtask', async () => {
    const { img } = show('/srcset.jpg')
    expect(img().dataset.fade).toBe('wait')
    there = true
    await Promise.resolve()
    expect(img().dataset.fade).toBeUndefined()
  })

  it('does not fade an image again that was loaded before', () => {
    const first = show('/again.jpg')
    fireEvent.load(first.img())
    first.unmount()
    const second = show('/again.jpg')
    fireEvent.load(second.img())
    expect(second.img().dataset.fade).toBeUndefined()
  })

  it.each([
    ['from the disk cache', 0],
    ['the server only confirmed (304)', 300],
  ])('does not fade an image %s after a reload', (_, transferSize) => {
    entries = [{ transferSize, encodedBodySize: 4000 }]
    const { img } = show(`/disk-${transferSize}.jpg`)
    fireEvent.load(img())
    expect(img().dataset.fade).toBeUndefined()
  })

  it('shows an image whose load event was missed', () => {
    vi.useFakeTimers()
    const { img } = show('/missed.jpg')
    act(() => void vi.advanceTimersByTime(3000))
    expect(img().dataset.fade).toBe('wait')
    there = true
    act(() => void vi.advanceTimersByTime(1000))
    expect(img().dataset.fade).toBeUndefined()
    expect(vi.getTimerCount()).toBe(0)
  })

  it('stays transparent when it fails, so the placeholder shows, and tells the caller', () => {
    vi.useFakeTimers()
    const onError = vi.fn()
    const { container } = render(<FramedImage src="/gone.jpg" alt="" onError={onError} />)
    const img = container.querySelector('img') as HTMLImageElement
    fireEvent.error(img)
    expect(img.dataset.fade).toBe('wait')
    expect(onError).toHaveBeenCalledOnce()
    // Nothing keeps looking at it.
    expect(vi.getTimerCount()).toBe(0)
    expect(container.querySelector('[data-image-frame]')?.className).toContain('bg-night-2')
  })

  it('fades an image that comes over the network', () => {
    entries = [{ transferSize: 4300, encodedBodySize: 4000 }]
    const { img } = show('/network.jpg')
    fireEvent.load(img())
    expect(img().dataset.fade).toBe('in')
  })

  it('shares one timer among all waiting images', () => {
    vi.useFakeTimers()
    const first = show('/timer-1.jpg')
    show('/timer-2.jpg')
    expect(vi.getTimerCount()).toBe(1)
    first.unmount()
    expect(vi.getTimerCount()).toBe(1)
  })

  it('starts over with a new address, never showing the old image for it', () => {
    const { img, rerender } = show('/one.jpg')
    fireEvent.load(img())
    const old = img()
    rerender(<FadeImage src="/two.jpg" alt="" />)
    expect(img()).not.toBe(old)
    expect(img().dataset.fade).toBe('wait')
  })

  it('fades in under StrictMode, too, and leaves no timer behind', () => {
    vi.useFakeTimers()
    const { container, unmount } = render(
      <StrictMode>
        <FadeImage src="/strict.jpg" alt="" />
      </StrictMode>,
    )
    const img = container.querySelector('img') as HTMLImageElement
    fireEvent.load(img)
    expect(img.dataset.fade).toBe('in')
    unmount()
    expect(vi.getTimerCount()).toBe(0)
  })
})

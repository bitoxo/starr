import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { toast } from 'sonner'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { Toaster } from '@/components/ui/sonner'

const over = () => document.documentElement.style.getPropertyValue('--over-pressed')
const at = (left: number, top: number, width: number, height: number) =>
  new DOMRect(left, top, width, height)

/** A window of 1440 × 900 with the messages in its lower right corner, each 100 px high. */
function place(buttons: Record<string, DOMRect>) {
  vi.stubGlobal('innerHeight', 900)
  vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockReturnValue(100)
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    if (this.matches('[data-sonner-toaster]')) return at(1060, 876, 356, 0)
    return buttons[this.textContent ?? ''] ?? at(0, 0, 0, 0)
  })
}

async function press(name: string, message: string) {
  fireEvent.click(screen.getByRole('button', { name, hidden: true }))
  act(() => void toast(message))
  await screen.findByText(message)
}
/** The frame after the message came. */
const settled = () => act(() => new Promise((done) => setTimeout(done, 50)))

afterEach(() => {
  act(() => void toast.dismiss())
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

describe('messages and the button just pressed', () => {
  it('stand above a button they would cover, and only then', async () => {
    place({ Pause: at(1200, 800, 180, 40), Save: at(300, 800, 180, 40) })
    render(
      <>
        <button>Pause</button>
        <button>Save</button>
        <Toaster />
      </>,
    )
    await press('Pause', 'Paused.')
    await waitFor(() => expect(over()).toBe('112px'))
    await press('Save', 'Saved.')
    await waitFor(() => expect(over()).toBe(''))
  })

  it('look at the button that opened a dialog once the dialog closes', async () => {
    place({ Pause: at(1200, 800, 180, 40), Confirm: at(700, 500, 100, 40) })
    render(
      <>
        <button>Pause</button>
        <div role="dialog" data-state="closed">
          <button>Confirm</button>
        </div>
        <Toaster />
      </>,
    )
    fireEvent.click(screen.getByRole('button', { name: 'Pause' }))
    await press('Confirm', 'Paused.')
    await waitFor(() => expect(over()).toBe('112px'))
  })

  it('stay in their corner where there is no room above the button', async () => {
    place({ Pause: at(1200, 90, 180, 790) })
    render(
      <>
        <button>Pause</button>
        <Toaster />
      </>,
    )
    await press('Pause', 'Paused.')
    await settled()
    expect(over()).toBe('')
  })
})

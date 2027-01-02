import { act, fireEvent, screen, waitFor } from '@testing-library/react'
import { useState } from 'react'
import { toast } from 'sonner'
import { afterEach, expect, it, vi } from 'vitest'

import { Sheet, SheetContent, SheetTitle } from '@/components/ui/sheet'
import { Toaster } from '@/components/ui/sonner'
import { renderWithProviders } from '@/test/render'

import { showUndoToast } from './undo'

function Page() {
  const [open, setOpen] = useState(true)
  return (
    <>
      <Sheet open={open} onOpenChange={setOpen}>
        <SheetContent aria-describedby={undefined}>
          <SheetTitle>Album</SheetTitle>
          <button>Inside</button>
        </SheetContent>
      </Sheet>
      <button>Outside</button>
      <Toaster />
    </>
  )
}

afterEach(() => act(() => void toast.dismiss()))

it('lets Undo be used while a sheet is open, and leaves the sheet open', async () => {
  const onUndo = vi.fn()
  // A message can be swiped away; jsdom has no such capture.
  Object.assign(HTMLElement.prototype, { setPointerCapture: () => undefined })
  renderWithProviders(<Page />)
  await screen.findByRole('button', { name: 'Inside' })
  // The layer listens for presses from the next moment on.
  await act(() => new Promise((done) => setTimeout(done, 10)))
  // From nowhere: nothing gets the focus back by itself.
  act(() => (document.activeElement as HTMLElement).blur())
  act(() => void showUndoToast({ message: 'Kept.', onUndo }))
  const undo = await screen.findByRole('button', { name: /Undo/, hidden: true })
  act(() => undo.focus())
  expect(document.activeElement).toBe(undo)
  fireEvent.pointerDown(undo)
  fireEvent.click(undo)
  expect(onUndo).toHaveBeenCalledOnce()
  expect(screen.getByRole('dialog', { name: 'Album' })).toBeTruthy()
  // The rest of the page stays out of reach.
  act(() => screen.getByText('Outside').focus())
  expect(document.activeElement?.closest('[role="dialog"]')).toBeTruthy()
  fireEvent.pointerDown(document.body)
  fireEvent.click(document.body)
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
})

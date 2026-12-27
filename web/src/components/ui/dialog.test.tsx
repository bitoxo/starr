import { act, fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { mockExitAnimations } from '@/test/exit'

import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from './dialog'

function open(withForm: boolean) {
  const inner = (
    <>
      <DialogHeader>
        <DialogTitle>Edit Radarr</DialogTitle>
        <DialogDescription>Change the connection.</DialogDescription>
      </DialogHeader>
      <DialogBody>
        <label>
          Address <input />
        </label>
      </DialogBody>
      <DialogFooter>
        <button type="submit">Save</button>
      </DialogFooter>
    </>
  )
  render(
    <Dialog open>
      <DialogContent>{withForm ? <form>{inner}</form> : inner}</DialogContent>
    </Dialog>,
  )
  return screen.getByRole('dialog')
}

describe('DialogContent', () => {
  it('is bounded by the viewport with a margin, and scrolls itself as a last resort', () => {
    const dialog = open(false)
    expect(dialog.className).toContain('max-h-[calc(var(--safe-height)-48px)]')
    expect(dialog.className).toContain('overflow-y-auto')
    expect(dialog.className).toContain('flex-col')
  })

  it('keeps header and footer in place while only the body scrolls', () => {
    const dialog = open(false)
    const body = dialog.querySelector('[data-slot="dialog-body"]')
    expect(body?.className).toContain('overflow-y-auto')
    expect(body?.className).toContain('min-h-0')
    expect(dialog.querySelector('[data-slot="dialog-header"]')?.className).toContain('shrink-0')
    expect(dialog.querySelector('[data-slot="dialog-footer"]')?.className).toContain('shrink-0')
    expect(body?.contains(screen.getByRole('textbox'))).toBe(true)
    expect(body?.contains(screen.getByRole('button', { name: 'Save' }))).toBe(false)
  })

  it('passes the bounds through a form that wraps header, body and footer', () => {
    const dialog = open(true)
    expect(dialog.className).toContain('[&>form]:min-h-0')
    expect(dialog.className).toContain('[&>form]:flex-col')
  })
})

describe('Dialog while it closes', () => {
  afterEach(() => {
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
  })

  it('keeps its content, takes no second submit, and is gone afterwards', () => {
    const exit = mockExitAnimations()
    const onSubmit = vi.fn()
    function Edit() {
      const [name, setName] = useState<string | null>('Radarr')
      return (
        <Dialog open={name !== null} onOpenChange={(open) => !open && setName(null)}>
          <DialogContent aria-describedby={undefined}>
            <DialogTitle>Edit</DialogTitle>
            {name && (
              <form
                onSubmit={(event) => {
                  event.preventDefault()
                  onSubmit(name)
                  setName(null)
                }}
              >
                {name}
                <button type="submit">Save</button>
              </form>
            )}
          </DialogContent>
        </Dialog>
      )
    }
    render(<Edit />)
    const dialog = screen.getByRole('dialog')
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    expect(dialog.getAttribute('data-state')).toBe('closed')
    expect(dialog.textContent).toContain('Radarr')
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    expect(onSubmit).toHaveBeenCalledOnce()
    exit.finish(dialog)
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  /** Same z-index: what comes later in the page lies on top. */
  const veilIsBehind = () =>
    document
      .querySelector('[data-slot=dialog-overlay]')!
      .compareDocumentPosition(screen.getByRole('dialog')) === Node.DOCUMENT_POSITION_FOLLOWING

  it('starts anew when it is opened again meanwhile', async () => {
    mockExitAnimations()
    function Rows() {
      const [row, setRow] = useState<string | null>(null)
      return (
        <>
          <button type="button" onClick={() => setRow('A')}>
            Open A
          </button>
          <button type="button" onClick={() => setRow('B')}>
            Open B
          </button>
          <Dialog open={row !== null} onOpenChange={(open) => !open && setRow(null)}>
            <DialogContent aria-describedby={undefined}>
              <DialogTitle>{row}</DialogTitle>
              <input aria-label="Name" />
            </DialogContent>
          </Dialog>
        </>
      )
    }
    render(<Rows />)
    const [a, b] = screen.getAllByRole('button')
    fireEvent.click(a!)
    expect(veilIsBehind()).toBe(true)
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'typed for A' } })
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' })
    expect(screen.getByRole('dialog').getAttribute('data-state')).toBe('closed')
    act(() => b!.focus())
    fireEvent.click(b!)
    // Past the old one's focus return.
    await act(() => new Promise((done) => setTimeout(done, 10)))
    const dialog = screen.getByRole('dialog', { name: 'B' })
    expect(screen.getByRole('textbox')).toHaveProperty('value', '')
    expect(dialog.contains(document.activeElement)).toBe(true)
    expect(veilIsBehind()).toBe(true)
  })
})

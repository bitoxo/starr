import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { mockExitAnimations } from '@/test/exit'

import { ConfirmDialog } from './ConfirmDialog'

function Remove({ onConfirm, phrase }: { onConfirm: () => void; phrase?: string }) {
  const [open, setOpen] = useState(false)
  return (
    <main>
      <h1>Services</h1>
      <button type="button" onClick={() => setOpen(true)}>
        Remove Kino
      </button>
      <ConfirmDialog
        open={open}
        onOpenChange={setOpen}
        title="Remove Kino?"
        description="Movies stop taking requests."
        confirmLabel="Remove"
        confirmPhrase={phrase}
        onConfirm={() => {
          onConfirm()
          setOpen(false)
        }}
      />
    </main>
  )
}

function openWith(phrase?: string) {
  const onConfirm = vi.fn()
  render(<Remove onConfirm={onConfirm} phrase={phrase} />)
  const opener = screen.getByRole('button', { name: 'Remove Kino' })
  act(() => opener.focus())
  fireEvent.click(opener)
  return { onConfirm, opener }
}

describe('ConfirmDialog', () => {
  it('names the action and its consequences, with Cancel focused', async () => {
    openWith()
    const dialog = await screen.findByRole('alertdialog', { name: 'Remove Kino?' })
    expect(dialog.textContent).toContain('Movies stop taking requests.')
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Cancel' }))
  })

  it('needs the name typed when something in use is affected', async () => {
    const { onConfirm } = openWith('Kino')
    const remove = await screen.findByRole('button', { name: 'Remove' })
    expect(remove).toHaveProperty('disabled', true)
    fireEvent.change(screen.getByRole('textbox', { name: 'Type Kino to confirm' }), {
      target: { value: 'Kin' },
    })
    expect(remove).toHaveProperty('disabled', true)
    fireEvent.change(screen.getByRole('textbox', { name: 'Type Kino to confirm' }), {
      target: { value: 'Kino' },
    })
    fireEvent.click(remove)
    expect(onConfirm).toHaveBeenCalledOnce()
  })

  it('starts empty again on the next opening', async () => {
    const { opener } = openWith('Kino')
    fireEvent.change(await screen.findByRole('textbox', { name: 'Type Kino to confirm' }), {
      target: { value: 'Kino' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    fireEvent.click(opener)
    expect(await screen.findByRole('textbox', { name: 'Type Kino to confirm' })).toHaveProperty(
      'value',
      '',
    )
  })

  it('closes on Esc and gives focus back to the opener', async () => {
    const { opener } = openWith()
    fireEvent.keyDown(await screen.findByRole('alertdialog'), { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(document.activeElement).toBe(opener)
  })
})

describe('ConfirmDialog while it closes', () => {
  afterEach(() => {
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
  })

  /** Asks about `name`, whose data is gone as soon as it closes, like a removed row. */
  function Ask({ onConfirm }: { onConfirm: () => void }) {
    const [name, setName] = useState<string | null>(null)
    return (
      <main>
        <h1>Services</h1>
        <button type="button" onClick={() => setName('Kino')}>
          Remove Kino
        </button>
        <input aria-label="Search" />
        <ConfirmDialog
          open={name !== null}
          onOpenChange={(open) => !open && setName(null)}
          title={name ? `Remove ${name}?` : ''}
          confirmLabel="Remove"
          onConfirm={() => {
            onConfirm()
            setName(null)
          }}
        >
          {name && <p>{name} stops.</p>}
        </ConfirmDialog>
      </main>
    )
  }

  async function confirmed() {
    const exit = mockExitAnimations()
    const onConfirm = vi.fn()
    render(<Ask onConfirm={onConfirm} />)
    const opener = screen.getByRole('button', { name: 'Remove Kino' })
    act(() => opener.focus())
    fireEvent.click(opener)
    const dialog = await screen.findByRole('alertdialog')
    fireEvent.click(screen.getByRole('button', { name: 'Remove' }))
    expect(dialog.getAttribute('data-state')).toBe('closed')
    return { exit, onConfirm, opener, dialog }
  }

  it('keeps what it said until it is gone', async () => {
    const { exit, dialog } = await confirmed()
    expect(dialog.isConnected).toBe(true)
    expect(dialog.textContent).toContain('Remove Kino?')
    expect(dialog.textContent).toContain('Kino stops.')
    exit.finish(dialog)
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('takes no second answer', async () => {
    const { onConfirm } = await confirmed()
    fireEvent.click(screen.getByRole('button', { name: 'Remove' }))
    expect(onConfirm).toHaveBeenCalledOnce()
  })

  it('gives focus back to the opener at the end', async () => {
    const { exit, dialog, opener } = await confirmed()
    exit.finish(dialog)
    await waitFor(() => expect(document.activeElement).toBe(opener))
  })

  it('lies in front of its veil', () => {
    openWith()
    const veil = document.querySelector('[data-slot=confirm-veil]')!
    expect(veil.compareDocumentPosition(screen.getByRole('alertdialog'))).toBe(
      Node.DOCUMENT_POSITION_FOLLOWING,
    )
  })

  it('has Cancel focused again when it is reopened meanwhile', async () => {
    const { opener } = await confirmed()
    act(() => opener.focus())
    fireEvent.click(opener)
    await act(() => new Promise((done) => setTimeout(done, 10)))
    expect(screen.getByRole('alertdialog').getAttribute('data-state')).toBe('open')
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Cancel' }))
  })

  it('leaves focus where the user has put it meanwhile', async () => {
    const { exit, dialog } = await confirmed()
    const search = screen.getByRole('textbox', { name: 'Search', hidden: true })
    act(() => search.focus())
    expect(document.activeElement).toBe(search)
    exit.finish(dialog)
    await act(() => new Promise((done) => setTimeout(done, 10)))
    expect(document.activeElement).toBe(search)
  })
})

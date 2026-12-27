import { act, fireEvent, render, screen, within } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { Entitlement } from '@/api/members'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { CATEGORY_FLOWS, ok, renderWithProviders } from '@/test/render'

import { CopyLink, EntitlementsEditor } from './members'

const api = vi.hoisted(() => ({ GET: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

describe('CopyLink', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
    Reflect.deleteProperty(document, 'execCommand')
  })
  const click = () => act(async () => fireEvent.click(screen.getByRole('button', { name: 'Copy' })))

  it('copies over plain HTTP and says so', async () => {
    vi.stubGlobal('navigator', {})
    const execCommand = () => document.dispatchEvent(new Event('copy')) || true
    Object.assign(document, { execCommand })
    render(<CopyLink url="/join#t" label="Invitation" />)
    await click()
    expect(screen.getByRole('button', { name: 'Copied' })).toBeTruthy()
    expect(screen.getByRole('status').textContent).toBe('Copied.')
  })

  it('leaves the focus in the dialog', async () => {
    vi.stubGlobal('navigator', {})
    const execCommand = () => document.dispatchEvent(new Event('copy')) || true
    Object.assign(document, { execCommand })
    render(
      <Dialog open>
        <DialogContent aria-describedby={undefined}>
          <DialogTitle>Invitation ready</DialogTitle>
          <CopyLink url="/join#t" label="Invitation" />
        </DialogContent>
      </Dialog>,
    )
    const button = screen.getByRole('button', { name: 'Copy' })
    button.focus()
    await click()
    expect(document.activeElement).toBe(button)
    expect(within(screen.getByRole('dialog')).getByRole('status').textContent).toBe('Copied.')
  })

  it.each([
    ['MacIntel', false, /selected.*Cmd\+C/],
    ['Win32', false, /selected.*Ctrl\+C/],
    ['iPhone', true, /selected.*[Tt]ouch and hold/],
  ])('selects the link and says how to copy it (%s)', async (platform, coarse, words) => {
    vi.stubGlobal('navigator', { platform })
    vi.stubGlobal('matchMedia', () => ({ matches: coarse }))
    render(<CopyLink url="/join#t" label="Invitation" />)
    await click()
    const field = screen.getByLabelText<HTMLInputElement>('Invitation')
    expect(document.activeElement).toBe(field)
    expect(field.selectionEnd).toBe(field.value.length)
    expect(screen.getByRole('status').textContent).toMatch(words)
  })
})

describe('EntitlementsEditor', () => {
  beforeEach(() => api.GET.mockResolvedValue(ok(CATEGORY_FLOWS)))

  function Editor({ disabled }: { disabled?: boolean }) {
    const [value, setValue] = useState<Entitlement[]>([])
    return <EntitlementsEditor value={value} onChange={setValue} disabled={disabled} />
  }
  const on = (name: string) =>
    screen.getByRole('switch', { name }).getAttribute('aria-checked') === 'true'

  it('switches a category by its name too', () => {
    renderWithProviders(<Editor />)
    fireEvent.click(screen.getByText('Movies'))
    expect(on('Movies enabled')).toBe(true)
    expect(on('Series enabled')).toBe(false)
    fireEvent.click(screen.getByText('Movies'))
    expect(on('Movies enabled')).toBe(false)
  })

  it('asks before the name switches Private on', async () => {
    renderWithProviders(<Editor />)
    fireEvent.click(screen.getByText('Private'))
    const adult = () => screen.getByRole('switch', { name: 'Private enabled', hidden: true })
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }))
    expect(adult().getAttribute('aria-checked')).toBe('false')
    fireEvent.click(screen.getByText('Private'))
    fireEvent.click(await screen.findByRole('button', { name: 'Switch on for this member' }))
    expect(adult().getAttribute('aria-checked')).toBe('true')
  })

  it('does nothing while disabled', () => {
    renderWithProviders(<Editor disabled />)
    fireEvent.click(screen.getByText('Movies'))
    expect(on('Movies enabled')).toBe(false)
  })
})

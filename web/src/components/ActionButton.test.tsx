import { act, fireEvent, render, screen } from '@testing-library/react'
import { PlusIcon } from 'lucide-react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { ActionButton } from '@/components/ActionButton'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { Switch } from '@/components/ui/switch'
import { mockReducedMotion } from '@/test/motion'

beforeEach(() => {
  vi.useFakeTimers()
  mockReducedMotion(false)
})
afterEach(() => {
  document.querySelector('[data-announcer]')?.replaceChildren()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

const button = () => screen.getByRole('button', { name: 'Request' })
const phase = () => button().getAttribute('data-phase')
const wait = (ms: number) => act(() => vi.advanceTimersByTime(ms))
const said = () => document.querySelector('[data-announcer]')?.textContent ?? ''

function props(busy: boolean, onClick = vi.fn()) {
  return { busy, onClick, icon: <PlusIcon aria-hidden />, doing: 'requesting' as const }
}

describe('ActionButton', () => {
  it('shows no spinner for an answer within 150 ms', () => {
    const { rerender } = render(<ActionButton {...props(true)}>Request</ActionButton>)
    wait(149)
    expect(phase()).toBeNull()
    expect(said()).toBe('')
    rerender(<ActionButton {...props(false)}>Request</ActionButton>)
    wait(5000)
    expect(phase()).toBeNull()
    expect(document.querySelector('[data-spinner]')).toBeNull()
    expect(said()).toBe('')
  })

  it('shows that it works after 150 ms and says what is happening after 1.5 s', () => {
    render(<ActionButton {...props(true)}>Request</ActionButton>)
    wait(150)
    expect(phase()).toBe('working')
    expect(document.querySelector('[data-spinner]')).not.toBeNull()
    wait(1349)
    expect(phase()).toBe('working')
    wait(1)
    expect(phase()).toBe('late')
  })

  it('has room for what it will say from the start, so its width never changes', () => {
    const { rerender } = render(<ActionButton {...props(false)}>Request</ActionButton>)
    const reserved = () => button().querySelector('[data-working-label]')
    expect(reserved()?.getAttribute('data-working-label')).toBe('Requesting…')
    const layer = reserved()
    rerender(<ActionButton {...props(true)}>Request</ActionButton>)
    wait(2000)
    expect(reserved()).toBe(layer)
    // The name stays too: a screen reader on the button hears no other button.
    expect(button().textContent).toBe('Request')
  })

  it('keeps the focus and takes no second press while it works', () => {
    const onClick = vi.fn()
    const submit = vi.fn((event: React.FormEvent) => event.preventDefault())
    const ui = (busy: boolean) => (
      <form onSubmit={submit}>
        <ActionButton {...props(busy, onClick)} type="submit">
          Request
        </ActionButton>
      </form>
    )
    const { rerender } = render(ui(false))
    button().focus()
    fireEvent.click(button())
    expect(onClick).toHaveBeenCalledTimes(1)
    expect(submit).toHaveBeenCalledTimes(1)
    rerender(ui(true))
    expect(document.activeElement).toBe(button())
    expect(button().hasAttribute('disabled')).toBe(false)
    expect(button().getAttribute('aria-disabled')).toBe('true')
    expect(button().getAttribute('aria-busy')).toBe('true')
    fireEvent.click(button())
    expect(onClick).toHaveBeenCalledTimes(1)
    expect(submit).toHaveBeenCalledTimes(1)
  })

  it('asks for one press of a double click, also before it shows as busy', () => {
    render(<ActionButton {...props(false)}>Request</ActionButton>)
    expect(button().matches('[data-one-press]')).toBe(true)
  })

  it('is itself again after an error, and may be pressed again', () => {
    const onClick = vi.fn()
    const { rerender } = render(<ActionButton {...props(true, onClick)}>Request</ActionButton>)
    wait(2000)
    rerender(<ActionButton {...props(false, onClick)}>Request</ActionButton>)
    expect(phase()).toBeNull()
    expect(button().getAttribute('aria-disabled')).toBeNull()
    expect(button().getAttribute('aria-busy')).toBeNull()
    fireEvent.click(button())
    expect(onClick).toHaveBeenCalledTimes(1)
    // The next wait starts from the beginning.
    rerender(<ActionButton {...props(true, onClick)}>Request</ActionButton>)
    wait(149)
    expect(phase()).toBeNull()
  })

  it('announces the wait once', () => {
    render(<ActionButton {...props(true)}>Request</ActionButton>)
    wait(150)
    expect(said()).toBe('Requesting…')
    const region = document.querySelector('[data-announcer]')
    if (region) region.textContent = ''
    wait(5000)
    expect(said()).toBe('')
  })

  it('leaves no timer behind when it goes while it works', () => {
    const { unmount } = render(<ActionButton {...props(true)}>Request</ActionButton>)
    unmount()
    expect(vi.getTimerCount()).toBe(0)
  })

  it('stays focusable when the action turned it off, until focus has moved on', () => {
    // "Save" with nothing left to save: a disabled button would drop the focus to <body>.
    function Save() {
      const [saved, setSaved] = useState(false)
      return (
        <ActionButton busy={false} disabled={saved} onClick={() => setSaved(true)}>
          Request
        </ActionButton>
      )
    }
    render(<Save />)
    button().focus()
    fireEvent.click(button())
    expect(document.activeElement).toBe(button())
    expect(button().hasAttribute('disabled')).toBe(false)
    expect(button().getAttribute('aria-disabled')).toBe('true')
    fireEvent.blur(button())
    expect(button().hasAttribute('disabled')).toBe(true)
  })

  it('stays focusable too when a dialog had the focus in between', () => {
    const { rerender } = render(<ActionButton {...props(false)}>Request</ActionButton>)
    button().focus()
    fireEvent.click(button())
    // "Confirm it's you" takes the focus and gives it back.
    act(() => button().blur())
    act(() => button().focus())
    rerender(
      <ActionButton {...props(false)} disabled>
        Request
      </ActionButton>,
    )
    expect(button().hasAttribute('disabled')).toBe(false)
    expect(document.activeElement).toBe(button())
  })

  it('looks as before while another row is at work, and takes no press', () => {
    const onClick = vi.fn()
    render(
      <ActionButton {...props(false, onClick)} blocked>
        Request
      </ActionButton>,
    )
    wait(2000)
    fireEvent.click(button())
    expect(onClick).not.toHaveBeenCalled()
    expect(phase()).toBeNull()
    expect(button().getAttribute('aria-busy')).toBeNull()
    expect(button().className).not.toMatch(/(^| )opacity-50/)
  })

  it('is heard inside an open dialog, which hides the rest of the page', () => {
    render(
      <Dialog open>
        <DialogContent>
          <DialogTitle>Title</DialogTitle>
          <ActionButton {...props(true)}>Request</ActionButton>
        </DialogContent>
      </Dialog>,
    )
    wait(150)
    expect(said()).toBe('Requesting…')
    expect(document.querySelector('[data-announcer][aria-hidden]')).toBeNull()
  })

  it('clears what it said a moment later, not with the answer', () => {
    const { rerender } = render(<ActionButton {...props(true)}>Request</ActionButton>)
    wait(150)
    rerender(<ActionButton {...props(false)}>Request</ActionButton>)
    expect(said()).toBe('Requesting…')
    wait(3000)
    expect(said()).toBe('')
  })

  it('shows the wait without turning under reduced motion', () => {
    mockReducedMotion(true)
    render(<ActionButton {...props(true)}>Request</ActionButton>)
    wait(150)
    expect(phase()).toBe('working')
    const spinner = document.querySelector('[data-spinner]')
    expect(spinner).not.toBeNull()
    // Only with motion allowed.
    expect(spinner?.getAttribute('class')).toContain('motion-safe:animate-spin')
    expect(spinner?.getAttribute('class')).not.toMatch(/(^|\s)animate-spin/)
  })
})

describe('a switch at work', () => {
  it('keeps the focus, takes no second turn and shows the wait', () => {
    const change = vi.fn()
    const { rerender } = render(<Switch aria-label="On" checked onCheckedChange={change} />)
    const control = screen.getByRole('switch')
    control.focus()
    rerender(<Switch aria-label="On" checked busy onCheckedChange={change} />)
    expect(document.activeElement).toBe(control)
    expect(control.hasAttribute('disabled')).toBe(false)
    fireEvent.click(control)
    expect(change).not.toHaveBeenCalled()
    wait(150)
    expect(control.querySelector('[data-spinner]')).not.toBeNull()
    rerender(<Switch aria-label="On" checked={false} onCheckedChange={change} />)
    fireEvent.click(control)
    expect(change).toHaveBeenCalledWith(true)
  })
})

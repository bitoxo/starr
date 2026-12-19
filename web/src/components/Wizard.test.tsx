import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { expectFocusNotOnBody } from '@/test/focus'

import { Wizard, type WizardStep } from './Wizard'

/** A flow that has nothing to do with imports: the wizard must not care. */
function Flow({
  steps,
  onClose = () => {},
  onDone = () => {},
  pending = false,
}: {
  steps?: WizardStep[]
  onClose?: () => void
  onDone?: () => void
  pending?: boolean
}) {
  const [open, setOpen] = useState(false)
  const [current, setCurrent] = useState(0)
  const [name, setName] = useState('')
  const all = steps ?? [
    {
      id: 'choose',
      label: 'Choose',
      heading: 'What do you plant?',
      content: (
        <label>
          Plant <input value={name} onChange={(e) => setName(e.target.value)} />
        </label>
      ),
      next: 'Next',
      ready: name !== '',
    },
    {
      id: 'buy',
      label: 'Buy',
      heading: 'Get the seeds',
      content: <p>At the market.</p>,
      link: { href: 'https://market.example', label: 'Open the market' },
      next: 'Bought, next',
    },
    {
      id: 'wait',
      label: 'Wait',
      heading: 'Now it grows',
      content: <p>For weeks.</p>,
      close: 'Close',
      next: 'It is ripe',
    },
  ]
  return (
    <main>
      <h1>Garden</h1>
      <button type="button" onClick={() => setOpen(true)}>
        Plant
      </button>
      <Wizard
        open={open}
        title="Grow something"
        steps={all}
        current={all[current]?.id ?? ''}
        onNext={() => (current === all.length - 1 ? onDone() : setCurrent(current + 1))}
        onBack={current > 0 ? () => setCurrent(current - 1) : undefined}
        onClose={() => {
          onClose()
          setOpen(false)
        }}
        dirty={name !== '' && current === 0}
        pending={pending}
      />
    </main>
  )
}

const opened = async () => {
  const opener = screen.getByRole('button', { name: 'Plant' })
  opener.focus()
  fireEvent.click(opener)
  return screen.findByRole('dialog', { name: 'Grow something' })
}
const button = (name: string) => screen.getByRole('button', { name })
const isGold = (el: HTMLElement) => el.className.includes('bg-polaris ')
const type = (value: string) =>
  fireEvent.change(screen.getByRole('textbox', { name: 'Plant' }), { target: { value } })

afterEach(() => vi.restoreAllMocks())

describe('Wizard', () => {
  it('shows every label, marks the current step and ticks finished ones', async () => {
    render(<Flow />)
    const dialog = await opened()
    const items = () =>
      within(within(dialog).getByRole('list', { name: 'Steps' })).getAllByRole('listitem')
    expect(items().map((li) => li.textContent)).toEqual(['Choose', 'Buy', 'Wait'])
    expect(items().map((li) => li.getAttribute('aria-current'))).toEqual(['step', null, null])
    type('Beans')
    fireEvent.click(button('Next'))
    expect(items().map((li) => li.textContent)).toEqual(['Done:Choose', 'Buy', 'Wait'])
    expect(items().map((li) => li.getAttribute('aria-current'))).toEqual([null, 'step', null])
  })

  it('does not call a skipped step done', async () => {
    const steps: WizardStep[] = [
      { id: 'a', label: 'Ask', heading: 'Ask', content: null, next: 'Go', done: false },
      { id: 'b', label: 'Upload', heading: 'Upload', content: null },
    ]
    render(<Flow steps={steps} />)
    const dialog = await opened()
    fireEvent.click(button('Go'))
    const items = within(within(dialog).getByRole('list', { name: 'Steps' })).getAllByRole(
      'listitem',
    )
    expect(items.map((li) => li.textContent)).toEqual(['Ask', 'Upload'])
  })

  it('puts the focus on the heading of each step, and back on the opener at the end', async () => {
    render(<Flow />)
    await opened()
    await waitFor(() => expect(document.activeElement?.textContent).toBe('What do you plant?'))
    type('Beans')
    fireEvent.click(button('Next'))
    expect(document.activeElement).toBe(screen.getByRole('heading', { name: 'Get the seeds' }))
    fireEvent.click(button('Back'))
    expect(document.activeElement?.textContent).toBe('What do you plant?')
    fireEvent.click(button('Next'))
    fireEvent.keyDown(document.activeElement as Element, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expectFocusNotOnBody()
    expect(document.activeElement).toBe(button('Plant'))
  })

  it('moves the focus when the same step asks for something else', async () => {
    const step = (heading: string): WizardStep[] => [
      { id: 'one', label: 'One', heading, content: null, next: 'Go' },
      { id: 'two', label: 'Two', heading: 'Two', content: null },
    ]
    const { rerender } = render(<Flow steps={step('Pick a file')} />)
    await opened()
    button('Go').focus()
    rerender(<Flow steps={step('File found')} />)
    expect(document.activeElement?.textContent).toBe('File found')
  })

  it('keeps what was entered when going back', async () => {
    render(<Flow />)
    await opened()
    type('Beans')
    fireEvent.click(button('Next'))
    fireEvent.click(button('Back'))
    expect(screen.getByRole('textbox', { name: 'Plant' })).toHaveProperty('value', 'Beans')
  })

  it('has one gold button: next, the link of a step done elsewhere, or closing', async () => {
    render(<Flow />)
    const dialog = await opened()
    const gold = () =>
      Array.from(dialog.querySelectorAll<HTMLElement>('[data-slot="button"]'))
        .filter(isGold)
        .map((el) => el.textContent)
    expect(gold()).toEqual(['Next'])
    type('Beans')
    fireEvent.click(button('Next'))
    expect(gold()).toEqual(['Open the market(opens in a new tab)'])
    const link = screen.getByRole('link', { name: /Open the market/ })
    expect(link.getAttribute('target')).toBe('_blank')
    expect(link.getAttribute('rel')).toBe('noreferrer')
    fireEvent.click(button('Bought, next'))
    expect(gold()).toEqual(['Close'])
  })

  it('goes on only when the step is ready and nothing is at work, also with Enter', async () => {
    const onDone = vi.fn()
    const last = (ready: boolean): WizardStep[] => [
      { id: 'a', label: 'A', heading: 'A', content: null, next: 'Go', ready },
    ]
    const { rerender } = render(<Flow steps={last(false)} onDone={onDone} />)
    const dialog = await opened()
    const submit = () => fireEvent.submit(dialog.querySelector('form') as HTMLFormElement)
    expect(button('Go')).toHaveProperty('disabled', true)
    submit()
    rerender(<Flow steps={last(true)} onDone={onDone} pending />)
    submit()
    expect(onDone).not.toHaveBeenCalled()
    rerender(<Flow steps={last(true)} onDone={onDone} />)
    submit()
    expect(onDone).toHaveBeenCalledTimes(1)
  })

  it('closes at once without input, and asks first when input would be lost', async () => {
    const onClose = vi.fn()
    render(<Flow onClose={onClose} />)
    await opened()
    fireEvent.click(button('Close'))
    expect(onClose).toHaveBeenCalledTimes(1)
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())

    await opened()
    type('Beans')
    fireEvent.click(button('Close'))
    const ask = await screen.findByRole('alertdialog', { name: 'Leave without saving?' })
    fireEvent.click(within(ask).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(screen.getByRole('textbox', { name: 'Plant' })).toHaveProperty('value', 'Beans')
    expect(onClose).toHaveBeenCalledTimes(1)

    fireEvent.click(button('Close'))
    await act(async () => fireEvent.click(await screen.findByRole('button', { name: 'Leave' })))
    expect(onClose).toHaveBeenCalledTimes(2)
  })

  it('moves only with motion allowed', async () => {
    render(<Flow />)
    const dialog = await opened()
    const content = screen.getByRole('heading', { name: 'What do you plant?' }).parentElement
    for (const name of (content?.className ?? '')
      .split(' ')
      .filter((c) => /animate|fade/.test(c))) {
      expect(name).toMatch(/^motion-safe:/)
    }
    expect(dialog.innerHTML).not.toMatch(/slide-in/)
  })
})

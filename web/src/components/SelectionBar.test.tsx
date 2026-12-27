import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { CompassIcon, InboxIcon } from 'lucide-react'
import { useState } from 'react'
import { MemoryRouter } from 'react-router'
import { describe, expect, it } from 'vitest'

import { setWidth } from '@/test/width'

import { SelectionBar } from './SelectionBar'
import { GlassMenu } from './shell/GlassMenu'
import { MenuPlaceProvider, MenuPlaceSlot } from './shell/menuPlace'

const ITEMS = [
  { to: '/', icon: CompassIcon, label: 'Discover', active: true },
  { to: '/requests', icon: InboxIcon, label: 'Requests', active: false },
]
const TITLES = ['Alpha', 'Beta']

function List() {
  const [chosen, setChosen] = useState<string[]>([])
  return (
    <>
      {TITLES.map((title) => (
        <label key={title}>
          <input
            type="checkbox"
            checked={chosen.includes(title)}
            onChange={() =>
              setChosen((all) =>
                all.includes(title) ? all.filter((one) => one !== title) : [...all, title],
              )
            }
          />
          {title}
        </label>
      ))}
      <SelectionBar
        open={chosen.length > 0}
        label={`${chosen.length} selected`}
        count={chosen.length}
        clearLabel="Clear selection"
        onClear={() => setChosen([])}
        note={chosen.length === 2 && <p role="alert">Too many</p>}
      >
        {['Approve', 'Decline', 'Revoke', 'Hide'].map((name) => (
          <button key={name} type="button">
            {name}
          </button>
        ))}
      </SelectionBar>
    </>
  )
}

function Page({ list = true }: { list?: boolean }) {
  return (
    <MemoryRouter>
      <MenuPlaceProvider>
        <main>{list && <List />}</main>
        <GlassMenu label="Main" items={ITEMS} />
        <MenuPlaceSlot />
      </MenuPlaceProvider>
    </MemoryRouter>
  )
}

const menu = () => document.querySelector<HTMLElement>('nav.glass-menu')!
const pick = (name: string) => {
  const box = screen.getByRole('checkbox', { name })
  box.focus()
  fireEvent.click(box)
  return box
}

describe('the selection bar on phones', () => {
  it('has the place of the menu while something is chosen', async () => {
    render(<Page />)
    expect(screen.queryByRole('region')).toBeNull()
    expect(menu().hasAttribute('data-away')).toBe(false)

    pick('Alpha')
    const bar = screen.getByRole('region', { name: '1 selected' })
    expect(bar.closest('main')).toBeNull()
    expect(
      within(bar)
        .getAllByRole('button')
        .map((b) => b.ariaLabel ?? b.textContent),
    ).toEqual(['Approve', 'Decline', 'Revoke', 'Hide', 'Clear selection'])
    // Out of sight, the menu is out of the tab order too.
    expect(menu().hasAttribute('data-away')).toBe(true)
    expect(menu().hasAttribute('inert')).toBe(true)

    fireEvent.click(within(bar).getByRole('button', { name: 'Clear selection' }))
    expect(menu().hasAttribute('data-away')).toBe(false)
    expect(menu().hasAttribute('inert')).toBe(false)
    await waitFor(() => expect(screen.queryByRole('region')).toBeNull())
  })

  it('gives the place back when its page goes', () => {
    const { rerender } = render(<Page />)
    pick('Alpha')
    rerender(<Page list={false} />)
    expect(menu().hasAttribute('data-away')).toBe(false)
    expect(screen.queryByRole('region')).toBeNull()
  })

  it('is said as it changes, with its remark beside it', async () => {
    render(<Page />)
    pick('Alpha')
    await waitFor(() =>
      expect(document.querySelector('[data-announcer]')?.textContent).toBe('1 selected'),
    )
    pick('Beta')
    await waitFor(() =>
      expect(document.querySelector('[data-announcer]')?.textContent).toBe('2 selected'),
    )
    expect(within(screen.getByRole('region')).getByRole('alert').textContent).toBe('Too many')
  })

  it('hands the focus back to where the selection began', () => {
    render(<Page />)
    const box = pick('Alpha')
    const clear = screen.getByRole('button', { name: 'Clear selection' })
    act(() => clear.focus())
    fireEvent.click(clear)
    expect(document.activeElement).toBe(box)
  })
})

describe('the selection bar from 1024 px', () => {
  it('sticks above the list and leaves the menu alone', () => {
    setWidth(1024)
    render(<Page />)
    pick('Alpha')
    const bar = screen.getByRole('region', { name: '1 selected' })
    expect(bar.closest('main')).not.toBeNull()
    expect(bar.className).toContain('sticky')
    expect(menu().hasAttribute('data-away')).toBe(false)
  })
})

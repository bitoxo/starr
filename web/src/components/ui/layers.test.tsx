import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'

import { MultiSelect } from '@/components/MultiSelect'

import { DropdownMenu, DropdownMenuContent, DropdownMenuTrigger } from './dropdown-menu'
import { Popover, PopoverContent, PopoverTrigger } from './popover'
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from './tooltip'

describe('Layers grow from their trigger', () => {
  it('popover', () => {
    render(
      <Popover open>
        <PopoverTrigger>Bell</PopoverTrigger>
        <PopoverContent aria-label="List">Items</PopoverContent>
      </Popover>,
    )
    expect(screen.getByRole('dialog').className).toContain(
      'origin-(--radix-popover-content-transform-origin)',
    )
  })

  it('dropdown', () => {
    render(
      <DropdownMenu open>
        <DropdownMenuTrigger>Account</DropdownMenuTrigger>
        <DropdownMenuContent>Items</DropdownMenuContent>
      </DropdownMenu>,
    )
    expect(screen.getByRole('menu').className).toContain(
      'origin-(--radix-dropdown-menu-content-transform-origin)',
    )
  })

  it('tooltip', () => {
    render(
      <TooltipProvider>
        <Tooltip open>
          <TooltipTrigger>Hide</TooltipTrigger>
          <TooltipContent>Hide it</TooltipContent>
        </Tooltip>
      </TooltipProvider>,
    )
    expect(document.querySelector('[data-slot="tooltip-content"]')?.className).toContain(
      'origin-(--radix-tooltip-content-transform-origin)',
    )
  })

  it('the list of a multi-select', () => {
    render(
      <MultiSelect
        label="Genres"
        options={[{ value: 'a', label: 'Drama' }]}
        value={[]}
        onChange={() => {}}
        placeholder="None"
      />,
    )
    screen.getByRole('button', { name: 'Genres' }).click()
    return screen.findByRole('dialog').then((list) => {
      expect(list.className).toContain('origin-(--radix-popover-content-transform-origin)')
      expect(list.className).toContain('animate-in')
    })
  })
})

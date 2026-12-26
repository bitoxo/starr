import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { DiscoverCategory, TitlePage } from '@/api/discover'
import { mockReducedMotion } from '@/test/motion'
import { ok, renderWithProviders } from '@/test/render'

import { Swimlane } from './Swimlane'

const api = vi.hoisted(() => ({ GET: vi.fn(), POST: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))

const MOVIES: DiscoverCategory = {
  category: 'movies',
  kind: 'movie',
  enabled: true,
  discoverReady: true,
  requestable: true,
  lists: ['trending', 'popular', 'top_rated'],
  providers: [],
  genres: [],
  attributions: [],
  releaseTypes: [],
}

function page(id: string, title: string): TitlePage {
  return {
    items: [
      {
        kind: 'movie',
        id,
        title,
        year: 2010,
        poster: `${id}.jpg`,
        status: 'new',
        requestedByMe: false,
        journeys: [],
        genres: [],
      },
    ],
    next: null,
  }
}

type Answer = ReturnType<typeof ok>
/** The open question for "popular", answered by the test. */
let popular: { resolve: (answer: Answer) => void; reject: (error: Error) => void }

beforeEach(() => {
  vi.unstubAllGlobals()
  api.GET.mockReset()
  api.GET.mockImplementation(
    (path: string, options?: { params?: { path?: { list?: string } } }): Promise<Answer> => {
      if (path !== '/api/v1/discover/{category}/{list}') return Promise.resolve(ok([]))
      const list = options?.params?.path?.list
      if (list === 'popular') {
        return new Promise((resolve, reject) => {
          popular = { resolve, reject }
        })
      }
      return Promise.resolve(ok(list === 'trending' ? page('1', 'Old') : page('3', 'Third')))
    },
  )
})

const cover = (title: string) => document.querySelector(`button[aria-label="${title} (2010)"]`)
const panel = () => screen.getByRole('tabpanel')
const held = () => panel().querySelector('[data-held]')
const skeletons = () => panel().querySelectorAll('[data-skeleton]').length

async function choosePopular() {
  renderWithProviders(<Swimlane category={MOVIES} onOpen={vi.fn()} />)
  await screen.findByRole('button', { name: 'Old (2010)' })
  const tab = screen.getByRole('tab', { name: 'Popular' })
  fireEvent.click(tab)
  await waitFor(() => expect(tab.getAttribute('aria-selected')).toBe('true'))
  return tab
}

describe('Changing the list of a lane', () => {
  it('keeps the old covers dimmed and inert until the new ones are there', async () => {
    const tab = await choosePopular()
    expect(cover('Old')).toBeTruthy()
    expect(held()?.contains(cover('Old'))).toBe(true)
    expect(held()?.hasAttribute('inert')).toBe(true)
    expect(held()?.className).toContain('data-held:opacity-45')
    expect(panel().getAttribute('aria-busy')).toBe('true')
    expect(skeletons()).toBe(0)
    expect(document.activeElement).toBe(tab)

    await act(async () => popular.resolve(ok(page('2', 'New'))))
    expect(await screen.findByRole('button', { name: 'New (2010)' })).toBeTruthy()
    expect(cover('Old')).toBeNull()
    expect(held()).toBeNull()
    expect(panel().getAttribute('aria-busy')).toBe('false')
    expect(document.activeElement).toBe(tab)
  })

  it('starts the new list at its beginning', async () => {
    await choosePopular()
    const old = within(panel()).getByRole('list', { hidden: true })
    old.scrollLeft = 400
    await act(async () => popular.resolve(ok(page('2', 'New'))))
    await screen.findByRole('button', { name: 'New (2010)' })
    expect(within(panel()).getByRole('list').scrollLeft).toBe(0)
  })

  it('says so on an error, without the old covers, and not again while it retries', async () => {
    await choosePopular()
    await act(async () => popular.reject(new Error('down')))
    const retry = await screen.findByRole('button', { name: 'Try again' })
    expect(cover('Old')).toBeNull()
    expect(held()).toBeNull()
    fireEvent.click(retry)
    await waitFor(() => expect(skeletons()).toBeGreaterThan(0))
    expect(cover('Old')).toBeNull()
  })

  it('gives way to placeholders when the answer takes long', async () => {
    await choosePopular()
    await waitFor(() => expect(cover('Old')).toBeNull(), { timeout: 2000 })
    expect(skeletons()).toBeGreaterThan(0)
    expect(held()).toBeNull()
    await act(async () => popular.resolve(ok(page('2', 'New'))))
    expect(await screen.findByRole('button', { name: 'New (2010)' })).toBeTruthy()
    expect(skeletons()).toBe(0)
  })

  it('switches at once to a list that is already there, and back', async () => {
    await choosePopular()
    fireEvent.click(screen.getByRole('tab', { name: 'Trending' }))
    await waitFor(() => expect(held()).toBeNull())
    expect(cover('Old')).toBeTruthy()
    expect(panel().getAttribute('aria-busy')).toBe('false')
  })

  it('holds the first covers through a second change, and shows only the last list', async () => {
    await choosePopular()
    fireEvent.click(screen.getByRole('tab', { name: 'Top rated' }))
    expect(await screen.findByRole('button', { name: 'Third (2010)' })).toBeTruthy()
    await act(async () => popular.resolve(ok(page('2', 'New'))))
    expect(cover('Third')).toBeTruthy()
    expect(cover('New')).toBeNull()
    expect(held()).toBeNull()
  })

  it('closes the preview card, which lives outside the inert lane', async () => {
    renderWithProviders(<Swimlane category={MOVIES} onOpen={vi.fn()} />)
    const old = await screen.findByRole('button', { name: 'Old (2010)' })
    const tile = old.closest('[data-preview-tile]') as HTMLElement
    fireEvent.pointerEnter(tile, { pointerType: 'mouse' })
    await waitFor(() => expect(document.querySelector('[data-preview-card]')).toBeTruthy())
    fireEvent.click(screen.getByRole('tab', { name: 'Popular' }))
    await waitFor(() => expect(held()).toBeTruthy())
    expect(document.querySelector('[data-preview-card]')).toBeNull()
  })

  it('dims without a transition under reduced motion, and works the same', async () => {
    mockReducedMotion(true)
    await choosePopular()
    expect(held()?.hasAttribute('inert')).toBe(true)
    // In one step, but not before the delay either: a quick answer never dims.
    expect(held()?.className).toContain('motion-reduce:duration-0')
    expect(held()?.className).toContain('data-held:delay-(--dur-1)')
    await act(async () => popular.resolve(ok(page('2', 'New'))))
    expect(await screen.findByRole('button', { name: 'New (2010)' })).toBeTruthy()
  })
})

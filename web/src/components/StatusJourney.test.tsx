import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { mockReducedMotion } from '@/test/motion'

import {
  JourneyCard,
  JourneyChip,
  JourneyStatusChip,
  type Journey,
  type UnitJourney,
} from './StatusJourney'
import { StatusChip } from './StatusChip'

const COMING: Journey = {
  library: 'Jellyfin',
  source: null,
  steps: [
    { step: 'requested', status: 'done', at: '2026-11-02T15:12:00Z' },
    { step: 'coming', status: 'current' },
    { step: 'ready', status: 'upcoming' },
  ],
}

const LATE = "Takes a little longer. You don't have to do anything."

function chip(units: UnitJourney[], admin = false) {
  return render(
    <JourneyChip title="Verity · Movie" units={units} admin={admin}>
      <StatusChip tone="info">Coming</StatusChip>
    </JourneyChip>,
  )
}

const trigger = () => screen.getByRole('button', { name: 'Coming' })

/** Tab onto the chip: a key press first, so the focus counts as keyboard focus. */
function keyboardFocus() {
  fireEvent.keyDown(document.body, { key: 'Tab' })
  act(() => trigger().focus())
}

describe('JourneyChip', () => {
  afterEach(() => vi.useRealTimers())

  it('opens on keyboard focus with the steps left to right and what happens now', () => {
    chip([{ journey: COMING }])
    expect(screen.queryByRole('dialog')).toBeNull()
    keyboardFocus()
    const card = screen.getByRole('dialog', { name: 'Status of Verity · Movie' })
    const steps = within(card)
      .getAllByRole('listitem')
      .map((li) => li.textContent ?? '')
    expect(steps.map((s) => s.split(' (')[0])).toEqual([
      expect.stringContaining('Requested'),
      expect.stringContaining('Coming'),
      expect.stringContaining('There'),
    ])
    expect(within(card).getAllByRole('listitem')[1]?.getAttribute('aria-current')).toBe('step')
    expect(within(card).getByText('now')).toBeTruthy()
    expect(within(card).getByText("Starr tells you when it's there.")).toBeTruthy()
    // Focus stays on the chip; Escape closes.
    expect(document.activeElement).toBe(trigger())
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' })
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('moves into the card on Enter after keyboard focus and hands focus back on Escape', async () => {
    const onRowClick = vi.fn()
    render(
      <div onClick={onRowClick}>
        <JourneyChip title="Verity · Movie" units={[{ journey: COMING }]}>
          <StatusChip tone="info">Coming</StatusChip>
        </JourneyChip>
      </div>,
    )
    keyboardFocus()
    expect(screen.getByRole('dialog')).toBeTruthy()
    // Enter (a click without pointer) keeps it open and moves focus inside.
    fireEvent.click(trigger(), { detail: 0 })
    const card = screen.getByRole('dialog')
    await waitFor(() => expect(card.contains(document.activeElement)).toBe(true))
    // Clicks in the card stay out of the surrounding row.
    fireEvent.click(card)
    expect(onRowClick).not.toHaveBeenCalled()
    fireEvent.keyDown(document.activeElement ?? card, { key: 'Escape' })
    expect(screen.queryByRole('dialog')).toBeNull()
    await waitFor(() => expect(document.activeElement).toBe(trigger()))
    // Getting focus back does not reopen the card.
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(trigger().getAttribute('aria-expanded')).toBe('false')
  })

  it('opens on a tap (no hover on touch) and closes on the next', () => {
    chip([{ journey: COMING }])
    fireEvent.pointerDown(trigger(), { pointerType: 'touch' })
    fireEvent.click(trigger(), { detail: 1 })
    expect(screen.getByRole('dialog')).toBeTruthy()
    expect(trigger().getAttribute('aria-expanded')).toBe('true')
    fireEvent.pointerDown(trigger(), { pointerType: 'touch' })
    fireEvent.click(trigger(), { detail: 1 })
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('opens on hover only after a short delay', () => {
    vi.useFakeTimers()
    chip([{ journey: COMING }])
    fireEvent.pointerEnter(trigger(), { pointerType: 'mouse' })
    expect(screen.queryByRole('dialog')).toBeNull()
    act(() => vi.advanceTimersByTime(400))
    expect(screen.getByRole('dialog')).toBeTruthy()
    fireEvent.pointerLeave(trigger(), { pointerType: 'mouse' })
    act(() => vi.advanceTimersByTime(400))
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('stays a plain chip without a journey', () => {
    chip([])
    expect(screen.queryByRole('button')).toBeNull()
    expect(screen.getByText('Coming')).toBeTruthy()
  })

  it('shows a declined request ending with the reason, and the admin who declined only to admins', () => {
    const declined: Journey = {
      steps: [
        { step: 'requested', status: 'done', at: '2026-11-02T15:12:00Z' },
        { step: 'declined', status: 'failed', detail: 'Not in 4K', actor: 'root' },
      ],
    }
    chip([{ journey: declined }], true)
    keyboardFocus()
    const card = screen.getByRole('dialog')
    expect(within(card).getByText('Reason: Not in 4K')).toBeTruthy()
    expect(within(card).getByText('by root')).toBeTruthy()
  })

  it('names technical steps for admins: held, the source and the media server', () => {
    const held: Journey = {
      source: 'Radarr',
      library: 'Jellyfin',
      steps: [
        { step: 'requested', status: 'done' },
        { step: 'approved', status: 'done', actor: 'root' },
        { step: 'held', status: 'warning' },
        { step: 'getting_it', status: 'upcoming' },
        { step: 'arriving', status: 'upcoming' },
        { step: 'ready', status: 'upcoming' },
      ],
    }
    chip([{ journey: held }], true)
    keyboardFocus()
    const card = screen.getByRole('dialog')
    expect(within(card).getByText('Held – Radarr paused')).toBeTruthy()
    expect(within(card).getByText('In Radarr, waiting for Jellyfin')).toBeTruthy()
    expect(
      within(card).getByText('Writes to Radarr are paused. It goes out once they are resumed.'),
    ).toBeTruthy()
  })

  it('tells members that it takes longer, never why', () => {
    const stuck: Journey = {
      source: 'Radarr',
      library: 'Jellyfin',
      steps: [
        { step: 'requested', status: 'done' },
        // A reason is never sent to members; not shown to them even if it were.
        { step: 'coming', status: 'current', note: 'takes_longer', detail: 'No space left' },
        { step: 'ready', status: 'upcoming' },
      ],
    }
    chip([{ journey: stuck }])
    keyboardFocus()
    const card = screen.getByRole('dialog')
    expect(within(card).getByText(LATE)).toBeTruthy()
    expect(card.textContent).not.toMatch(/soon|almost|space|Radarr|Jellyfin/i)
  })

  it('says which day an album waits for the metadata, for admins', () => {
    const waiting: Journey = {
      source: 'Lidarr',
      steps: [
        { step: 'requested', status: 'done' },
        {
          step: 'approved_automatically',
          status: 'current',
          note: 'awaiting_metadata',
          waitDay: 3,
        },
        { step: 'getting_it', status: 'upcoming' },
        { step: 'arriving', status: 'upcoming' },
        { step: 'ready', status: 'upcoming' },
      ],
    }
    chip([{ album: 'late', journey: waiting }], true)
    keyboardFocus()
    expect(
      screen.getByText(/Waiting for Lidarr's metadata to know this album \(day 3 of 30\)/),
    ).toBeTruthy()
    expect(screen.queryByText(/hands it on in a moment/)).toBeNull()
  })

  it('says that Starr tries again: when and why', () => {
    const trying = (step: Partial<Journey['steps'][number]>, source?: string): Journey => ({
      source,
      steps: [
        { step: 'requested', status: 'done' },
        { step: 'approved', status: 'current', note: 'trying_again', ...step },
        { step: 'getting_it', status: 'upcoming' },
        { step: 'arriving', status: 'upcoming' },
        { step: 'ready', status: 'upcoming' },
      ],
    })
    const detail = 'transient failure: connection refused'
    const ahead = new Date(Date.now() + 8 * 60_000).toISOString()
    const admin = chip([{ journey: trying({ nextAt: ahead, detail }, 'Radarr') }], true)
    keyboardFocus()
    expect(
      screen.getByText(
        /^It could not be handed to Radarr yet\. Starr keeps trying\. Next try: shortly after /,
      ),
    ).toBeTruthy()
    // The error itself explains nothing: folded up, for who needs it.
    const technical = screen.getByText('Technical details').closest('details')
    expect(technical?.open).toBe(false)
    expect(technical?.textContent).toContain(detail)
    admin.unmount()
    chip([{ journey: trying({ nextAt: '2026-11-02T12:00:00Z', detail }, 'Radarr') }], true)
    keyboardFocus()
    expect(screen.getByText(/The next try goes out within minutes\.$/)).toBeTruthy()
  })

  it('says that an album was not found: with the searches to admins', () => {
    const at = (day: number) => `2026-11-${String(day).padStart(2, '0')}T12:00:00Z`
    const searching = (step: Partial<Journey['steps'][number]>, source?: string): Journey => ({
      source,
      steps: [
        { step: 'requested', status: 'done' },
        { step: 'searching', status: 'current', ...step },
        { step: 'ready', status: 'upcoming' },
      ],
    })
    const said = (journey: Journey, admin: boolean) => {
      const { unmount } = chip([{ album: 'a', journey }], admin)
      keyboardFocus()
      const text = screen.getByRole('dialog').textContent
      unmount()
      return text
    }
    const notFound = {
      searches: 3,
      lastAt: at(4),
      nextAt: '2099-11-08T12:00:00Z',
      failing: false,
      overdue: false,
    }
    const admin = (patch: object) =>
      said(
        searching({ note: 'not_found_yet', notFound: { ...notFound, ...patch } }, 'Lidarr'),
        true,
      )
    expect(admin({})).toMatch(
      /Nothing found so far\. Searched 3 times, last on Nov 4, 2026.*Next search: Nov 8, 2099/,
    )
    expect(admin({ searches: 1 })).toContain('Searched once, on Nov 4, 2026')
    expect(admin({ failing: true })).toMatch(
      /The last search could not be sent to Lidarr\. Next search: Nov 8, 2099/,
    )
    expect(admin({ nextAt: at(8) })).toContain('The next search is due now.')
    const off = admin({ nextAt: null, stopped: 'unmonitored' })
    expect(off).toContain("Lidarr doesn't monitor the album or its artist")
    expect(off).not.toContain('Next search')
    expect(admin({ nextAt: null, stopped: 'writes_paused' })).toContain(
      'Writes to Lidarr are paused.',
    )
  })

  it('heads each album with its title and says of none what the track says already', () => {
    const ready: Journey = {
      steps: [
        { step: 'requested', status: 'done' },
        { step: 'getting_it', status: 'done' },
        { step: 'ready', status: 'done' },
      ],
    }
    render(
      <JourneyChip
        title="Radiohead · Artist"
        units={[
          { album: 'ok', journey: ready },
          { album: { id: 'pool' }, journey: COMING },
        ]}
        albums={{ ok: 'OK Computer', pool: 'A Moon Shaped Pool' }}
      >
        <StatusChip tone="ok">Partly available</StatusChip>
      </JourneyChip>,
    )
    fireEvent.click(screen.getByRole('button', { name: 'Partly available' }))
    const card = screen.getByRole('dialog', { name: 'Status of Radiohead · Artist' })
    expect(within(card).getByRole('heading', { name: 'OK Computer' })).toBeTruthy()
    expect(within(card).getByRole('heading', { name: 'A Moon Shaped Pool' })).toBeTruthy()
    expect(within(card).queryByText(/Ready|tells you/)).toBeNull()
  })

  it('opens each album that is there in the music library', () => {
    const ready: Journey = {
      library: 'Navidrome',
      steps: [
        { step: 'requested', status: 'done' },
        { step: 'getting_it', status: 'done' },
        { step: 'ready', status: 'done' },
      ],
    }
    const link = (id: string) => ({
      service: 'navidrome',
      name: 'Navidrome',
      url: `https://music.example.com/app/#/album/${id}/show`,
    })
    render(
      <JourneyChip
        title="Radiohead · Artist"
        units={[
          { album: { id: 'ok' }, journey: ready, openIn: [link('ok')] },
          { album: { id: 'pool' }, journey: { ...COMING, library: 'Navidrome' }, openIn: [] },
        ]}
        albums={{ ok: 'OK Computer', pool: 'A Moon Shaped Pool' }}
      >
        <StatusChip tone="ok">Partly available</StatusChip>
      </JourneyChip>,
    )
    fireEvent.click(screen.getByRole('button', { name: 'Partly available' }))
    const card = screen.getByRole('dialog', { name: 'Status of Radiohead · Artist' })
    const links = within(card).getAllByRole('link', { name: 'Open in Navidrome' })
    expect(links.map((l) => l.getAttribute('href'))).toEqual([link('ok').url])
  })

  it('shows one row per season of a series', () => {
    const waiting: Journey = {
      steps: [
        { step: 'awaiting_approval', status: 'current' },
        { step: 'coming', status: 'upcoming' },
        { step: 'ready', status: 'upcoming' },
      ],
    }
    chip([
      { season: 1, journey: COMING },
      { season: 2, journey: waiting },
    ])
    keyboardFocus()
    const card = screen.getByRole('dialog')
    expect(within(card).getByRole('heading', { name: 'Season 1' })).toBeTruthy()
    expect(within(card).getByRole('heading', { name: 'Season 2' })).toBeTruthy()
    expect(within(card).getByText('Waiting for approval')).toBeTruthy()
  })
})

describe('journey endings', () => {
  it('ends a revoked item in red with the reason', () => {
    chip([
      {
        journey: {
          steps: [
            { step: 'requested', status: 'done' },
            { step: 'approved', status: 'done' },
            { step: 'revoked', status: 'failed', detail: 'Not on this server' },
          ],
        },
      },
    ])
    keyboardFocus()
    const card = screen.getByRole('dialog')
    expect(within(card).getByText('Revoked')).toBeTruthy()
    expect(within(card).getByText('Reason: Not on this server')).toBeTruthy()
    expect(within(card).queryByText(/work out/)).toBeNull()
  })

  it('ends a removed item quietly, saying it can be requested again', () => {
    chip([
      {
        journey: {
          steps: [
            { step: 'requested', status: 'done' },
            { step: 'approved', status: 'done' },
            { step: 'ready', status: 'done' },
            { step: 'removed', status: 'ended', note: 'request_again' },
          ],
        },
      },
    ])
    keyboardFocus()
    const card = screen.getByRole('dialog')
    expect(within(card).getByText(/No longer in the library/, { selector: 'span' })).toBeTruthy()
    expect(within(card).getByText('You can request it again.')).toBeTruthy()
  })

  it('ends a cancelled item muted', () => {
    render(
      <JourneyStatusChip
        journey={{
          steps: [
            { step: 'requested', status: 'done' },
            { step: 'approved', status: 'done' },
            { step: 'cancelled', status: 'ended' },
          ],
        }}
      />,
    )
    expect(screen.getByText('Withdrawn')).toBeTruthy()
  })
})

describe('JourneyStatusChip', () => {
  it('names where the journey stands', () => {
    render(<JourneyStatusChip journey={COMING} />)
    expect(screen.getByText('Coming')).toBeTruthy()
  })
})

describe('an album without a download service', () => {
  const steps = (live: Partial<Journey['steps'][number]>): Journey => ({
    library: 'Navidrome',
    source: 'Starr wishlist',
    wishlist: true,
    steps: [
      { step: 'requested', status: 'done' },
      { step: 'approved', status: 'done' },
      { step: 'listed', status: 'current', ...live },
      { step: 'ready', status: 'upcoming' },
    ],
  })
  const card = (journey: Journey, admin: boolean) => {
    const view = chip([{ album: 'a1', journey }], admin)
    fireEvent.click(trigger())
    const text = screen.getByRole('dialog').textContent ?? ''
    view.unmount()
    return text
  }

  it('waits for files while only the admin brings them, and claims no search or download', () => {
    const admin = card(steps({}), true)
    expect(admin).toContain('Waiting for files until it is in Navidrome. You add them yourself.')
    expect(admin).toContain('Waiting for files')
    expect(admin).not.toMatch(/search|download|Starr wishlist|getting/i)
  })

  it('shows what a service of the admin reports', () => {
    const reported = (
      step: Journey['steps'][number]['step'],
      live: Partial<Journey['steps'][number]>,
    ): Journey => ({
      ...steps({}),
      steps: [
        { step: 'requested', status: 'done' },
        { step, status: 'current', ...live },
        { step: 'arriving', status: 'upcoming' },
        { step: 'ready', status: 'upcoming' },
      ],
    })
    const at = '2026-11-02T12:00:00Z'
    // Never sent to members; not shown to them even if it were.
    const stray = reported('downloading', { reported: { status: 'downloading', at } })
    expect(card(stray, false)).not.toMatch(/service|As of/)
    const admin = card(
      reported('downloading', {
        progress: 0.6,
        detail: 'second <i>try</i>',
        reported: { status: 'downloading', at },
      }),
      true,
    )
    expect(admin).toContain('Your service is downloading it, 60% done.')
    expect(admin).toContain('second <i>try</i>')
    expect(admin).toContain('As of ')
    expect(admin).not.toContain('Starr wishlist')
    const failed = card(steps({ status: 'warning', reported: { status: 'failed', at } }), true)
    expect(failed).toContain('Your service reports a problem.')
  })

  it('claims no more than what is known once an admin or a match says it is there', () => {
    const there = (byWord: Journey['byWord']): Journey => ({
      ...steps({}),
      byWord,
      steps: [
        { step: 'requested', status: 'done' },
        { step: 'ready', status: 'done' },
      ],
    })
    expect(card(there(undefined), true)).toContain('Every track is in Navidrome.')
    expect(card(there('marked'), true)).toContain(
      "An admin says it's there. Starr doesn't recognise it in Navidrome, or not all of it.",
    )
    const kept = card(there('kept'), true)
    expect(kept).toContain('The old files stay. With them, the album counts as there.')
    expect(kept).not.toContain("doesn't recognise")
    expect(card(there('matched'), true)).toContain('Available in Navidrome.')
    expect(card(there('gone'), true)).toContain('It was in Navidrome')
    for (const word of ['marked', 'matched', 'gone'] as const) {
      expect(card(there(word), true)).not.toContain('Every track')
      expect(card(there(word), false)).not.toMatch(/Starr|source|service|sorter|recognise/i)
    }
    expect(card(there('marked'), false)).toContain("An admin says it's there.")
    expect(card(there('matched'), false)).not.toMatch(/admin|Navidrome/)
    expect(card(there('gone'), false)).toContain('found there right now')
  })

  it('has its own words before and after, too', () => {
    const at = (
      step: Journey['steps'][number]['step'],
      status: 'current' | 'ended' | 'failed',
    ) => ({
      ...steps({}),
      steps: [
        { step: 'requested' as const, status: 'done' as const },
        { step, status },
      ],
    })
    expect(card(at('approved', 'current'), true)).toContain(
      'Approved. Starr takes it over in a moment.',
    )
    expect(card(at('cancelled', 'ended'), true)).toContain(
      'Cancelled. Nobody looks for it any more.',
    )
    expect(card(at('removed', 'ended'), true)).toContain('Gone from Navidrome: requestable again.')
    expect(card(at('listed', 'failed'), true)).toContain('Starr could not take it over.')
  })
})

describe('the string of beads', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
  })

  const at = (
    step: Journey['steps'][number]['step'],
    more: Partial<Journey['steps'][number]> = {},
  ): Journey => ({
    steps: [
      { step: 'requested', status: 'done', at: '2026-11-02T15:12:00Z' },
      { step: 'approved', status: 'done' },
      { step, status: 'current', ...more },
      { step: 'arriving', status: 'upcoming' },
      { step: 'ready', status: 'upcoming' },
    ],
  })
  const READY: Journey = {
    steps: [
      { step: 'requested', status: 'done', at: '2026-11-02T15:12:00Z' },
      { step: 'approved', status: 'done' },
      { step: 'getting_it', status: 'done' },
      { step: 'ready', status: 'done' },
    ],
  }
  const card = (journey: Journey, title = 'Verity') => (
    <JourneyCard title={title} units={[{ journey }]} layout="column" heading={false} admin />
  )
  const steps = () => screen.getAllByRole('listitem')
  const fills = () => steps().map((li) => li.style.getPropertyValue('--fill'))
  const moving = () => Array.from(document.querySelectorAll<HTMLElement>('[data-work]'))
  const work = () => steps().map((li) => li.dataset.work)

  it.each(['row', 'column'] as const)(
    'draws one line from every dot to the next, placed against the step itself (%s)',
    (layout) => {
      render(
        <JourneyCard title="Verity" units={[{ journey: at('searching') }]} layout={layout} admin />,
      )
      const lines = steps().map((li) => li.querySelectorAll('.beads-line'))
      expect(lines.map((l) => l.length)).toEqual([1, 1, 1, 1, 0])
      // In the dot's column it would end before the step's padding does.
      for (const [i, li] of steps().entries()) {
        if (i < 4) expect(lines[i]?.[0]?.parentElement).toBe(li)
      }
      expect(document.querySelector('.border-dashed')).toBeNull()
    },
  )

  it('fills the line to the real percentage and lets the live step alone move', () => {
    render(card(at('downloading', { progress: 0.62 })))
    expect(fills()).toEqual(['1', '1', '0.62', '0', '0'])
    expect(work()).toEqual([undefined, undefined, 'flow', undefined, undefined])
  })

  it('keeps the dot when its step moves on, so the change can glide, and ends still', () => {
    const { rerender } = render(card(at('searching')))
    const dot = steps()[2]
    expect(dot?.dataset.work).toBe('pulse')
    rerender(card(at('importing')))
    expect(steps()[2]).toBe(dot)
    expect(dot?.dataset.work).toBe('flow')
    rerender(card(at('importing', { status: 'warning' })))
    expect(dot?.dataset.status).toBe('warning')
    expect(moving()).toEqual([])
    // Ready has a step less ("arriving" is over), and still the same dot and tick, which was
    // there unseen: only then can it settle.
    const last = steps()[4]
    const tick = last?.querySelector('svg')
    expect(tick).toBeTruthy()
    rerender(card(READY))
    expect(steps()[3]).toBe(last)
    expect(last?.querySelector('svg')).toBe(tick)
    expect(last?.dataset.status).toBe('done')
    expect(fills()).toEqual(['1', '1', '1', '0'])
    expect(moving()).toEqual([])
    // Another title is not a change of this one.
    rerender(card(READY, 'Dark'))
    expect(steps()[3]).not.toBe(last)
  })

  it('moves one string per card, and an open popover takes over from the card below', () => {
    render(
      <>
        <section aria-label="Below">
          <JourneyCard
            title="Dark"
            units={[
              { season: 1, journey: at('searching') },
              { season: 2, journey: at('importing') },
              { season: 3, journey: at('importing') },
            ]}
          />
        </section>
        <JourneyChip title="Verity" units={[{ journey: at('arriving') }]}>
          <StatusChip tone="info">Coming</StatusChip>
        </JourneyChip>
      </>,
    )
    const below = screen.getByRole('region', { name: 'Below' })
    expect(moving()).toHaveLength(1)
    expect(moving()[0]?.closest('ol')).toBe(below.querySelectorAll('ol')[1])
    keyboardFocus()
    expect(moving()).toHaveLength(1)
    expect(screen.getByRole('dialog').contains(moving()[0] ?? null)).toBe(true)
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' })
    expect(moving()).toHaveLength(1)
    expect(below.contains(moving()[0] ?? null)).toBe(true)
  })

  it('shows the same line without any loop under reduced motion', () => {
    const setting = mockReducedMotion(true)
    render(card(at('downloading', { progress: 0.62 })))
    expect(fills()).toEqual(['1', '1', '0.62', '0', '0'])
    expect(moving()).toEqual([])
    act(() => setting.set(false))
    expect(moving()).toHaveLength(1)
  })

  it('pauses off screen and in a hidden tab', () => {
    let report: (entries: { isIntersecting: boolean }[]) => void = () => {}
    vi.stubGlobal(
      'IntersectionObserver',
      class {
        constructor(callback: typeof report) {
          report = callback
        }
        observe() {}
        disconnect() {}
      },
    )
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false)
    render(card(at('searching')))
    const paused = () => screen.getByRole('list').dataset.paused
    expect(paused()).toBeUndefined()
    act(() => report([{ isIntersecting: false }]))
    expect(paused()).toBe('true')
    act(() => report([{ isIntersecting: true }]))
    expect(paused()).toBeUndefined()
    hidden.mockReturnValue(true)
    act(() => void document.dispatchEvent(new Event('visibilitychange')))
    expect(paused()).toBe('true')
  })

  it('fills the same way for members, and stands still when it takes longer', () => {
    const coming = (more: Partial<Journey['steps'][number]>) => (
      <JourneyCard
        title="Verity"
        units={[
          { journey: { steps: COMING.steps.map((s, i) => (i === 1 ? { ...s, ...more } : s)) } },
        ]}
        layout="column"
      />
    )
    const { rerender } = render(coming({ progress: 0.62 }))
    expect(fills()).toEqual(['1', '0.62', '0'])
    expect(work()).toEqual([undefined, 'flow', undefined])
    expect(screen.queryByText(/%/)).toBeNull()
    rerender(coming({ note: 'takes_longer' }))
    expect(fills()).toEqual(['1', '0', '0'])
    expect(moving()).toEqual([])
  })

  it('reads the same to screen readers', () => {
    render(card(at('downloading', { progress: 0.62 })))
    expect(steps().map((li) => li.textContent?.replace(/Nov.*/, ''))).toEqual([
      'Requested (done)',
      'Approved (done)',
      expect.stringMatching(/^Downloading 62% \(/),
      expect.stringContaining('('),
      expect.stringContaining('Ready ('),
    ])
    for (const part of Array.from(document.querySelectorAll('.beads-line, .beads-rail')))
      expect(part.getAttribute('aria-hidden')).toBe('true')
  })
})

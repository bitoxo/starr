import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { Route, Routes, useLocation } from 'react-router'

import type { Acquisition, AdminRequest, AdminRequestItem } from '@/api/requests'
import { PosterThumb } from '@/components/PosterThumb'
import { NO_JOURNEY, ok, renderWithProviders } from '@/test/render'
import { day, decision, delivery, detail, question } from '@/test/sorting'

import RequestsPage from './RequestsPage'

const api = vi.hoisted(() => ({ POST: vi.fn(), GET: vi.fn(), PUT: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))
const toast = vi.hoisted(() =>
  Object.assign(vi.fn(), { error: vi.fn(), dismiss: vi.fn(), custom: vi.fn() }),
)
vi.mock('sonner', () => ({ toast }))

function item(id: number, patch: Partial<AdminRequestItem> = {}): AdminRequestItem {
  return {
    id,
    season: null,
    decision: 'pending_approval',
    state: 'pending_approval',
    journey: NO_JOURNEY,
    ...patch,
  }
}

function request(id: number, title: string, patch: Partial<AdminRequest> = {}): AdminRequest {
  return {
    id,
    member: { id: 7, username: 'anna', displayName: 'Anna Keller' },
    redacted: false,
    kind: 'movie',
    titleId: String(id),
    title,
    year: 2010,
    poster: null,
    category: 'movies',
    state: 'pending_approval',
    follow: false,
    hidden: false,
    canRevoke: true,
    createdAt: '2026-11-01T12:00:00Z',
    updatedAt: '2026-11-01T12:00:00Z',
    items: [item(id * 10)],
    ...patch,
  }
}

const WAITING = request(1, 'Inception')
const APPROVED = request(2, 'Arrival', {
  state: 'approved',
  member: { id: 8, username: 'ben', displayName: 'Ben Okafor' },
  items: [item(20, { decision: 'approved', state: 'approved' })],
})
const FAILED = request(3, 'Dune', {
  state: 'failed',
  canRevoke: true,
  items: [
    item(30, { decision: 'approved', state: 'failed', acquisitionId: 44, lastError: 'HTTP 400' }),
  ],
})
const HIDDEN = request(9, 'Private category · request #9', {
  redacted: true,
  category: 'adult',
  member: { id: 3, username: '', displayName: 'A member' },
})

const ARTIST_OFF = request(5, 'Some Artist', {
  state: 'failed',
  kind: 'artist',
  category: 'music',
  items: [
    item(50, {
      decision: 'approved',
      state: 'failed',
      acquisitionId: 45,
      errorCode: 'artist_not_monitored',
      lastError: 'raw error',
      journey: { ...NO_JOURNEY, source: 'Lidarr' },
    }),
  ],
})

function serve(list: AdminRequest[], me: unknown = null) {
  api.GET.mockImplementation((path: string, init?: { params?: { path?: { id?: number } } }) => {
    if (path === '/api/v1/admin/requests') return Promise.resolve(ok(list))
    if (path === '/api/v1/admin/requests/{id}') {
      const found = list.find((r) => r.id === init?.params?.path?.id)
      return Promise.resolve(
        ok({ request: found, events: [], deliveries: [], corrections: [], files: [] }),
      )
    }
    if (path === '/api/v1/auth/me') return Promise.resolve(ok(me))
    return Promise.resolve(ok([]))
  })
}

function Where() {
  const location = useLocation()
  return <output data-testid="where">{location.pathname + location.search}</output>
}

function page(path = '/admin/requests', me?: unknown) {
  return renderWithProviders(
    <Routes>
      <Route
        path="*"
        element={
          <>
            <RequestsPage />
            <Where />
          </>
        }
      />
    </Routes>,
    { path, me },
  )
}

const where = () => screen.getByTestId('where').textContent

/** The cover in the head of the open details is as tall as it is wide. */
async function expectSquareCover() {
  const sheet = await screen.findByRole('dialog')
  await waitFor(() => expect(sheet.querySelector('[data-image-frame]')).toBeTruthy())
  const cover = sheet.querySelector('[data-image-frame]') as HTMLElement
  expect(cover.className).toContain('aspect-square')
  // A flex row stretches its children to the height of the text beside them unless told not to.
  expect(cover.parentElement?.className).toContain('items-start')
}

describe('admin Requests on the DataTable', () => {
  beforeEach(() => {
    api.GET.mockReset()
    api.POST.mockReset()
    toast.mockReset()
  })

  it('says of each album of the wishlist what was decided, and whose step it was', async () => {
    const journey = {
      ...NO_JOURNEY,
      wishlist: true,
      steps: ['requested', 'approved', 'wanted', 'importing', 'ready'].map((step) => ({
        step,
        status: 'done',
      })),
    } as unknown as AdminRequestItem['journey']
    const album = (id: number, title: string) =>
      item(id, {
        decision: 'approved',
        state: 'available',
        acquisitionId: id,
        album: { id: `rg-${id}`, title },
        journey,
      })
    const both = request(6, 'Some Artist', {
      kind: 'artist',
      category: 'music',
      state: 'available',
      items: [album(5, 'Night Bus'), album(6, 'Day Bus')],
    })
    serve([both])
    const lists = api.GET.getMockImplementation() as (...a: unknown[]) => Promise<unknown>
    api.GET.mockImplementation((path: string, init: unknown) =>
      path === '/api/v1/admin/requests/{id}'
        ? Promise.resolve(
            ok({
              ...detail([
                delivery(1, day(1), { decisions: [decision('several_editions', day(1))] }),
                delivery(1, day(2), { acquisitionId: 6 }),
              ]),
              request: both,
            }),
          )
        : lists(path, init),
    )
    page('/admin/requests?open=6')
    const sheet = within(await screen.findByRole('dialog'))
    const night = (await sheet.findByRole('heading', { level: 4, name: 'Night Bus' })).closest('li')
    const other = sheet.getByRole('heading', { level: 4, name: 'Day Bus' }).closest('li')
    expect(night?.textContent).toContain('It took the likeliest it knows: 2017, 12 tracks.')
    expect(other?.textContent).not.toContain('Why?')
    expect(sheet.queryByRole('heading', { name: 'Items' })).toBeNull()
    expect(sheet.queryByRole('link', { name: /wishlist/i })).toBeNull()
    // Nov 2 belongs to the other album.
    expect(sheet.getByText(/Nov 2, 2026.*Day Bus/)).toBeTruthy()
    // Five steps are one below the other where there is no room.
    expect(document.querySelectorAll('[data-layout="column"]').length).toBe(2)
  })

  it('answers what the sorter asks about an album that is there', async () => {
    const both = request(6, 'Some Artist', {
      kind: 'artist',
      category: 'music',
      state: 'available',
      items: [
        item(5, {
          decision: 'approved',
          state: 'available',
          acquisitionId: 5,
          album: { id: 'rg-5', title: 'Night Bus' },
          journey: { ...NO_JOURNEY, wishlist: true },
        }),
      ],
    })
    serve([both])
    const lists = api.GET.getMockImplementation() as (...a: unknown[]) => Promise<unknown>
    const report = { status: 'unclear', code: 'not_all_fit', message: 'raw words', at: day(3) }
    api.GET.mockImplementation((path: string, init: unknown) =>
      path === '/api/v1/admin/requests/{id}'
        ? Promise.resolve(
            ok({
              ...detail([delivery(1, day(1))]),
              reports: [{ acquisitionId: 5, report, question: question({ available: true }) }],
              request: both,
            }),
          )
        : lists(path, init),
    )
    page('/admin/requests?open=6')
    const sheet = within(await screen.findByRole('dialog'))
    expect(await sheet.findByText(/The album is there already/)).toBeTruthy()
    expect(sheet.getByRole('button', { name: 'Take as is: Night Bus' })).toBeTruthy()
    expect(sheet.queryByRole('button', { name: /Something wrong/ })).toBeNull()
  })

  it('marks what Starr decided itself, and lists only that', async () => {
    const marked = request(8, 'Some Artist', {
      kind: 'artist',
      category: 'music',
      decided: { kind: 'replaced_old', at: day(2) },
    })
    serve([marked, WAITING])
    page('/admin/requests?decided=week')
    const text = 'Decided by Starr: old files replaced'
    const mark = await screen.findByText(text)
    expect(mark.closest('[title]')?.getAttribute('title')).toBe(text)
    expect(screen.getAllByText(/^Decided by Starr: /)).toHaveLength(1)
    const query = (decided?: string) =>
      expect(api.GET).toHaveBeenCalledWith('/api/v1/admin/requests', {
        params: { query: { decided } },
      })
    query('week')
    const filter = screen.getByRole('combobox', { name: 'Decided by Starr' })
    fireEvent.change(filter, { target: { value: 'any' } })
    await waitFor(() => query('any'))
    expect(where()).toContain('decided=any')
    // Still there with nothing set: only a page without the wishlist does not have it.
    fireEvent.change(filter, { target: { value: '' } })
    await waitFor(() => expect(where()).not.toContain('decided'))
    expect(screen.queryByRole('combobox', { name: 'Decided by Starr' })).toBeNull()
  })

  it('says why an album of the wishlist failed', async () => {
    const failed = request(7, 'Some Artist', {
      kind: 'artist',
      category: 'music',
      state: 'failed',
      items: [
        item(5, {
          decision: 'approved',
          state: 'failed',
          acquisitionId: 5,
          album: { id: 'rg-5', title: 'Night Bus' },
          journey: { ...NO_JOURNEY, wishlist: true },
          lastError: 'HTTP 400',
        }),
      ],
    })
    serve([failed])
    const lists = api.GET.getMockImplementation() as (...a: unknown[]) => Promise<unknown>
    api.GET.mockImplementation((path: string, init: unknown) =>
      path === '/api/v1/admin/requests/{id}'
        ? Promise.resolve(ok({ ...detail([]), request: failed }))
        : lists(path, init),
    )
    page('/admin/requests?open=7')
    const sheet = within(await screen.findByRole('dialog'))
    const album = (await sheet.findByRole('heading', { level: 4, name: 'Night Bus' })).closest('li')
    expect(album?.textContent).toContain('HTTP 400')
  })

  it('says when a request that could not be handed over is tried again', async () => {
    const waiting = (id: number, title: string, nextAt: string) =>
      request(id, title, {
        state: 'approved',
        items: [
          item(id * 10, {
            decision: 'approved',
            state: 'approved',
            journey: {
              source: 'Radarr',
              steps: [
                { step: 'requested', status: 'done' },
                { step: 'approved', status: 'current', note: 'trying_again', nextAt },
              ],
            },
          }),
        ],
      })
    const ahead = new Date(Date.now() + 8.2 * 60_000).toISOString()
    serve([waiting(1, 'Inception', ahead), waiting(2, 'Arrival', '2026-11-02T12:00:00Z'), FAILED])
    page()
    expect(await screen.findByText('Retrying in 8 minutes')).toBeTruthy()
    expect(screen.getByText('Retrying shortly')).toBeTruthy()
    expect(screen.getAllByText(/^Retrying/)).toHaveLength(2)
  })

  it('searches, filters and sorts with everything in the URL and a count', async () => {
    serve([WAITING, APPROVED, FAILED])
    page('/admin/requests?sort=-title')
    await screen.findByText('3 entries')
    const table = screen.getByRole('table', { name: 'Requests' })
    const titles = () =>
      within(table)
        .getAllByRole('button', { name: /^Open / })
        .map((b) => b.textContent?.replace(/\d{4}$/, ''))
    expect(titles()).toEqual(['Inception', 'Dune', 'Arrival'])
    expect(screen.getByText('3 entries')).toBeTruthy()
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search title or member' }), {
      target: { value: 'ben' },
    })
    expect(screen.getByText('1 of 3 entries')).toBeTruthy()
    expect(where()).toContain('q=ben')
    fireEvent.click(screen.getByRole('radio', { name: 'Series' }))
    await waitFor(() => expect(where()).toContain('category=series'))
    expect(api.GET).toHaveBeenCalledWith('/api/v1/admin/requests', {
      params: { query: { state: undefined, category: 'series', memberId: undefined } },
    })
  })

  it('calls the private category "Private" and links the member (one link per row)', async () => {
    serve([WAITING])
    page()
    await screen.findByText('1 entry')
    expect(screen.getByRole('radio', { name: 'Private' })).toBeTruthy()
    expect(screen.queryByRole('radio', { name: 'NSFW' })).toBeNull()
    expect(screen.getByRole('link', { name: 'Open Anna Keller' }).getAttribute('href')).toBe(
      '/admin/people/members/7',
    )
    // The state chip is plain: no popover button per row.
    expect(screen.queryByRole('button', { name: /Waiting for approval/ })).toBeNull()
  })

  it('keeps a search out of the URL while the private area is open', async () => {
    serve([WAITING], {
      kind: 'admin',
      username: 'root',
      displayName: 'Root',
      privateCategory: { unlocked: true, unlockedUntil: '2026-11-07T21:14:00Z' },
    })
    page('/admin/requests', {
      kind: 'admin',
      username: 'root',
      displayName: 'Root',
      privateCategory: { unlocked: true, unlockedUntil: '2026-11-07T21:14:00Z' },
    })
    await screen.findByRole('table', { name: 'Requests' })
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search title or member' }), {
      target: { value: 'scene' },
    })
    expect(where()).not.toContain('q=')
  })

  it('offers bulk actions per what is chosen, never Revoke for waiting only', async () => {
    serve([WAITING, APPROVED, HIDDEN])
    page()
    await screen.findByText('3 entries')
    // A neutral private row is never chosen blind.
    expect(screen.queryByRole('checkbox', { name: /Private category/ })).toBeNull()
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select Inception' }))
    let bar = screen.getByRole('region', { name: '1 selected' })
    expect(within(bar).getByRole('button', { name: 'Approve 1' })).toBeTruthy()
    expect(within(bar).getByRole('button', { name: 'Decline 1' })).toBeTruthy()
    expect(within(bar).getByRole('button', { name: 'Revoke 1' })).toBeTruthy()
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select Arrival' }))
    bar = screen.getByRole('region', { name: '2 selected' })
    expect(within(bar).getByRole('button', { name: 'Approve 1' })).toBeTruthy()
    expect(within(bar).getByRole('button', { name: 'Revoke 2' })).toBeTruthy()
    api.POST.mockResolvedValue(ok({ decided: [1], skipped: [], undoable: false, held: [] }))
    fireEvent.click(within(bar).getByRole('button', { name: 'Approve 1' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/approvals/approve', {
        body: { requests: [{ id: 1, memberId: 7 }] },
      }),
    )
    await waitFor(() =>
      expect(toast).toHaveBeenCalledWith('Approved: Inception', { id: undefined }),
    )
  })

  it('opens the detail with the action bar of its state', async () => {
    serve([WAITING, FAILED])
    page('/admin/requests?open=3')
    const sheet = await screen.findByRole('dialog')
    await within(sheet).findByRole('button', { name: 'Submit again' })
    expect(within(sheet).queryByRole('button', { name: 'Approve' })).toBeNull()
    expect(within(sheet).getByRole('link', { name: 'Open download' }).getAttribute('href')).toBe(
      '/admin/downloads?open=44',
    )
    api.POST.mockResolvedValue(ok({ id: 44 }))
    fireEvent.click(within(sheet).getByRole('button', { name: 'Submit again' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/acquisitions/{id}/retry', {
        params: { path: { id: 44 } },
      }),
    )
  })

  it('lets a waiting request be approved or declined from its detail', async () => {
    serve([WAITING])
    page('/admin/requests?open=1')
    const sheet = await screen.findByRole('dialog')
    const approve = await within(sheet).findByRole('button', { name: 'Approve' })
    expect(approve.className).toContain('bg-polaris')
    expect(sheet.querySelectorAll('.bg-polaris')).toHaveLength(1)
    expect(within(sheet).getByRole('button', { name: 'Decline' })).toBeTruthy()
  })

  it('heads the progress of a one-album request with the album', async () => {
    const album = { id: 'ok', title: 'OK Computer' }
    serve([
      request(4, 'Radiohead', { kind: 'artist', category: 'music', items: [item(40, { album })] }),
    ])
    page('/admin/requests?open=4')
    const sheet = await screen.findByRole('dialog')
    expect(await within(sheet).findByText('OK Computer · Radiohead')).toBeTruthy()
  })

  it('keeps the cover of a music request square in its details', async () => {
    serve([request(4, 'Radiohead', { kind: 'artist', category: 'music', poster: 'mbid-4' })])
    page('/admin/requests?open=4')
    await expectSquareCover()
  })

  it('gives every row the same thumb slot, music and private rows too', async () => {
    const MUSIC = request(4, 'Radiohead', {
      kind: 'artist',
      category: 'music',
      poster: 'mbid-1',
      state: 'approved',
      items: [item(40, { decision: 'approved', state: 'approved' })],
    })
    serve([WAITING, MUSIC, HIDDEN])
    page()
    await screen.findByText('3 entries')
    const table = screen.getByRole('table', { name: 'Requests' })
    const rows = within(table).getAllByRole('row').slice(1)
    expect(rows).toHaveLength(3)
    for (const row of rows) {
      // One 32 × 48 slot in every row, whatever the cover's shape (or the lock).
      const slot = row.querySelector('[data-thumb]') as HTMLElement
      expect(slot.className).toContain('h-12')
      expect(slot.className).toContain('w-8')
      expect(slot.childElementCount).toBe(1)
    }
    // The square music cover fills the slot's width and sits centred in it.
    const cover = rows[1]?.querySelector('[data-thumb] [data-image-frame]') as HTMLElement
    expect(cover.className).toContain('aspect-square')
    expect(cover.className).toContain('w-full')
  })

  it('shows the state as a chip over one detail line', async () => {
    const steps = (step: string, status: string, extra: object = {}) => ({
      steps: [{ step, status, ...extra }],
    })
    const DOWNLOADING = request(5, 'Tenet', {
      state: 'in_progress',
      items: [
        item(50, {
          decision: 'approved',
          state: 'in_progress',
          progress: 0.42,
          journey: steps('downloading', 'current', { progress: 0.42 }) as never,
        }),
      ],
    })
    const HELD = request(6, 'OK Computer', {
      state: 'approved',
      category: 'music',
      kind: 'artist',
      items: [
        item(60, {
          decision: 'approved',
          state: 'approved',
          journey: { source: 'Lidarr', steps: [{ step: 'held', status: 'current' }] } as never,
        }),
      ],
    })
    const reason = 'Not on our servers, the family plan does not cover four-hour director cuts.'
    const DECLINED = request(7, 'Heat', {
      state: 'rejected',
      canRevoke: false,
      rejectReason: reason,
    })
    serve([WAITING, DOWNLOADING, HELD, DECLINED, FAILED, ARTIST_OFF])
    page()
    await screen.findByText('6 entries')
    const stateOf = (title: string) => {
      const row = screen
        .getByRole('button', { name: `Open ${title}` })
        .closest('[role="row"]') as HTMLElement
      return row.querySelector('[data-state-cell]') as HTMLElement
    }
    // Downloading: the chip names the state, the bar below carries the share.
    expect(within(stateOf('Tenet')).getByText('Downloading')).toBeTruthy()
    expect(within(stateOf('Tenet')).getByRole('progressbar').getAttribute('aria-valuenow')).toBe(
      '42',
    )
    // Held: the chip from the state table, the line says what happens next.
    expect(within(stateOf('OK Computer')).getByText('Held – Lidarr paused')).toBeTruthy()
    expect(within(stateOf('OK Computer')).getByText('Goes out once writes resume')).toBeTruthy()
    // Declined: the reason on one truncated line, in full as a tooltip (and in the sheet).
    const line = within(stateOf('Heat')).getByText(reason)
    expect(line.className).toContain('truncate')
    expect(line.getAttribute('title')).toBe(reason)
    // Failed: the source's error as the admin's hint.
    expect(within(stateOf('Dune')).getByText('HTTP 400')).toBeTruthy()
    // One Starr knows the way out of: its own sentence.
    expect(within(stateOf('Some Artist')).getByText(/^Lidarr .* but not its artist/)).toBeTruthy()
    expect(within(stateOf('Some Artist')).queryByText('raw error')).toBeNull()
    // Nothing more to say: the chip alone.
    expect(stateOf('Inception').childElementCount).toBe(1)
  })

  it('names the reason, the source message or a hint for the other detail lines', async () => {
    const REVOKED = request(10, 'Heat', {
      state: 'revoked',
      canRevoke: false,
      revokeReason: 'Approved by mistake',
    })
    const STUCK = request(11, 'Ronin', {
      state: 'in_progress',
      items: [
        item(110, {
          decision: 'approved',
          state: 'in_progress',
          sourceMessage: 'No files found are eligible for import',
          journey: { steps: [{ step: 'importing', status: 'warning' }] } as never,
        }),
      ],
    })
    const IMPORTING = request(12, 'Collateral', {
      state: 'in_progress',
      stage: 'importing',
      items: [item(120, { decision: 'approved', state: 'in_progress', progress: 1 })],
    })
    // A neutral private row: the server leaves the error out; it never reached the source.
    const PRIVATE_FAILED = request(13, 'Private category · request #13', {
      redacted: true,
      category: 'adult',
      state: 'failed',
      canRevoke: false,
      member: { id: 3, username: '', displayName: 'A member' },
      items: [item(130, { decision: 'approved', state: 'failed' })],
    })
    serve([REVOKED, STUCK, IMPORTING, PRIVATE_FAILED])
    page()
    await screen.findByText('4 entries')
    const stateOf = (title: string) => {
      const row = screen
        .getByRole('button', { name: `Open ${title}` })
        .closest('[role="row"]') as HTMLElement
      return row.querySelector('[data-state-cell]') as HTMLElement
    }
    expect(within(stateOf('Heat')).getByText('Approved by mistake')).toBeTruthy()
    expect(within(stateOf('Ronin')).getByText('Stuck at import')).toBeTruthy()
    expect(
      within(stateOf('Ronin')).getByText('No files found are eligible for import'),
    ).toBeTruthy()
    // Importing: the chip alone, no bar at 100 %.
    expect(within(stateOf('Collateral')).getByText('Importing')).toBeTruthy()
    expect(within(stateOf('Collateral')).queryByRole('progressbar')).toBeNull()
    // No error and nothing to submit again: a plain hint, no promise of a button.
    const hidden = stateOf('Private category · request #13')
    expect(within(hidden).getByText('Failed at the source.')).toBeTruthy()
    expect(within(hidden).queryByText(/Submit again/)).toBeNull()
  })

  it('says in the row and the detail when the member’s quota holds a request', async () => {
    const OVER = request(14, 'Dark', {
      kind: 'series',
      category: 'series',
      items: [
        item(140, { season: 1, decision: 'approved', state: 'approved' }),
        item(141, { season: 2, overQuota: { used: 1, limit: 1, days: 30 } }),
      ],
    })
    serve([OVER, WAITING])
    page()
    await screen.findByText('2 entries')
    const stateOf = (title: string) =>
      screen
        .getByRole('button', { name: `Open ${title}` })
        .closest('[role="row"]')
        ?.querySelector('[data-state-cell]') as HTMLElement
    expect(within(stateOf('Dark')).getByText('Over quota: 1 of 1 in the last 30 days')).toBeTruthy()
    // A waiting request without the marker keeps the chip alone.
    expect(stateOf('Inception').childElementCount).toBe(1)
    // Only the item the quota holds says so in the detail.
    fireEvent.click(screen.getByRole('button', { name: 'Open Dark' }))
    const sheet = await screen.findByRole('dialog')
    expect(await within(sheet).findByText('Over quota: 1 of 1 in the last 30 days')).toBeTruthy()
    expect(within(sheet).getAllByText(/Over quota/)).toHaveLength(1)
  })

  it('stacks rows as cards on phones', async () => {
    serve([WAITING])
    page()
    await screen.findByText('1 entry')
    const table = screen.getByRole('table', { name: 'Requests' })
    const row = within(table).getAllByRole('row')[1] as HTMLElement
    expect(row.className).toContain('max-md:flex-col')
  })
})

describe('Downloads (held, failed, stuck filters)', () => {
  const acquisition = (id: number, patch: Partial<Acquisition>): Acquisition =>
    ({
      id,
      redacted: false,
      title: `Title ${id}`,
      category: 'movies',
      state: 'downloading',
      submitAttempts: 1,
      createdAt: '2026-11-01T12:00:00Z',
      updatedAt: '2026-11-01T12:00:00Z',
      requests: 1,
      held: false,
      unwanted: false,
      stopPending: false,
      stopHeld: false,
      journey: NO_JOURNEY,
      serviceName: 'Radarr',
      ...patch,
    }) as Acquisition

  it('narrows to what needs attention, in the URL', async () => {
    const list = [
      acquisition(1, {}),
      acquisition(2, { state: 'failed', lastError: 'HTTP 400' }),
      acquisition(3, { state: 'pending', held: true }),
      acquisition(4, { sourceMessage: 'No files found are eligible for import' }),
    ]
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(ok(path === '/api/v1/admin/acquisitions' ? list : null)),
    )
    page('/admin/downloads')
    expect(await screen.findByText('4 entries')).toBeTruthy()
    fireEvent.click(screen.getByRole('radio', { name: 'Needs attention' }))
    await waitFor(() => expect(screen.getByText('3 entries')).toBeTruthy())
    expect(where()).toContain('show=attention')
    fireEvent.click(screen.getByRole('radio', { name: 'Stuck' }))
    await waitFor(() => expect(screen.getByText('1 entry')).toBeTruthy())
  })

  it('keeps the cover of a music download square in its details', async () => {
    const list = [acquisition(4, { category: 'music', poster: 'mbid-4' })]
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(ok(path === '/api/v1/admin/acquisitions' ? list : null)),
    )
    page('/admin/downloads?open=4')
    await expectSquareCover()
  })

  it('says of an album whose artist is off what to do, not the raw error', async () => {
    const list = [
      acquisition(9, {
        state: 'failed',
        category: 'music',
        serviceName: 'Lidarr',
        errorCode: 'artist_not_monitored',
        lastError: 'raw error',
      }),
    ]
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(ok(path === '/api/v1/admin/acquisitions' ? list : null)),
    )
    page('/admin/downloads?open=9')
    // In the table and in the details.
    await waitFor(() => expect(screen.getAllByText(/but not its artist/)).toHaveLength(2))
    expect(screen.queryByText('raw error')).toBeNull()
  })

  it('lists the albums not found for a week, as the Inbox counts them', async () => {
    const searching = (id: number, searches: number, overdue: boolean) =>
      acquisition(id, {
        state: 'submitted',
        category: 'music',
        serviceName: 'Lidarr',
        journey: {
          steps: [
            {
              step: 'searching',
              status: 'current',
              note: 'not_found_yet',
              notFound: { searches, lastAt: '2026-11-01T12:00:00Z', failing: false, overdue },
            },
          ],
        },
      })
    const list = [searching(6, 2, false), searching(7, 4, true), acquisition(8, {})]
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(ok(path === '/api/v1/admin/acquisitions' ? list : null)),
    )
    page('/admin/downloads?show=not_found')
    expect(await screen.findByText('1 entry')).toBeTruthy()
    expect(screen.getByText('Nothing found so far, searched 4 times')).toBeTruthy()
    fireEvent.click(screen.getByRole('radio', { name: 'Needs attention' }))
    await waitFor(() => expect(screen.getByText('1 entry')).toBeTruthy())
    fireEvent.click(screen.getByRole('radio', { name: 'All' }))
    expect(await screen.findByText('Nothing found so far, searched 2 times')).toBeTruthy()
  })

  it('shows an album waiting for the metadata as waiting, not as needing attention', async () => {
    const list = [
      acquisition(5, {
        state: 'pending',
        category: 'music',
        serviceName: 'Lidarr',
        errorCode: 'not_found',
        lastError: "Lidarr's metadata does not know album x",
        nextAttemptAt: '2026-11-02T12:00:00Z',
        metadataWaitDay: 4,
      }),
    ]
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(ok(path === '/api/v1/admin/acquisitions' ? list : null)),
    )
    page('/admin/downloads')
    expect(await screen.findByText("Waiting for Lidarr's metadata (day 4 of 30)")).toBeTruthy()
    expect(screen.queryByText(/Retrying/)).toBeNull()
    fireEvent.click(screen.getByRole('radio', { name: 'Needs attention' }))
    await waitFor(() => expect(screen.getByText('0 entries')).toBeTruthy())
  })
})

describe('PosterThumb', () => {
  it('builds a private image from the private catalog, never TMDB', () => {
    renderWithProviders(<PosterThumb file="0f1e2d3c" title="x" category="adult" />, {
      router: false,
    })
    const img = document.querySelector('img') as HTMLImageElement
    expect(img.getAttribute('src')).toBe('/api/v1/images/stashdb/300/0f1e2d3c')
  })

  it('shows the first letter when the cover cannot be loaded, and tries a new one', () => {
    const thumb = (file: string) => <PosterThumb file={file} title="Homogenic" category="music" />
    const { rerender } = render(thumb('mbid-1'))
    fireEvent.error(document.querySelector('img') as HTMLImageElement)
    expect(document.querySelector('img')).toBeNull()
    expect(screen.getByText('H')).toBeTruthy()
    rerender(thumb('mbid-2'))
    expect(document.querySelector('img')?.getAttribute('src')).toContain('mbid-2')
  })

  it('shows the lock when a private image cannot be loaded, never the title', () => {
    const { container } = render(
      <PosterThumb file="0f1e2d3c" title="Secret" category="adult" fill />,
    )
    fireEvent.error(document.querySelector('img') as HTMLImageElement)
    expect(container.querySelector('img')).toBeNull()
    expect(container.querySelector('svg')).not.toBeNull()
    expect(container.innerHTML).not.toContain('Secret')
    expect(container.textContent).toBe('')
  })

  it('shows a lock for a neutral private row', () => {
    renderWithProviders(<PosterThumb file={null} title="" category="adult" />, { router: false })
    expect(document.querySelector('img')).toBeNull()
    expect(document.querySelector('svg')).not.toBeNull()
  })
})

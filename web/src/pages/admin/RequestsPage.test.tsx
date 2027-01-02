import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest'
import { Link, Route, Routes, useLocation } from 'react-router'

import type {
  Acquisition,
  AdminRequest,
  AdminRequestItem,
  RequestTitle,
  RequestTitles,
} from '@/api/requests'
import { PosterThumb } from '@/components/PosterThumb'
import i18n from '@/i18n'
import { loadLanguage } from '@/lib/language'
import { NO_JOURNEY, ok, renderWithProviders } from '@/test/render'
import { setWidth } from '@/test/width'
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
    item(30, {
      decision: 'approved',
      state: 'failed',
      acquisitionId: 44,
      lastError: 'HTTP 400',
      needs: 'submit_again',
    }),
  ],
})
const HIDDEN = request(9, 'Private category · request #9', {
  redacted: true,
  category: 'adult',
  member: { id: 3, username: '', displayName: 'A member' },
})

const ARTIST_OFF = request(5, 'Some Artist', {
  titleId: 'artist',
  state: 'failed',
  kind: 'artist',
  category: 'music',
  items: [
    item(50, {
      decision: 'approved',
      needs: 'submit_again',
      state: 'failed',
      acquisitionId: 45,
      errorCode: 'artist_not_monitored',
      lastError: 'raw error',
      journey: { ...NO_JOURNEY, source: 'Lidarr' },
    }),
  ],
})

const TITLES = '/api/v1/admin/requests/titles'
/** What was asked of the list last. */
const asked = () =>
  api.POST.mock.calls.filter(([path]) => path === TITLES).at(-1)?.[1].body as Record<
    string,
    unknown
  >

const standing = (i: AdminRequestItem) =>
  i.decision === 'pending_approval' || i.state === 'failed'
    ? 0
    : i.decision !== 'approved'
      ? 3
      : i.state === 'available'
        ? 2
        : 1
const keyOf = (r: AdminRequest, i: AdminRequestItem) => i.album?.id ?? r.titleId ?? String(r.id)
const VIEWS = ['needs_you', 'on_the_way', 'there'] as const

/** As the server lists requests: one title each, with everybody who asked for it. */
function titlesOf(list: AdminRequest[], body: Record<string, unknown>): RequestTitles {
  const search = String(body.search ?? '').toLowerCase()
  const titles = new Map<string, RequestTitle>()
  for (const one of list) {
    for (const key of new Set(one.items.map((i) => keyOf(one, i)))) {
      const items = one.items.filter((i) => keyOf(one, i) === key)
      const album = items[0]?.album ?? null
      const texts = [one.title, one.member.displayName, album?.title ?? '']
      if (!texts.some((text) => text.toLowerCase().includes(search))) continue
      const title = titles.get(key) ?? {
        key,
        album,
        decided: one.decided,
        requests: [],
        because: [],
      }
      const others = one.items.filter((i) => !items.includes(i))
      title.requests.push({
        request: { ...one, items },
        otherItems: others.map((i) => ({
          album: i.album?.title,
          season: i.season,
          pending: i.decision === 'pending_approval',
        })),
      })
      titles.set(key, title)
    }
  }
  const at = (title: RequestTitle) =>
    Math.min(...title.requests.flatMap((r) => r.request.items.map(standing)))
  const all = [...titles.values()]
  for (const title of all) {
    const items = title.requests.flatMap((r) => r.request.items)
    title.because = items.filter((i) => standing(i) === at(title)).map((i) => i.id)
  }
  const [needsYou, onTheWay, there] = [0, 1, 2].map((n) => all.filter((t) => at(t) === n).length)
  const view = (body.view ?? (needsYou ? 'needs_you' : 'on_the_way')) as RequestTitles['view']
  const shown = all.filter((t) => view === 'all' || VIEWS[at(t)] === view)
  if (body.sort === 'title') {
    shown.sort((a, b) => a.requests[0]!.request.title.localeCompare(b.requests[0]!.request.title))
    if (body.descending) shown.reverse()
  }
  return {
    view,
    counts: { needsYou: needsYou!, onTheWay: onTheWay!, there: there!, all: all.length },
    titles: shown.slice(0, Number(body.limit)),
  }
}

/** What every other POST answers. */
const write = vi.fn()

function serve(list: AdminRequest[], me: unknown = null) {
  api.POST.mockImplementation((path: string, init: { body: Record<string, unknown> }) =>
    path === TITLES
      ? Promise.resolve(ok(titlesOf(list, init.body)))
      : (write(path, init) as Promise<unknown>),
  )
  api.GET.mockImplementation((path: string, init?: { params?: { path?: { id?: number } } }) => {
    if (path === '/api/v1/admin/requests/{id}') {
      const found = list.find((r) => r.id === init?.params?.path?.id)
      return Promise.resolve(
        ok({
          request: found,
          others: list.filter((r) => r !== found && r.titleId === found?.titleId),
          events: [],
          deliveries: [],
          corrections: [],
          files: [],
        }),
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

function page(path = '/admin/requests?view=all', me?: unknown) {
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

/** The filters are behind a button that says how many are set. */
const openFilter = (active = 0) =>
  fireEvent.click(
    screen.getByRole('button', { name: active > 0 ? `Filter (${active})` : 'Filter' }),
  )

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
    write.mockReset()
    toast.mockReset()
  })

  it('says of each album what was decided, and whose step it was', async () => {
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
    // A request for several albums lists them; each opens as its own title.
    fireEvent.click(await sheet.findByRole('button', { name: 'Night Bus' }))
    expect(where()).toContain('open=6&album=rg-5')
    expect(await sheet.findByText(/It took the likeliest it knows: 2017, 12 tracks\./)).toBeTruthy()
    const history = () =>
      fireEvent.click(sheet.getByRole('button', { name: 'History and details' }))
    history()
    expect(sheet.getByRole('heading', { name: 'Why?' })).toBeTruthy()
    // Nov 2 belongs to the other album.
    expect(sheet.queryByText(/Nov 2, 2026/)).toBeNull()
    // Five steps are one below the other where there is no room.
    expect(document.querySelectorAll('[data-layout="column"]').length).toBe(1)
    fireEvent.click(sheet.getByRole('button', { name: 'All 2 albums of this request' }))
    fireEvent.click(await sheet.findByRole('button', { name: 'Day Bus' }))
    await sheet.findByRole('button', { name: 'All 2 albums of this request' })
    expect(sheet.queryByText(/It took the likeliest/)).toBeNull()
    history()
    expect(sheet.queryByRole('heading', { name: 'Why?' })).toBeNull()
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
    expect(sheet.getByText('Starr waits for your answer.')).toBeTruthy()
    // The answers have what could be changed about the files.
    fireEvent.click(sheet.getByRole('button', { name: 'Change something' }))
    expect(sheet.queryByRole('button', { name: 'Wrong album' })).toBeNull()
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
    expect(asked()).toMatchObject({ decided: 'week', view: 'all' })
    openFilter(1)
    const filter = screen.getByRole('combobox', { name: 'Music' })
    expect(filter).toHaveProperty('value', 'decided:week')
    fireEvent.change(filter, { target: { value: 'decided:any' } })
    await waitFor(() => expect(asked()).toMatchObject({ decided: 'any' }))
    expect(where()).toContain('decided=any')
    // Still there with nothing set: only a page without such music does not have it.
    fireEvent.change(filter, { target: { value: '' } })
    await waitFor(() => expect(where()).not.toContain('decided'))
    expect(screen.queryByRole('combobox', { name: 'Music' })).toBeNull()
  })

  describe('music without a download service', () => {
    const album = (
      id: number,
      title: string,
      whereabouts: AdminRequestItem['whereabouts'],
      patch: Partial<AdminRequestItem> = {},
    ) =>
      item(id, {
        decision: 'approved',
        state: 'submitted',
        acquisitionId: id,
        album: { id: `rg-${id}`, title },
        journey: { ...NO_JOURNEY, wishlist: true },
        whereabouts,
        ...patch,
      })
    const artist = (id: number, name: string, ...items: AdminRequestItem[]) =>
      request(id, name, { kind: 'artist', category: 'music', state: 'submitted', items })
    const listed = (id: number, title: string, ...requests: number[]) => ({
      id,
      artist: 'Some Artist',
      title,
      primaryType: 'album',
      secondaryTypes: [],
      requests: requests.map((r) => ({ id: r })),
    })
    const serveMusic = (list: AdminRequest[], albums: object[] = [], services: object[] = []) => {
      serve(list)
      const others = api.GET.getMockImplementation() as (...a: unknown[]) => Promise<unknown>
      api.GET.mockImplementation((path: string, init: unknown) =>
        path === '/api/v1/admin/attention'
          ? Promise.resolve(ok({ wishlist: true, items: [] }))
          : path === '/api/v1/admin/wishlist'
            ? Promise.resolve(ok(albums))
            : path === '/api/v1/admin/acquisition-services'
              ? Promise.resolve(ok(services))
              : others(path, init),
      )
    }

    it('is picked by how its albums are, on the server, one choice at a time', async () => {
      serveMusic([artist(6, 'Some Artist', album(5, 'Night Bus', undefined))])
      page('/admin/requests?decided=week')
      await screen.findByRole('button', { name: /^Open / })
      openFilter(1)
      const filter = await screen.findByRole('combobox', { name: 'Music' })
      expect(
        within(filter)
          .getAllByRole('option')
          .map((o) => o.textContent),
      ).toEqual([
        'All requests',
        'All open albums at Starr',
        'Nothing found',
        'Needs attention',
        'Not out yet',
        'Marked by hand',
        'Matched by Starr',
        'Decided by Starr, last 7 days',
        'Decided by Starr, any time',
      ])
      fireEvent.change(filter, { target: { value: 'music:not_found' } })
      await waitFor(() => expect(asked()).toMatchObject({ music: 'not_found', limit: 5000 }))
      expect(asked().decided).toBeUndefined()
      expect(where()).toBe('/admin/requests?music=not_found&view=all')
    })

    it('says at the request what its chip leaves open', async () => {
      const nextTryAt = new Date(Date.now() + 3 * 86_400_000 + 60_000).toISOString()
      serveMusic([
        artist(1, 'A', album(11, 'One', { station: 'not_found', nextTryAt })),
        artist(2, 'B', album(12, 'Two', { station: 'unavailable', nextTryAt: day(1) })),
        artist(3, 'C', album(13, 'Three', { station: 'not_out_yet' })),
        artist(4, 'D', album(14, 'Four', { station: 'partly_there', nextTryAt })),
        artist(
          5,
          'E',
          album(15, 'Five', { station: 'not_found', nextTryAt }),
          album(
            16,
            'Six',
            { station: 'waiting_for_server', nextStep: 'check_server' },
            { needs: 'check_server' },
          ),
        ),
        artist(
          6,
          'F',
          album(
            17,
            'Seven',
            { station: 'wanted', nextStep: 'confirm_match' },
            { needs: 'confirm_match' },
          ),
        ),
      ])
      page('/admin/requests?music=open')
      const row = async (name: string) =>
        (await screen.findByRole('button', { name: new RegExp(` – ${name}$`) })).closest('tr')
          ?.textContent
      expect(await row('A')).toContain('Nothing found · next try in 3 days')
      expect(await row('B')).toContain('Not to be had · next try shortly')
      expect(await row('C')).toContain('Not out yet')
      expect(await row('D')).toContain('Next try in 3 days')
      expect(
        (await screen.findByRole('button', { name: 'Open Six – E' })).closest('tr')?.textContent,
      ).toContain('Not recognised on your music server')
      expect(await row('F')).toContain('Waits for your answer')
    })

    it('says the problem of a service that is asked again, and what waits for an answer', async () => {
      const said = (step: string, status: string, detail?: string) => ({
        ...NO_JOURNEY,
        wishlist: true,
        steps: [{ step, status: 'warning', reported: { status, at: day(1) }, detail }],
      })
      const stuck = (id: number, status: string, detail?: string) =>
        album(id, 'One', undefined, {
          journey: said('searching', status, detail) as unknown as AdminRequestItem['journey'],
          needs: status === 'unclear' ? 'answer' : null,
        })
      serveMusic([
        artist(1, 'A', stuck(11, 'failed', 'login expired')),
        artist(2, 'B', stuck(12, 'failed')),
        artist(3, 'C', stuck(13, 'unclear')),
        artist(4, 'D', album(14, 'Four', { station: 'went_wrong' })),
        artist(5, 'E', album(15, 'Five', { station: 'sorting' })),
      ])
      page('/admin/requests?music=attention')
      const row = async (name: string) =>
        (await screen.findByRole('button', { name: new RegExp(` – ${name}$`) })).closest('tr')
          ?.textContent
      // It goes on by itself, so the chip does not ask for anybody.
      expect(await row('A')).toContain('Searchinglogin expired')
      expect(await row('B')).toContain('Your service reports a problem.')
      expect(await row('C')).toContain('Needs youWaits for your answer')
      expect(await row('D')).toContain('A problem was reported')
      expect(await row('E')).toContain('The files are being tagged and sorted.')
      expect(screen.queryByText(/Check it at the source/)).toBeNull()
    })

    it('exports what the search found', async () => {
      const writeText = vi.fn().mockResolvedValue(undefined)
      Object.assign(navigator, { clipboard: { writeText } })
      const both = [album(11, 'Night Bus', undefined), album(12, 'Harbour', undefined)]
      serveMusic(
        [artist(1, 'Some Artist', ...both)],
        [listed(11, 'Night Bus', 1), listed(12, 'Harbour', 1)],
      )
      const copied = async (query: string) => {
        writeText.mockClear()
        const view = page(`/admin/requests?music=open&q=${query}`)
        const button = await screen.findByRole('button', { name: 'Export' })
        await waitFor(() => expect(button).toHaveProperty('disabled', false))
        fireEvent.keyDown(button, { key: 'Enter' })
        fireEvent.click(await screen.findByRole('menuitem', { name: 'Copy as text' }))
        await waitFor(() => expect(writeText).toHaveBeenCalledOnce())
        view.unmount()
        return (writeText.mock.calls[0][0] as string).trimEnd().split('\n').length
      }
      expect(await copied('night')).toBe(1)
      expect(await copied('some')).toBe(2)
    })

    it('is found by the title of an album', async () => {
      serveMusic([
        artist(1, 'A', album(11, 'Night Bus', undefined)),
        artist(2, 'B', album(12, 'Harbour', undefined)),
      ])
      page('/admin/requests?q=night')
      expect(await screen.findByRole('button', { name: 'Open Night Bus – A' })).toBeTruthy()
      expect(screen.queryByRole('button', { name: 'Open Harbour – B' })).toBeNull()
    })

    it('copies what is shown, one line per album', async () => {
      const writeText = vi.fn().mockResolvedValue(undefined)
      Object.assign(navigator, { clipboard: { writeText } })
      serveMusic(
        [
          artist(1, 'Some Artist', album(11, 'Night Bus', undefined)),
          artist(2, 'Some Artist', album(11, 'Night Bus', undefined)),
        ],
        // The last one belongs to a request that is not shown.
        [listed(11, 'Night Bus', 1, 2), listed(12, 'Harbour', 3)],
      )
      page('/admin/requests?music=open')
      const button = await screen.findByRole('button', { name: 'Export' })
      await waitFor(() => expect(button).toHaveProperty('disabled', false))
      expect(api.GET).toHaveBeenCalledWith('/api/v1/admin/wishlist', {
        params: { query: { music: 'open' } },
      })
      // Radix opens menus on pointer down or a key.
      fireEvent.keyDown(button, { key: 'Enter' })
      fireEvent.click(await screen.findByRole('menuitem', { name: 'Copy as text' }))
      await waitFor(() => expect(writeText).toHaveBeenCalledOnce())
      expect(writeText.mock.calls[0][0]).toBe('Some Artist – Night Bus (Album)\n')
    })

    it('exports a marked album whose requests have all ended', async () => {
      const ended = album(11, 'Night Bus', undefined, { decision: 'revoked' })
      serveMusic([artist(1, 'Some Artist', ended)], [listed(11, 'Night Bus')])
      page('/admin/requests?music=by_hand')
      const button = await screen.findByRole('button', { name: 'Export' })
      await waitFor(() => expect(button).toHaveProperty('disabled', false))
    })

    it('has nothing to export without such a filter', async () => {
      serveMusic([artist(1, 'A', album(11, 'Night Bus', undefined))])
      page()
      await screen.findByRole('button', { name: /^Open / })
      openFilter()
      await screen.findByRole('combobox', { name: 'Music' })
      expect(screen.queryByRole('button', { name: 'Export' })).toBeNull()
    })

    it('names the state for both only while nobody but the admin brings albums', async () => {
      const state = async () =>
        within(await screen.findByRole('combobox', { name: 'State' }))
          .getAllByRole('option')
          .map((o) => o.textContent)
      serveMusic([])
      const view = page()
      openFilter()
      await waitFor(async () => expect(await state()).toContain('Searching / Waiting for files'))
      view.unmount()
      serveMusic([], [], [{ id: 1, role: 'adapter', state: 'connected' }])
      page()
      openFilter()
      await screen.findByRole('combobox', { name: 'Music' })
      expect(await state()).toContain('Searching')
    })
  })

  it('says why Starr could not take an album over', async () => {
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
    const sheet = within(await screen.findByRole('dialog', { name: 'Night Bus' }))
    expect(await sheet.findByText('HTTP 400')).toBeTruthy()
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

  it('names the album in the controls of a row, as an artist can have several', async () => {
    const album = (id: number, title: string) =>
      request(id, 'Some Artist', {
        kind: 'artist',
        category: 'music',
        items: [item(id * 10, { decision: 'pending_approval', album: { id: `rg-${id}`, title } })],
      })
    serve([album(1, 'First'), album(2, 'Second')])
    page()
    expect(await screen.findByRole('checkbox', { name: 'Select First – Some Artist' })).toBeTruthy()
    expect(screen.getByRole('checkbox', { name: 'Select Second – Some Artist' })).toBeTruthy()
    expect(screen.getByRole('button', { name: 'Open Second – Some Artist' })).toBeTruthy()
  })

  it('searches, filters and sorts on the server, with everything in the URL and a count', async () => {
    serve([WAITING, APPROVED, FAILED])
    page('/admin/requests?view=all&sort=-title')
    await screen.findByText('3 entries')
    const table = screen.getByRole('table', { name: 'Requests' })
    const titles = () =>
      within(table)
        .getAllByRole('button', { name: /^Open / })
        .map((b) => b.textContent?.replace(/\d{4}$/, ''))
    expect(titles()).toEqual(['Inception', 'Dune', 'Arrival'])
    expect(asked()).toMatchObject({ sort: 'title', descending: true })
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search title, album or member' }), {
      target: { value: 'ben' },
    })
    expect(await screen.findByText('1 entry')).toBeTruthy()
    expect(asked()).toMatchObject({ search: 'ben' })
    expect(where()).toContain('q=ben')
    openFilter()
    fireEvent.change(screen.getByRole('combobox', { name: 'Category' }), {
      target: { value: 'series' },
    })
    await waitFor(() => expect(where()).toContain('category=series'))
    await waitFor(() => expect(asked()).toMatchObject({ category: 'series', search: 'ben' }))
    fireEvent.click(screen.getByRole('button', { name: 'Reset' }))
    await waitFor(() => expect(where()).not.toContain('category'))
  })

  const view = (name: RegExp) => screen.getByRole('radio', { name })
  const rows = () =>
    screen.queryAllByRole('button', { name: /^Open / }).map((b) => b.getAttribute('aria-label'))

  it('opens on what needs the admin, with the numbers of all views', async () => {
    const list = [
      WAITING,
      APPROVED,
      request(4, 'Heat', {
        state: 'rejected',
        canRevoke: false,
        items: [item(40, { decision: 'rejected', state: 'rejected' })],
      }),
    ]
    serve(list)
    page('/admin/requests')
    await screen.findByText('1 entry')
    expect(rows()).toEqual(['Open Inception'])
    expect(view(/^Needs you\s?1$/).getAttribute('aria-checked')).toBe('true')
    // A declined one is counted only under "All".
    expect(view(/^All\s?3$/)).toBeTruthy()
    expect(api.POST.mock.calls[0]?.[1].body.view).toBeUndefined()
    fireEvent.click(view(/^On the way/))
    await waitFor(() => expect(rows()).toEqual(['Open Arrival']))
    expect(where()).toBe('/admin/requests?view=on_the_way')
  })

  it('does not leave the view it opened on once the last one is answered', async () => {
    serve([WAITING, APPROVED])
    page('/admin/requests')
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Select Inception' }))
    serve([APPROVED])
    write.mockResolvedValue(ok({ decided: [1], skipped: [], undoable: false, held: [] }))
    fireEvent.click(screen.getByRole('button', { name: 'Approve 1' }))
    expect(await screen.findByText('Nothing needs you right now.')).toBeTruthy()
  })

  it('opens on what is on the way if nothing needs the admin', async () => {
    serve([APPROVED])
    page('/admin/requests')
    await waitFor(() => expect(rows()).toEqual(['Open Arrival']))
    expect(view(/^On the way/).getAttribute('aria-checked')).toBe('true')
  })

  it('takes a link with a filter as all that matches, and a filter within a view as that view', async () => {
    serve([WAITING, APPROVED])
    const linked = page('/admin/requests?member=7')
    await screen.findByText('2 entries')
    expect(asked()).toMatchObject({ memberId: 7, view: 'all' })
    linked.unmount()
    page('/admin/requests')
    await screen.findByText('1 entry')
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'arrival' } })
    await waitFor(() => expect(where()).toContain('view=needs_you'))
    // It matches elsewhere: one press away.
    fireEvent.click(await screen.findByRole('button', { name: 'Show the match under “All”' }))
    await waitFor(() => expect(rows()).toEqual(['Open Arrival']))
  })

  it('shows one row for a title and names whose request a decision is about', async () => {
    const two = { kind: 'artist', category: 'music', titleId: 'artist' } as const
    const album = (id: number, n: number, title: string) =>
      item(id, { decision: 'approved', state: 'submitted', album: { id: `rg-${n}`, title } })
    const anna = request(1, 'Some Artist', {
      ...two,
      items: [album(11, 1, 'Night Bus'), album(12, 2, 'Harbour')],
    })
    const ben = request(2, 'Some Artist', {
      ...two,
      member: { id: 8, username: 'ben', displayName: 'Ben Okafor' },
      items: [album(21, 1, 'Night Bus')],
    })
    serve([anna, ben])
    page('/admin/requests?view=all')
    await screen.findByText('2 entries')
    const row = screen.getByRole('button', { name: 'Open Night Bus – Some Artist' }).closest('tr')
    expect(row?.textContent).toMatch(/Anna Keller.*Ben Okafor/)
    fireEvent.click(screen.getByRole('button', { name: 'Open Night Bus – Some Artist' }))
    const sheet = within(await screen.findByRole('dialog', { name: 'Night Bus' }))
    fireEvent.click(await sheet.findByRole('button', { name: 'Change something' }))
    const revoke = sheet.getByRole('button', { name: 'Revoke the request of Anna Keller' })
    const then = document.getElementById(revoke.getAttribute('aria-describedby') as string)
    expect(then?.textContent).toMatch(/Ben Okafor still wants it\./)
    expect(then?.textContent).toMatch(/also about Harbour/)
    fireEvent.click(revoke)
    const dialog = within(await screen.findByRole('dialog', { name: /Revoke/ }))
    expect(dialog.getByText('The request of Anna Keller.')).toBeTruthy()
    expect(dialog.getByText(/also about Harbour/)).toBeTruthy()
  })

  describe('what a decision is about, and who still wants it', () => {
    const BEN = { id: 8, username: 'ben', displayName: 'Ben Okafor' }
    const season = (id: number, n: number, patch: Partial<AdminRequestItem> = {}) =>
      item(id, { season: n, decision: 'approved', state: 'submitted', ...patch })
    const PENDING = { decision: 'pending_approval', state: 'pending_approval' } as const
    const series = (id: number, items: AdminRequestItem[], patch: Partial<AdminRequest> = {}) =>
      request(id, 'Severance', {
        kind: 'series',
        category: 'series',
        titleId: 'severance',
        items,
        ...patch,
      })
    const album = (id: number, n: number, title: string, patch: Partial<AdminRequestItem> = {}) =>
      item(id, {
        decision: 'approved',
        state: 'submitted',
        album: { id: `rg-${n}`, title },
        ...patch,
      })
    const music = (id: number, items: AdminRequestItem[], patch: Partial<AdminRequest> = {}) =>
      request(id, 'Some Artist', {
        kind: 'artist',
        category: 'music',
        titleId: 'artist',
        items,
        ...patch,
      })
    const opened = async (path: string) => {
      page(path)
      const sheet = within(await screen.findByRole('dialog'))
      await sheet.findByRole('button', { name: 'History and details' })
      return sheet
    }
    /** What can be changed, with what comes of it. */
    const changes = (sheet: Awaited<ReturnType<typeof opened>>) => {
      fireEvent.click(sheet.getByRole('button', { name: 'Change something' }))
      return Object.fromEntries(
        sheet
          .getAllByRole('button', { name: /^Revoke/ })
          .map((b) => [
            b.getAttribute('aria-label'),
            document.getElementById(b.getAttribute('aria-describedby') as string)?.textContent,
          ]),
      )
    }

    it('names the seasons, and who wants the same ones', async () => {
      serve([series(1, [season(11, 1)]), series(2, [season(21, 2, PENDING)], { member: BEN })])
      const sheet = await opened('/admin/requests?open=1')
      expect(sheet.getByText('2010 · S01, S02')).toBeTruthy()
      expect(sheet.getByText('Ben Okafor waits for your approval for S02.')).toBeTruthy()
      const all = changes(sheet)
      expect(Object.keys(all)).toEqual([
        'Revoke the request of Anna Keller: S01',
        'Revoke the request of Ben Okafor: S02',
      ])
      for (const then of Object.values(all)) expect(then).toMatch(/^Nobody else wants it/)
    })

    it('tells how the opened request goes, though another one waits over a quota', async () => {
      const failed = { state: 'failed', acquisitionId: 44, lastError: 'HTTP 400' } as const
      serve([
        request(1, 'Inception', {
          titleId: 'inception',
          member: BEN,
          items: [item(11, { decision: 'approved', ...failed })],
        }),
        request(2, 'Inception', {
          titleId: 'inception',
          items: [item(21, { ...PENDING, overQuota: { used: 5, limit: 5, days: 7 } })],
        }),
      ])
      const sheet = await opened('/admin/requests?open=1')
      expect(sheet.getByText('Anna Keller waits for your approval.')).toBeTruthy()
      expect(sheet.getByRole('button', { name: /Submit again/ })).toBeTruthy()
    })

    it('shows each season as it is for those who want it, and none that nobody wants', async () => {
      const ended = (decision: 'cancelled' | 'rejected') => ({ decision, state: decision })
      serve([
        series(1, [season(11, 1, ended('cancelled')), season(12, 4)]),
        series(2, [season(21, 1), season(22, 2), season(23, 3, ended('rejected'))], {
          member: BEN,
        }),
      ])
      const sheet = await opened('/admin/requests?open=1')
      expect(sheet.getByText('2010 · S01, S02, S04')).toBeTruthy()
      expect(sheet.queryByText('Withdrawn')).toBeNull()
    })

    it('never says of a private one whether others want it', async () => {
      serve([
        request(1, '', {
          category: 'adult',
          redacted: true,
          items: [item(11, { decision: 'approved', state: 'submitted' })],
        }),
      ])
      const all = changes(await opened('/admin/requests?open=1'))
      expect(Object.keys(all)).toEqual(['Revoke the request'])
      expect(all['Revoke the request']).toMatch(/^The whole request ends/)
    })

    it('never counts a second request of the same member as somebody else', async () => {
      serve([series(1, [season(11, 1)]), series(2, [season(21, 1), season(22, 2)])])
      const all = changes(await opened('/admin/requests?open=1'))
      expect(Object.keys(all)).toHaveLength(2)
      for (const then of Object.values(all)) expect(then).toMatch(/^Nobody else wants it/)
    })

    it('says so where others want only some of it', async () => {
      serve([
        series(1, [season(11, 1), season(12, 2)]),
        series(2, [season(21, 2)], { member: BEN }),
      ])
      const all = changes(await opened('/admin/requests?open=1'))
      expect(all['Revoke the request of Anna Keller: S01, S02']).toMatch(/^The whole request ends/)
      expect(all['Revoke the request of Ben Okafor: S02']).toMatch(/Anna Keller still wants it/)
    })

    it('leaves out who no longer wants this album, though another of theirs is there', async () => {
      const anna = music(1, [
        album(11, 1, 'Night Bus', { decision: 'cancelled', state: 'cancelled' }),
        album(12, 2, 'Harbour', { state: 'available' }),
      ])
      serve([anna, music(2, [album(21, 1, 'Night Bus')], { member: BEN })])
      const sheet = await opened('/admin/requests?open=2&album=rg-1')
      expect(sheet.getByText('for Ben Okafor')).toBeTruthy()
      const all = changes(sheet)
      expect(Object.keys(all)).toEqual(['Revoke the request of Ben Okafor'])
      expect(all['Revoke the request of Ben Okafor']).toMatch(/^Nobody else wants it/)
    })

    it('heads an ended request with its own member', async () => {
      const declined = { decision: 'rejected', state: 'rejected' } as const
      serve([
        series(1, [season(11, 1, declined)], { state: 'rejected', canRevoke: false }),
        series(2, [season(21, 1)], { member: BEN }),
      ])
      const sheet = await opened('/admin/requests?open=1')
      expect(sheet.getByText('for Anna Keller')).toBeTruthy()
      expect(sheet.queryByRole('button', { name: 'Change something' })).toBeNull()
      // The other one is a press away.
      fireEvent.click(sheet.getByRole('button', { name: 'History and details' }))
      fireEvent.click(sheet.getByRole('button', { name: /^Ben Okafor/ }))
      expect(await sheet.findByText('for Ben Okafor')).toBeTruthy()
    })

    it('says which other albums an approval in the list is about', async () => {
      serve([
        music(1, [
          album(11, 1, 'Night Bus', PENDING),
          album(12, 2, 'Harbour', PENDING),
          album(13, 3, 'Day Bus'),
        ]),
      ])
      page('/admin/requests?view=all')
      const box = await screen.findByRole('checkbox', { name: 'Select Night Bus – Some Artist' })
      fireEvent.click(box)
      expect(screen.getByText(/approved or declined with it: Harbour\.$/)).toBeTruthy()
      fireEvent.click(screen.getByRole('checkbox', { name: 'Select Harbour – Some Artist' }))
      expect(screen.queryByText(/approved or declined with/)).toBeNull()
    })

    it('links to MusicBrainz from the details', async () => {
      serve([music(1, [album(11, 1, 'Night Bus')])])
      const sheet = await opened('/admin/requests?open=1')
      fireEvent.click(sheet.getByRole('button', { name: 'History and details' }))
      expect(
        sheet.getByRole('link', { name: /Night Bus at MusicBrainz/ }).getAttribute('href'),
      ).toBe('https://musicbrainz.org/release-group/rg-1')
    })
  })

  it('opens anew on what needs the admin after a link with a filter', async () => {
    serve([WAITING, APPROVED])
    renderWithProviders(
      <Routes>
        <Route
          path="*"
          element={
            <>
              <Link to="/admin/requests">menu</Link>
              <RequestsPage />
              <Where />
            </>
          }
        />
      </Routes>,
      { path: '/admin/requests?state=approved' },
    )
    await screen.findByText('2 entries')
    fireEvent.click(screen.getByRole('link', { name: 'menu' }))
    await waitFor(() => expect(rows()).toEqual(['Open Inception']))
    expect(view(/^Needs you/).getAttribute('aria-checked')).toBe('true')
  })

  it('shows all music that matches, whatever view one was in', async () => {
    serve([WAITING, APPROVED])
    const others = api.GET.getMockImplementation() as (...a: unknown[]) => Promise<unknown>
    api.GET.mockImplementation((path: string, init: unknown) =>
      path === '/api/v1/admin/attention'
        ? Promise.resolve(ok({ wishlist: true, items: [] }))
        : others(path, init),
    )
    page('/admin/requests?view=needs_you')
    await screen.findByText('1 entry')
    openFilter()
    fireEvent.change(await screen.findByRole('combobox', { name: 'Music' }), {
      target: { value: 'music:open' },
    })
    await waitFor(() => expect(where()).toContain('view=all'))
  })

  it('approves each of several members, or all of them', async () => {
    const ben = { ...WAITING, id: 2, member: { id: 8, username: 'ben', displayName: 'Ben Okafor' } }
    serve([WAITING, { ...ben, items: [item(20)] }])
    page('/admin/requests?open=1')
    const sheet = within(await screen.findByRole('dialog'))
    expect(await sheet.findByText('Ben Okafor waits for your approval.')).toBeTruthy()
    write.mockResolvedValue(ok({ decided: [2], skipped: [], undoable: false, held: [] }))
    fireEvent.click(sheet.getByRole('button', { name: 'Approve for Ben Okafor' }))
    await waitFor(() =>
      expect(write).toHaveBeenCalledWith('/api/v1/admin/approvals/approve', {
        body: { requests: [{ id: 2, memberId: 8 }] },
      }),
    )
    const all = sheet.getByRole('button', { name: 'Approve all 2' })
    expect(all.className).toContain('bg-polaris')
    expect(document.querySelectorAll('[role=dialog] .bg-polaris')).toHaveLength(1)
  })

  it('calls the private category "Private" and links the member (one link per row)', async () => {
    serve([WAITING])
    page()
    await screen.findByText('1 entry')
    openFilter()
    expect(screen.getByRole('option', { name: 'Private' })).toBeTruthy()
    expect(screen.queryByRole('option', { name: 'NSFW' })).toBeNull()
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
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search title, album or member' }), {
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
    write.mockResolvedValue(ok({ decided: [1], skipped: [], undoable: false, held: [] }))
    fireEvent.click(within(bar).getByRole('button', { name: 'Approve 1' }))
    await waitFor(() =>
      expect(write).toHaveBeenCalledWith('/api/v1/admin/approvals/approve', {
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
    fireEvent.click(within(sheet).getByRole('button', { name: 'History and details' }))
    expect(within(sheet).getByRole('link', { name: 'Open download' }).getAttribute('href')).toBe(
      '/admin/downloads?open=44',
    )
    write.mockResolvedValue(ok({ id: 44 }))
    fireEvent.click(within(sheet).getByRole('button', { name: 'Submit again' }))
    await waitFor(() =>
      expect(write).toHaveBeenCalledWith('/api/v1/admin/acquisitions/{id}/retry', {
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

  it('is headed with the album it is about, and names the artist below', async () => {
    const album = { id: 'ok', title: 'OK Computer' }
    serve([
      request(4, 'Radiohead', { kind: 'artist', category: 'music', items: [item(40, { album })] }),
    ])
    page('/admin/requests?open=4')
    const sheet = await screen.findByRole('dialog')
    expect(await within(sheet).findByRole('heading', { name: 'OK Computer' })).toBeTruthy()
    expect(within(sheet).getByText(/^Radiohead/)).toBeTruthy()
    expect(within(sheet).getByText('for Anna Keller')).toBeTruthy()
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
          needs: 'resume_writes',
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
    // Held: the chip asks for the admin, the line says what for.
    expect(within(stateOf('OK Computer')).getByText('Needs you')).toBeTruthy()
    expect(within(stateOf('OK Computer')).getByText('Lidarr is paused: resume it')).toBeTruthy()
    // Declined: the reason on one truncated line, in full as a tooltip (and in the sheet).
    const line = within(stateOf('Heat')).getByText(reason)
    expect(line.className).toContain('truncate')
    expect(line.getAttribute('title')).toBe(reason)
    // Failed: the source's error as the admin's hint.
    expect(within(stateOf('Dune')).getByText('Failed: HTTP 400')).toBeTruthy()
    // One Starr knows the way out of: its own sentence.
    expect(
      within(stateOf('Some Artist')).getByText(/^Failed: Lidarr .* but not its artist/),
    ).toBeTruthy()
    expect(within(stateOf('Some Artist')).queryByText('raw error')).toBeNull()
    // Nothing more to say: the chip alone.
    expect(stateOf('Inception').childElementCount).toBe(1)
  })

  const NEEDS: [NonNullable<AdminRequestItem['needs']>, string][] = [
    ['answer', 'Waits for your answer'],
    ['add_edition', 'MusicBrainz lacks an edition: add one'],
    ['check_music_file', "A file in the music folder can't be read: look at it"],
    ['rename_file', 'File name taken: rename the other file'],
    ['check_folder', 'No finished folder: check your service and the sorter'],
    ['confirm_match', 'Waits for your answer'],
    ['check_server', 'Not recognised on your music server'],
    ['resume_sorter', 'The sorter is paused: resume it'],
    ['resume_writes', 'Writes are paused: resume them'],
    ['check_source', 'Stuck: check it at the source'],
    ['submit_again', 'Failed: submit it again'],
  ]
  it.each([
    ['take', 'Importing', 'The files are taken as they are.'],
    ['again', 'Searching', 'What came goes back.'],
    ['keep_old', 'Available', 'The old files stay. With them, the album counts as there.'],
  ] as const)('says what becomes of it while an answer can be undone: %s', async (...given) => {
    const [answered, chip, line] = given
    // Its journey and its station have it with the sorter.
    const at = {
      step: answered === 'take' ? 'importing' : 'arriving',
      status: 'current',
      reported: { status: 'sorting', at: '2026-11-01T12:00:00Z' },
    }
    const one = {
      decision: 'approved',
      state: 'in_progress',
      acquisitionId: 5,
      answered,
      journey: { wishlist: true, steps: [at] } as never,
      whereabouts: { station: 'sorting' },
    } as const
    serve([request(5, 'Tenet', { items: [item(50, one)] })])
    page()
    const open = await screen.findByRole('button', { name: 'Open Tenet' })
    const row = open.closest('tr')?.querySelector('[data-state-cell]')
    expect(row?.textContent).toBe(`${chip}${line}`)
    fireEvent.click(open)
    const sheet = within(await screen.findByRole('dialog'))
    expect(await sheet.findByText(line)).toBeTruthy()
    expect(sheet.queryByText(/tagged|sorted/)).toBeNull()
  })

  it.each(NEEDS)('says "Needs you" of what waits for the admin: %s', async (needs, line) => {
    // Its journey sounds as if all went well, in the row and once it is opened.
    const arriving = {
      library: 'Navidrome',
      steps: [{ step: 'arriving', status: 'current' }],
    } as never
    const one = { decision: 'approved', state: 'in_progress', acquisitionId: 5 } as const
    serve([request(5, 'Tenet', { items: [item(50, { ...one, journey: arriving, needs })] })])
    page()
    const open = await screen.findByRole('button', { name: 'Open Tenet' })
    const row = open.closest('tr')?.querySelector('[data-state-cell]')
    expect(row?.textContent).toBe(`Needs you${line}`)
    fireEvent.click(open)
    const sheet = within(await screen.findByRole('dialog'))
    expect(await sheet.findByText('Needs you')).toBeTruthy()
    // What its journey does not know is said there in the same words.
    const beside = NEEDS.map(([need]) => need).filter(
      (n) => !/^(resume_writes|submit_again)$/.test(n),
    )
    if (beside.includes(needs)) expect(sheet.getByText(line)).toBeTruthy()
  })

  it('says in a list of albums what one of them needs', async () => {
    const albums = (['check_server', null] as const).map((needs, i) =>
      item(50 + i, {
        decision: 'approved',
        state: 'submitted',
        needs,
        album: { id: `rg-${i}`, title: `Album ${i}` },
      }),
    )
    serve([request(5, 'Some Artist', { kind: 'artist', category: 'music', items: albums })])
    page('/admin/requests?open=5')
    const sheet = within(await screen.findByRole('dialog'))
    const entry = (name: string) =>
      sheet.getByRole('button', { name }).closest('li')?.textContent ?? ''
    await sheet.findByRole('button', { name: 'Album 0' })
    expect(entry('Album 0')).toContain('Needs youNot recognised on your music server')
    expect(entry('Album 1')).not.toContain('Needs you')
  })

  it('names a fault before an approval for the same title, whoever asked last', async () => {
    const over = { used: 1, limit: 1, days: 30 }
    serve([
      request(2, 'Dune', {
        titleId: 'dune',
        member: { id: 8, username: 'ben', displayName: 'Ben Okafor' },
        items: [item(20, { needs: 'approval', overQuota: over })],
      }),
      { ...FAILED, titleId: 'dune' },
    ])
    page()
    const open = await screen.findByRole('button', { name: 'Open Dune' })
    const row = open.closest('tr')?.querySelector('[data-state-cell]')
    expect(row?.textContent).toBe('Needs youFailed: HTTP 400')
  })

  describe('on a phone', () => {
    beforeEach(() =>
      vi.stubGlobal('matchMedia', (query: string) => ({
        matches: query === '(width < 48rem)',
        addEventListener: () => undefined,
        removeEventListener: () => undefined,
      })),
    )
    afterEach(() => vi.unstubAllGlobals())

    it('puts a title on a few lines without the names of the columns', async () => {
      const BEN = { id: 8, username: 'ben', displayName: 'Ben Okafor' }
      const album = { album: { id: 'rg', title: 'Night Bus' } }
      const music = { kind: 'artist', category: 'music', titleId: 'a' } as const
      serve([
        request(1, 'Some Artist', { ...music, items: [item(10, album)] }),
        request(2, 'Some Artist', { ...music, member: BEN, items: [item(20, album)] }),
      ])
      page()
      const open = await screen.findByRole('button', { name: 'Open Night Bus – Some Artist' })
      const row = open.closest('tr') as HTMLElement
      // Its cover has none: the first letter stands in.
      expect(row.textContent).toBe(
        'NNight BusSome Artist·Anna Keller+1Ben OkaforWaiting for approval',
      )
      expect(row.querySelector('[data-label]')).toBeNull()
      fireEvent.click(within(row).getByRole('checkbox'))
      expect(screen.getByRole('button', { name: 'Approve 2' })).toBeTruthy()
      expect(screen.queryByRole('dialog')).toBeNull()
      fireEvent.click(open)
      expect(await screen.findByRole('dialog')).toBeTruthy()
    })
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
          needs: 'check_source',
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
      items: [item(130, { decision: 'approved', state: 'failed', needs: 'submit_again' })],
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
    expect(within(stateOf('Ronin')).getByText('Needs you')).toBeTruthy()
    expect(
      within(stateOf('Ronin')).getByText('Stuck: No files found are eligible for import'),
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
        .getByRole('button', { name: new RegExp(`^Open ${title}( – |$)`) })
        .closest('[role="row"]')
        ?.querySelector('[data-state-cell]') as HTMLElement
    expect(within(stateOf('Dark')).getByText('Over quota: 1 of 1 in the last 30 days')).toBeTruthy()
    // A waiting request without the marker keeps the chip alone.
    expect(stateOf('Inception').childElementCount).toBe(1)
    // Only the item the quota holds says so in the detail.
    fireEvent.click(screen.getByRole('button', { name: /^Open Dark – / }))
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

it('translates what Starr wrote into a journey, never the reason an admin gave', async () => {
  onTestFinished(async () => {
    await i18n.changeLanguage('en')
  })
  await loadLanguage('de')
  await i18n.changeLanguage('de')
  const text = 'the source Lidarr was removed from Starr'
  const ended = (id: number, step: string, state: 'failed' | 'revoked') =>
    request(id, 'Some Artist', {
      state,
      items: [
        item(id * 10, {
          decision: state === 'failed' ? 'approved' : 'revoked',
          state,
          journey: {
            ...NO_JOURNEY,
            steps: [{ step, status: 'failed', detail: text }],
          } as AdminRequestItem['journey'],
        }),
      ],
    })
  serve([ended(1, 'searching', 'failed'), ended(2, 'revoked', 'revoked')])
  const failed = page('/admin/requests?open=1')
  expect(await screen.findByText('Lidarr wurde aus Starr entfernt.')).toBeTruthy()
  failed.unmount()
  page('/admin/requests?open=2')
  expect(await screen.findByText(`Grund: ${text}`)).toBeTruthy()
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

  it.each([390, 768, 1024])('says the source of a download once at %i px', async (width) => {
    setWidth(width)
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(ok(path === '/api/v1/admin/acquisitions' ? [acquisition(1, {})] : null)),
    )
    page('/admin/downloads')
    expect(await screen.findByText('1 entry')).toBeTruthy()
    const heads = screen.getAllByRole('columnheader').map((h) => h.textContent)
    expect(heads.includes('Source')).toBe(width !== 768)
    expect(screen.queryAllByText('Radarr · 1 request')).toHaveLength(width === 768 ? 1 : 0)
    expect(screen.queryAllByText('Radarr')).toHaveLength(width === 768 ? 0 : 1)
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

  it.each([
    ['the source Lidarr was removed from Starr', 'Lidarr wurde aus Starr entfernt.'],
    [
      'Lidarr does not show the album Night Bus as monitored after the write',
      'Lidarr überwacht den Titel nicht, obwohl Starr das eingeschaltet hat.',
    ],
  ])('says in the language of the admin why it failed: %s', async (lastError, text) => {
    onTestFinished(async () => {
      await i18n.changeLanguage('en')
    })
    await loadLanguage('de')
    await i18n.changeLanguage('de')
    const steps = [{ step: 'searching', status: 'failed', detail: lastError }]
    const list = [
      acquisition(9, {
        state: 'failed',
        category: 'music',
        errorCode: 'source_removed',
        lastError,
        journey: { ...NO_JOURNEY, steps } as Acquisition['journey'],
      }),
    ]
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(ok(path === '/api/v1/admin/acquisitions' ? list : null)),
    )
    page('/admin/downloads?open=9')
    // In the table, as the reason in the details, and in the journey.
    await waitFor(() => expect(screen.getAllByText(text)).toHaveLength(3))
    expect(screen.queryByText(lastError)).toBeNull()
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

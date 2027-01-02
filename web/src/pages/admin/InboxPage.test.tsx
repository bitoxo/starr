import type { QueryClient } from '@tanstack/react-query'
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { Link, Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { AlbumMatch } from '@/api/albumMatches'
import type { AdminAttention, AttentionItem } from '@/api/attention'
import type { AdminRequest } from '@/api/requests'
import {
  ALEX,
  JELLYFIN,
  MATRIX,
  NAVIDROME,
  SAM,
  WATCHED,
  jellyfin,
  matrixOf,
  navidrome,
} from '@/test/accountWrites'
import { ATTENTION_KEY } from '@/lib/attention'
import { docsLinks } from '@/test/docs'
import { expectFocusNotOnBody } from '@/test/focus'
import { nothingAt, NO_JOURNEY, fail, ok, renderWithProviders } from '@/test/render'
import { setWidth } from '@/test/width'

import InboxPage from './InboxPage'

const api = vi.hoisted(() => ({ POST: vi.fn(), GET: vi.fn(), PUT: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))
const toast = vi.hoisted(() =>
  Object.assign(vi.fn(), { error: vi.fn(), dismiss: vi.fn(), custom: vi.fn() }),
)
vi.mock('sonner', () => ({ toast }))
const undo = vi.hoisted(() => ({ showUndoToast: vi.fn() }))
vi.mock('@/lib/undo', () => undo)

function request(id: number, memberId: number, title: string, seasons: number[]): AdminRequest {
  return {
    id,
    member: { id: memberId, username: `member${memberId}`, displayName: `Member ${memberId}` },
    redacted: false,
    kind: seasons.length ? 'series' : 'movie',
    titleId: String(id),
    title,
    year: 2010,
    poster: null,
    category: seasons.length ? 'series' : 'movies',
    state: 'pending_approval',
    rejectReason: null,
    follow: false,
    hidden: false,
    canRevoke: true,
    createdAt: '2026-11-01T12:00:00Z',
    updatedAt: '2026-11-01T12:00:00Z',
    items: (seasons.length ? seasons : [null]).map((season, i) => ({
      id: id * 10 + i,
      season,
      decision: 'pending_approval',
      state: 'pending_approval',
      journey: NO_JOURNEY,
    })),
  }
}

function approval(r: AdminRequest): AttentionItem {
  return {
    id: `approval:${r.id}`,
    kind: 'approval',
    section: 'decide',
    since: r.createdAt,
    redacted: r.redacted,
    request: r,
  }
}

const HIDDEN: AdminRequest = {
  ...request(9, 3, '', []),
  redacted: true,
  category: 'adult',
  titleId: null,
  year: null,
  member: { id: 3, username: '', displayName: '' },
}

const HELD: AttentionItem = {
  id: 'held:4',
  kind: 'held',
  section: 'paused',
  since: '2026-11-04T10:00:00Z',
  redacted: false,
  writes: {
    serviceId: 4,
    serviceName: 'Lidarr',
    adapterType: 'lidarr',
    kind: 'source',
    pausedAt: '2026-11-04T10:00:00Z',
    pausedBy: 'root',
    automatic: false,
    adminsWithoutTotp: [],
    canResume: true,
    playlists: 0,
    held: {
      total: 2,
      preview: [
        { title: 'Mira Okafor', album: 'Sundial', redacted: false },
        { title: 'The Velvet Index', album: 'Neon Psalms', redacted: false },
      ],
      stopTotal: 0,
      stops: [],
    },
  },
}

const CONFLICT: AttentionItem = {
  id: 'conflict:2:8',
  kind: 'account_conflict',
  section: 'fix',
  redacted: false,
  conflict: {
    serviceId: 2,
    serviceName: 'Navidrome',
    memberId: 8,
    username: 'ben',
    kind: 'nameTaken',
    remoteId: 'r-ben',
    remoteName: 'ben',
  },
}

const FAILING: AttentionItem = {
  id: 'service:5',
  kind: 'service_failing',
  section: 'fix',
  since: '2026-11-04T10:00:00Z',
  redacted: false,
  service: { serviceId: 5, serviceName: 'Navidrome', error: 'transient', waiting: 0 },
}

const CHECKS: AttentionItem = {
  id: 'checks-overdue',
  kind: 'checks_overdue',
  section: 'fix',
  since: '2026-11-04T10:00:00Z',
  redacted: false,
}

const FAILING_DOWNLOAD: AttentionItem = {
  id: 'failed:3',
  kind: 'failed',
  section: 'fix',
  since: '2026-11-04T10:00:00Z',
  redacted: false,
  acquisition: {
    id: 3,
    title: 'Night Bus',
    category: 'music',
    serviceName: 'Lidarr',
    errorCode: 'rejected',
    lastError: 'no such folder',
    redacted: false,
    journey: NO_JOURNEY,
  } as unknown as AttentionItem['acquisition'],
}

const SETUP: AttentionItem = {
  id: 'setup',
  kind: 'setup',
  section: 'setup',
  redacted: false,
  setup: [
    { step: 'services', done: true },
    { step: 'categories', done: true },
    { step: 'two_step', done: false },
    { step: 'members', done: true },
  ],
}

function attention(items: AttentionItem[], rest: Partial<AdminAttention> = {}): AdminAttention {
  const counted = items.filter((i) => !i.settlesItself)
  const n = (s: AttentionItem['section']) => counted.filter((i) => i.section === s).length
  return {
    total: counted.length,
    sections: { decide: n('decide'), fix: n('fix'), paused: n('paused'), setup: n('setup') },
    items,
    soundAnalysisHint: false,
    wishlist: false,
    albumNotes: false,
    ...rest,
  }
}

const INCEPTION = request(1, 7, 'Inception', [])
const THRONES = request(2, 8, 'Game of Thrones', [1, 2])

/** The services of the paused items, with their writes as the server derives them. */
const SERVICES = [
  {
    id: 4,
    name: 'Lidarr',
    adapterType: 'lidarr',
    writes: {
      kind: 'source',
      state: 'paused',
      pausedAt: '2026-11-04T10:00:00Z',
      pausedBy: 'root',
      automatic: false,
      waiting: { count: 2, reason: 'held' },
    },
  },
  {
    id: 6,
    name: 'Jellyfin',
    adapterType: 'jellyfin',
    writes: {
      kind: 'accounts',
      state: 'paused',
      pausedAt: '2026-11-07T08:00:00Z',
      pausedBy: null,
      automatic: true,
    },
  },
]

/** Somebody brings albums, so Starr can suggest to look once more. */
const BRINGS = [{ id: 1, name: 'Service A', role: 'adapter', state: 'connected' }]

function serve(
  items: AttentionItem[],
  answers: Record<string, unknown> = {},
  rest?: Partial<AdminAttention>,
) {
  let current = attention(items, rest)
  api.GET.mockImplementation((path: string) => {
    if (path === '/api/v1/admin/attention') return Promise.resolve(ok(current))
    if (path in answers) return Promise.resolve(ok(answers[path]))
    if (path === '/api/v1/services') return Promise.resolve(ok(SERVICES))
    if (path === '/api/v1/accounts/matrix') return Promise.resolve(ok(matrixOf()))
    if (path === '/api/v1/admin/acquisition-services') return Promise.resolve(ok(BRINGS))
    return Promise.resolve(ok(nothingAt(path)))
  })
  return {
    set(next: AttentionItem[]) {
      current = attention(next)
    },
  }
}

const approvals = () => screen.getByRole('region', { name: /^Approve/ })

describe('Inbox', () => {
  beforeEach(() => {
    api.GET.mockReset()
    api.POST.mockReset()
    api.PUT.mockReset()
    toast.mockReset()
    undo.showUndoToast.mockReset()
  })

  it('groups by what an entry wants, with one count everywhere and nothing empty', async () => {
    serve([approval(INCEPTION), approval(THRONES), CONFLICT, HELD])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    expect(await screen.findByText('4 things need you')).toBeTruthy()
    const regions = screen.getAllByRole('region').map((r) => within(r).getAllByRole('heading')[0])
    expect(regions.map((h) => h?.textContent)).toEqual([
      'Approve22 items',
      'Stuck11 item',
      'Paused11 item',
    ])
    expect(within(approvals()).getByText('Inception')).toBeTruthy()
    expect(within(approvals()).getByText('S01, S02 · 2010')).toBeTruthy()
    // Rows are of equal rank.
    expect(document.querySelector('.bg-polaris')).toBeNull()
  })

  it('puts the album first, as the list of requests does, and the artist below', async () => {
    const pending = { decision: 'pending_approval', state: 'pending_approval' } as const
    const album = (id: number, title: string) => ({
      ...INCEPTION.items[0]!,
      ...pending,
      id,
      album: { id: `rg-${id}`, title } as never,
    })
    const music = (items: AdminRequest['items']): AdminRequest => ({
      ...INCEPTION,
      id: 7,
      category: 'music',
      title: 'Radiohead',
      year: null,
      items,
    })
    serve([
      approval(music([album(1, 'Kid A'), { ...album(2, 'Amnesiac'), decision: 'approved' }])),
      approval({ ...music([]), id: 8, title: 'No Album' }),
    ])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const title = await screen.findByText('Kid A')
    expect(title.className).toContain('font-semibold')
    expect(screen.getByText('Radiohead').className).not.toContain('font-semibold')
    expect(screen.getByRole('checkbox', { name: 'Select Radiohead – Kid A' })).toBeTruthy()
    expect(screen.getByRole('button', { name: 'Approve Radiohead – Kid A' })).toBeTruthy()
    expect(screen.getByText('No Album').className).toContain('font-semibold')
  })

  it('tells a fault that settles itself in a line that does not count', async () => {
    const quiet: AttentionItem = {
      id: 'own-service-failed:3',
      kind: 'own_service_failed',
      section: 'fix',
      redacted: false,
      ownService: 'First',
      ownServiceRole: 'adapter',
      count: 1,
      message: 'broken off',
      settlesItself: true,
    }
    serve([quiet])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    expect(await screen.findByText('Nothing needs you right now')).toBeTruthy()
    // Nothing is asked, but it is not that there is nothing.
    expect(screen.queryByText('All clear')).toBeNull()
    const line = screen.getByText('First has a problem with 1 album. It keeps trying by itself.')
    expect(screen.queryByRole('region', { name: /^Stuck/ })).toBeNull()
    expect(line.closest('details')?.open).toBe(false)
  })

  it('names a service that does not work, with the reason and the way to the services', async () => {
    const refused: AttentionItem = {
      ...FAILING,
      id: 'service:6',
      service: { serviceId: 6, serviceName: 'Emby', error: 'credentials_invalid', waiting: 0 },
    }
    const hidden: AttentionItem = {
      ...FAILING,
      id: 'service:7',
      redacted: true,
      service: undefined,
    }
    serve([FAILING, refused, hidden])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    expect(await screen.findByText('Navidrome is not reachable')).toBeTruthy()
    const fix = screen.getByRole('region', { name: /^Stuck/ })
    expect(within(fix).getByText(/could not reach the service/)).toBeTruthy()
    expect(within(fix).getByText('Emby needs attention')).toBeTruthy()
    expect(within(fix).getByText('The service rejected the credentials.')).toBeTruthy()
    expect(within(fix).getByText('Private category · service')).toBeTruthy()
    expect(within(fix).getByText(/name stays hidden/)).toBeTruthy()
    const links = within(fix).getAllByRole('link', { name: 'Open services' })
    expect(links.map((l) => l.getAttribute('href'))).toEqual(Array(3).fill('/admin/media/services'))
  })

  it('says how many requests a failing service keeps waiting', async () => {
    const service = (
      id: number,
      serviceName: string,
      waiting: number,
      error = 'transient',
    ): AttentionItem => ({
      ...FAILING,
      id: `service:${id}`,
      service: { serviceId: id, serviceName, error, waiting },
    })
    serve([
      service(5, 'Radarr', 2),
      service(6, 'Sonarr', 0),
      service(7, 'Lidarr', 1, 'credentials_invalid'),
    ])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    await screen.findByText('Radarr is not reachable')
    for (const arrow of screen.getAllByRole('button', { name: /^More about/ })) {
      fireEvent.click(arrow)
    }
    const row = screen.getByText('Radarr is not reachable').closest('li')!
    expect(
      within(row).getByText(/2 approved requests wait for it\. Starr keeps trying\.$/),
    ).toBeTruthy()
    // A refused key is not tried again.
    expect(screen.getByText(/1 approved request waits for it\.$/)).toBeTruthy()
    const other = screen.getByText('Sonarr is not reachable').closest('li')!
    expect(within(other).queryByText(/approved request/)).toBeNull()
  })

  it('names the settings each source needs, without claiming that requests were open', async () => {
    const closed = (
      category: 'podcasts' | 'movies' | 'music',
      sourceName: string,
    ): AttentionItem => ({
      id: `category:${category}`,
      kind: 'category_closed',
      section: 'fix',
      redacted: false,
      category: { category, sourceName },
    })
    serve([
      closed('podcasts', 'Audiobookshelf'),
      closed('movies', 'Radarr'),
      closed('music', 'Lidarr'),
    ])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    expect(await screen.findByText(/^Choose a library and a folder of Audiobookshelf/)).toBeTruthy()
    expect(screen.getByText(/^Choose a quality profile and a root folder of Radarr/)).toBeTruthy()
    expect(
      screen.getByText(/^Choose a quality profile, a metadata profile and a root folder of Lidarr/),
    ).toBeTruthy()
    expect(screen.getByText('Requests are closed for Movies')).toBeTruthy()
    expect(screen.queryByText(/stopped taking/)).toBeNull()
  })

  it('says once for all services that nobody checks them', async () => {
    serve([
      {
        id: 'checks-overdue',
        kind: 'checks_overdue',
        section: 'fix',
        since: '2026-11-04T10:00:00Z',
        redacted: false,
      },
      FAILING,
    ])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const title = await screen.findByText(/^Services have not been checked since Nov 4, 2026/)
    const row = title.closest('li')!
    expect(within(row).getByText(/worker is busy or not running/)).toBeTruthy()
    expect(within(row).getByRole('link', { name: 'Open services' }).getAttribute('href')).toBe(
      '/admin/media/services',
    )
    expect(screen.getByText('Navidrome is not reachable')).toBeTruthy()
  })

  it('collects the albums not found in one row that leads to them', async () => {
    const row: AttentionItem = {
      id: 'albums-not-found',
      kind: 'albums_not_found',
      section: 'fix',
      since: '2026-11-04T10:00:00Z',
      redacted: false,
      count: 5,
    }
    serve([row])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const title = await screen.findByText('5 albums not found for a week or longer')
    const link = within(title.closest('li')!).getByRole('link', { name: 'Show albums' })
    expect(link.getAttribute('href')).toBe('/admin/downloads?show=not_found')
  })

  it('says once what a service of the admin left undone, and where to look', async () => {
    const own = (
      kind: AttentionItem['kind'],
      ownService: string | undefined,
      count: number | undefined,
      message?: string,
    ): AttentionItem => ({
      id: `${kind}:${ownService}`,
      kind,
      section: 'fix',
      since: '2026-11-04T10:00:00Z',
      redacted: false,
      ownService,
      ownServiceRole: kind === 'own_service_paused' ? 'sorter' : ownService ? 'adapter' : undefined,
      count,
      message,
    })
    const albums = ['Night Bus', 'Night Harbour'].map((title, i) => ({
      acquisitionId: i + 1,
      requestId: i + 20,
      artist: 'The Placeholders',
      title,
    }))
    serve([
      { ...own('own_service_failed', 'First', 3, '<b>disk</b> full'), albums },
      own('own_service_failed', 'Second', undefined, 'login expired'),
      { ...own('albums_not_recognised', undefined, 2), albums },
      own('own_service_silent', 'Third', 1),
      { ...own('own_service_silent', 'Fourth', 2), since: null },
      { ...own('own_service_paused', 'Fifth', 2), section: 'paused' },
    ])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const failed = await screen.findByText('First has a problem with 3 albums')
    const row = (title: HTMLElement) => within(title.closest('li')!)
    expect(row(failed).getByText('It says: “<b>disk</b> full”')).toBeTruthy()
    const unknown = screen.getByText('2 albums not recognised on your music server')
    expect(row(unknown).getByText(/lack the MusicBrainz tags\.$/)).toBeTruthy()
    for (const title of [failed, unknown]) {
      // Which albums they are is under the arrow.
      expect(row(title).queryByRole('link', { name: /Night Harbour/ })).toBeNull()
      fireEvent.click(row(title).getByRole('button', { name: /^More about/ }))
      const link = row(title).getByRole('link', { name: 'The Placeholders – Night Harbour' })
      expect(link.getAttribute('href')).toBe('/admin/requests?open=21')
    }
    expect(row(failed).getByText('and 1 more')).toBeTruthy()
    expect(row(unknown).queryByText(/more$/)).toBeNull()
    const all = row(unknown).getByRole('link', { name: 'Show music requests' })
    expect(all.getAttribute('href')).toBe('/admin/requests?music=attention')
    const needs = screen.getByText('Second needs you')
    expect(row(needs).getByText('It says: “login expired”')).toBeTruthy()
    const silent = screen.getByText('Third no longer calls')
    expect(row(silent).getByText(/1 album is waiting\./)).toBeTruthy()
    const never = screen.getByText('Fourth has not called yet')
    expect(row(never).queryByText(/Its last call/)).toBeNull()
    // Only the sorter is told of when it is paused.
    const paused = screen.getByText('The sorter is paused')
    expect(row(paused).getByText(/2 albums are waiting\. .*until you resume it/)).toBeTruthy()
    for (const title of [failed, needs, silent, never]) {
      expect(row(title).getByRole('link', { name: 'Open services' }).getAttribute('href')).toBe(
        '/admin/media/services#own-services',
      )
    }
  })

  it('claims no albums for a service that only asks for the admin', async () => {
    const own: AttentionItem = {
      id: 'own-service-failed:1',
      kind: 'own_service_failed',
      section: 'fix',
      redacted: false,
      ownService: 'First',
      ownServiceRole: 'adapter',
    }
    serve([own, CHECKS])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const row = (await screen.findByText('First needs you')).closest('li')!
    expect(within(row).getByText(/gives no reason/)).toBeTruthy()
    expect(within(row).queryByText(/albums/)).toBeNull()
    // Its title says since when: nothing is left for an arrow.
    const checks = document.querySelector<HTMLElement>('[data-item="checks-overdue"]')!
    expect(within(checks).queryByRole('button', { name: /^More about/ })).toBeNull()
  })

  it('says what is stuck in a line or two, and the rest under the arrow', async () => {
    serve([FAILING_DOWNLOAD])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const place = within(await screen.findByRole('region', { name: /^Stuck/ }))
    expect(place.getByText(/^Lidarr could not take it\./)).toBeTruthy()
    for (const rest of ['no such folder', /^Since /, 'Starr']) {
      expect(place.queryByText(rest)).toBeNull()
    }
    expect(document.querySelector('[data-item="failed:3"] time')).toBeNull()
    fireEvent.click(place.getByRole('button', { name: /^More about/ }))
    expect(place.getByText(/no such folder/)).toBeTruthy()
    expect(place.getByText(/^Since /)).toBeTruthy()
  })

  it('calls the sorter by what it is and leads to its own place', async () => {
    const own = (kind: AttentionItem['kind'], over: Partial<AttentionItem>): AttentionItem => ({
      id: kind,
      kind,
      section: 'fix',
      since: '2026-11-04T10:00:00Z',
      redacted: false,
      ownService: 'My tagger',
      ownServiceRole: 'sorter',
      ...over,
    })
    serve([
      own('own_service_silent', { count: 2 }),
      own('own_service_paused', { count: 2, section: 'paused' }),
      own('own_service_failed', { message: 'disk full' }),
      own('own_service_silent', {
        id: 'other',
        count: 1,
        ownService: 'First',
        ownServiceRole: 'adapter',
      }),
      own('own_service_failed', { id: 'files', count: 2, code: 'no_files', message: 'raw words' }),
    ])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const row = (title: HTMLElement) => within(title.closest('li')!)
    const silent = await screen.findByText('The sorter no longer calls')
    expect(row(silent).getByText(/2 albums are waiting\. Check that its container/)).toBeTruthy()
    const paused = screen.getByText('The sorter is paused')
    const needs = screen.getByText('The sorter needs you')
    const files = screen.getByText('The sorter has a problem with 2 albums')
    expect(row(files).getByText(/use the same incoming folder/)).toBeTruthy()
    expect(screen.queryByText(/raw words|the service reports/)).toBeNull()
    for (const title of [silent, paused, needs, files]) {
      expect(row(title).getByRole('link', { name: 'Go to the sorter' }).getAttribute('href')).toBe(
        '/admin/media/services#sorter',
      )
    }
    expect(screen.queryByText(/My tagger/)).toBeNull()
    const other = screen.getByText('First no longer calls')
    expect(row(other).getByRole('link', { name: 'Open services' })).toBeTruthy()
  })

  it('tells below the rest, uncounted, what Starr decided', async () => {
    const link = { name: 'Show what Starr decided' }
    serve([], {}, { decidedThisWeek: { albums: 4, replaced: 1 } })
    const view = renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    expect((await screen.findByRole('link', link)).getAttribute('href')).toBe(
      '/admin/requests?decided=week',
    )
    expect(screen.getByText(/about 4 albums.*replaced the old files of 1/)).toBeTruthy()
    expect(screen.getByText('Nothing needs you right now')).toBeTruthy()
    view.unmount()
    serve([])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    await screen.findByText('Nothing needs you right now')
    expect(screen.queryByRole('link', link)).toBeNull()
  })

  it('asks whether an album MusicBrainz has is the one members miss', async () => {
    const row: AttentionItem = {
      id: 'album-note:3',
      kind: 'album_suggested',
      section: 'decide',
      since: '2026-12-01T10:00:00Z',
      redacted: false,
      albumNote: {
        id: 3,
        artistId: 'a1',
        artist: 'The Placeholders',
        title: 'Night Harbour',
        state: 'open',
        createdAt: '2026-12-01T10:00:00Z',
        members: [
          {
            member: { id: 7, username: 'mia', displayName: 'Mia' },
            state: 'waiting',
            since: '2026-12-01T10:00:00Z',
          },
        ],
        suggestions: [
          { id: 'rg-1', title: 'Night Harbor', artist: 'The Placeholders', foundBy: 'title' },
        ],
      },
    }
    serve([row])
    api.POST.mockResolvedValue(ok(undefined, 204))
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const title = await screen.findByText('The Placeholders – Night Harbour')
    const item = within(title.closest('li')!)
    expect(item.getByText(/1 member misses this album/)).toBeTruthy()
    fireEvent.click(item.getByRole('button', { name: 'Night Harbor is the album' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/album-notes/{id}/match', {
        params: { path: { id: 3 } },
        body: { album: 'rg-1' },
      }),
    )
  })

  describe('albums without a MusicBrainz ID', () => {
    const match = (id: number, over: Partial<AlbumMatch> = {}): AlbumMatch => ({
      id,
      state: 'suggested',
      orderId: id,
      ordered: {
        artist: 'The Placeholders',
        title: `Night Harbour ${id}`,
        secondaryTypes: [],
        year: 1997,
        tracks: 12,
        musicbrainzUrl: `https://musicbrainz.org/release-group/${id}`,
      },
      listed: {
        service: 'Navidrome',
        artist: 'The Placeholders',
        title: `Night Harbour ${id} (Deluxe)`,
        year: 2017,
        tracks: null,
      },
      differences: ['version', 'year', 'tracks'],
      since: '2026-12-01T10:00:00Z',
      ...over,
    })
    const item = (matches: AlbumMatch[]): AttentionItem => ({
      id: 'albums-matched',
      kind: 'albums_matched',
      section: 'decide',
      since: '2026-12-01T10:00:00Z',
      redacted: false,
      count: matches.length,
      albumMatches: matches,
    })
    const show = async (matches: AlbumMatch[], path = '/admin/inbox') => {
      serve([item(matches)])
      renderWithProviders(<InboxPage />, { path })
      await screen.findAllByText(/may be on your music server/)
    }

    it('shows both sides and what differs, and takes a yes', async () => {
      api.POST.mockResolvedValue(ok(undefined, 204))
      await show([match(1), match(2)])
      const first = within(screen.getByText('Night Harbour 1 (Deluxe)').closest('li')!)
      expect(first.getByText('Requested')).toBeTruthy()
      expect(first.getByText('On Navidrome')).toBeTruthy()
      expect(first.getByText('1997')).toBeTruthy()
      expect(first.getByText('2017')).toBeTruthy()
      expect(first.getByText('Tracks unknown')).toBeTruthy()
      expect(first.getByText('Different or unknown: version, year, number of tracks.')).toBeTruthy()
      fireEvent.click(
        first.getByRole('button', { name: 'Night Harbour 1 (Deluxe) is the requested album' }),
      )
      await waitFor(() =>
        expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/album-matches/{id}/confirm', {
          params: { path: { id: 1 } },
        }),
      )
    })

    it('takes a no, and that back', async () => {
      api.POST.mockResolvedValue(ok(undefined, 204))
      api.DELETE.mockResolvedValue(ok(undefined, 204))
      await show([match(1)])
      fireEvent.click(screen.getByRole('button', { name: /is another album/ }))
      await waitFor(() => expect(undo.showUndoToast).toHaveBeenCalled())
      const [shown] = undo.showUndoToast.mock.calls[0] as [{ onUndo: () => void }]
      shown.onUndo()
      await waitFor(() =>
        expect(api.DELETE).toHaveBeenCalledWith('/api/v1/admin/album-matches/{id}/refuse', {
          params: { path: { id: 1 } },
        }),
      )
    })

    it('asks about an album that is gone in other words', async () => {
      await show([match(1, { state: 'vanished', differences: [] })])
      expect(screen.getByText('Was on Navidrome')).toBeTruthy()
      expect(screen.getByText(/no longer finds this album/)).toBeTruthy()
      expect(screen.getByRole('button', { name: /is still there/ })).toBeTruthy()
      expect(screen.getByRole('button', { name: /is gone/ })).toBeTruthy()
    })

    it('says why it asks although everything agrees', async () => {
      await show([match(1, { differences: [] })])
      expect(screen.getByText(/Everything agrees, but/)).toBeTruthy()
    })

    it('shows a few, and all when asked', async () => {
      const many = [1, 2, 3, 4, 5].map((id) => match(id))
      await show(many)
      expect(screen.queryByText('Night Harbour 4 (Deluxe)')).toBeNull()
      fireEvent.click(screen.getByRole('button', { name: 'Show 2 more' }))
      const first = screen.getByText('Night Harbour 4 (Deluxe)').closest('li')
      expect(screen.getByText('Night Harbour 5 (Deluxe)')).toBeTruthy()
      expect(document.activeElement).toBe(first)
    })
  })

  it('says when a request waits because of the member’s quota', async () => {
    const over = request(7, 2, 'Dark', [1, 2])
    over.items = over.items.map((item, i) => ({
      ...item,
      overQuota: { used: 5 + i, limit: 5, days: 7 },
    }))
    serve([approval(over), approval(INCEPTION)])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    expect(await screen.findByText('Over quota: 5 of 5 in the last 7 days')).toBeTruthy()
    // Only the request the quota held says so.
    expect(within(approvals()).getAllByText(/Over quota/)).toHaveLength(1)
  })

  it('says all clear when nothing waits', async () => {
    serve([])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    expect(await screen.findByText('All clear')).toBeTruthy()
    expect(screen.getByText('Nothing needs you right now')).toBeTruthy()
  })

  it('approves in the row with the outcome and undo, and focus moves to the next row', async () => {
    const inbox = serve([approval(INCEPTION), approval(THRONES)])
    api.POST.mockResolvedValue(
      ok({ decided: [1], skipped: [], undoable: true, held: [{ requestId: 1, source: 'Radarr' }] }),
    )
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const button = await screen.findByRole('button', { name: 'Approve Inception' })
    button.focus()
    inbox.set([approval(THRONES)])
    fireEvent.click(button)
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/approvals/approve', {
        body: { requests: [{ id: 1, memberId: 7 }] },
      }),
    )
    await waitFor(() => expect(screen.getByText('1 thing needs you')).toBeTruthy())
    expect(button.closest('[inert]')).not.toBeNull()
    await waitFor(() => expect(screen.queryByText('Inception')).toBeNull())
    const [shown] = undo.showUndoToast.mock.calls[0] as [{ message: string; onUndo: () => void }]
    expect(shown.message).toBe('Approved: Inception – held until Radarr resumes')
    expectFocusNotOnBody()
    expect(document.activeElement?.closest('[data-item="approval:2"]')).not.toBeNull()

    api.POST.mockResolvedValue(ok({ decided: [1], skipped: [], undoable: false, held: [] }))
    await act(async () => shown.onUndo())
    expect(api.POST).toHaveBeenLastCalledWith('/api/v1/admin/approvals/undo', {
      body: { requests: [{ id: 1, memberId: 7 }] },
    })
  })

  it('undoes an approval whose row is still leaving', async () => {
    const inbox = serve([approval(INCEPTION), approval(THRONES)])
    api.POST.mockResolvedValue(ok({ decided: [1], skipped: [], undoable: true, held: [] }))
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const button = await screen.findByRole('button', { name: 'Approve Inception' })
    const row = button.closest('li') as HTMLElement
    inbox.set([approval(THRONES)])
    fireEvent.click(button)
    await waitFor(() => expect(row.hasAttribute('inert')).toBe(true))
    const [shown] = undo.showUndoToast.mock.calls[0] as [{ onUndo: () => void }]
    inbox.set([approval(INCEPTION), approval(THRONES)])
    await act(async () => shown.onUndo())
    await waitFor(() => expect(row.hasAttribute('inert')).toBe(false))
    expect(row.isConnected).toBe(true)
    expect(screen.getByRole('button', { name: 'Approve Inception' })).toBeTruthy()
  })

  it('gives a section its place back when its only item returns on the way', async () => {
    const inbox = serve([approval(INCEPTION)])
    api.POST.mockResolvedValue(ok({ decided: [1], skipped: [], undoable: true, held: [] }))
    inbox.set([approval(INCEPTION), CONFLICT])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const button = await screen.findByRole('button', { name: 'Approve Inception' })
    const section = button.closest('section') as HTMLElement
    inbox.set([CONFLICT])
    fireEvent.click(button)
    await waitFor(() => expect(section.hasAttribute('inert')).toBe(true))
    const [shown] = undo.showUndoToast.mock.calls[0] as [{ onUndo: () => void }]
    inbox.set([approval(INCEPTION), CONFLICT])
    await act(async () => shown.onUndo())
    await waitFor(() => expect(section.hasAttribute('inert')).toBe(false))
    expect(approvals()).toBe(section)
  })

  it('offers no undo once the approval went to the source', async () => {
    serve([approval(INCEPTION)])
    api.POST.mockResolvedValue(ok({ decided: [1], skipped: [], undoable: false, held: [] }))
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    fireEvent.click(await screen.findByRole('button', { name: 'Approve Inception' }))
    await waitFor(() =>
      expect(toast).toHaveBeenCalledWith('Approved: Inception', { id: undefined }),
    )
    expect(undo.showUndoToast).not.toHaveBeenCalled()
  })

  it('declines with a required reason in the row, without undo', async () => {
    serve([approval(INCEPTION)])
    api.POST.mockResolvedValue(ok({ decided: [1], skipped: [], undoable: false, held: [] }))
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    fireEvent.click(await screen.findByRole('button', { name: 'Decline Inception' }))
    const field = screen.getByRole('textbox', { name: /Reason/ })
    expect(screen.getByText('(required)')).toBeTruthy()
    expect(document.activeElement).toBe(field)
    fireEvent.click(screen.getByRole('button', { name: 'Decline request' }))
    expect(screen.getByText('Add a reason. The member reads it.')).toBeTruthy()
    expect(field.getAttribute('aria-invalid')).toBe('true')
    expect(api.POST).not.toHaveBeenCalled()
    fireEvent.change(field, { target: { value: 'Not on this server' } })
    fireEvent.click(screen.getByRole('button', { name: 'Decline request' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/approvals/reject', {
        body: { requests: [{ id: 1, memberId: 7 }], reason: 'Not on this server' },
      }),
    )
    await waitFor(() => expect(toast).toHaveBeenCalledWith('Declined: Inception'))
    expect(undo.showUndoToast).not.toHaveBeenCalled()
  })

  it('Esc closes the decline step and gives focus back', async () => {
    serve([approval(INCEPTION)])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    fireEvent.click(await screen.findByRole('button', { name: 'Decline Inception' }))
    fireEvent.keyDown(screen.getByRole('textbox', { name: /Reason/ }), { key: 'Escape' })
    expect(screen.queryByRole('textbox', { name: /Reason/ })).toBeNull()
    // The row's Decline button is new: focus must land on it, not on <body>.
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole('button', { name: 'Decline Inception' }),
      ),
    )
    // Cancel does the same.
    fireEvent.click(screen.getByRole('button', { name: 'Decline Inception' }))
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole('button', { name: 'Decline Inception' }),
      ),
    )
  })

  it('shows a failed approve at its row and keeps the other rows usable', async () => {
    serve([approval(INCEPTION), approval(THRONES)])
    api.POST.mockResolvedValue({
      data: undefined,
      error: { code: 'requests.category_not_ready' },
      response: new Response(null, { status: 409 }),
    })
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    fireEvent.click(await screen.findByRole('button', { name: 'Approve Inception' }))
    const row = (await screen.findByRole('alert')).closest('[data-item]')
    expect(row?.getAttribute('data-item')).toBe('approval:1')
    expect(
      (
        screen.getByRole('button', {
          name: 'Approve Game of Thrones S01, S02',
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false)
  })

  it('keeps private rows neutral and unlocks in place with "Show to decide"', async () => {
    serve([approval(INCEPTION), approval({ ...HIDDEN, title: 'Private category · request #9' })])
    api.PUT.mockResolvedValue(ok({ unlocked: true, unlockedUntil: '2026-11-07T21:14:00Z' }))
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const row = (await screen.findByText('Private category · request #9')).closest(
      'li',
    ) as HTMLElement
    expect(within(row).getByText('Details stay hidden until you show them.')).toBeTruthy()
    // Never decided blind: no Approve, Decline or checkbox on the neutral row.
    expect(within(row).queryByRole('button', { name: /Approve|Decline/ })).toBeNull()
    expect(within(row).queryByRole('checkbox')).toBeNull()
    fireEvent.click(
      within(row).getByRole('button', { name: 'Show the details of private request #9' }),
    )
    const group = within(row).getByRole('group', { name: 'Show private details' })
    fireEvent.click(within(group).getByRole('button', { name: 'Show' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/auth/private', { body: { unlocked: true } }),
    )
  })

  it('focuses the row’s Approve once it names the title, even if that comes first', async () => {
    const shown: AdminRequest = { ...request(9, 3, 'Scene 06', []), category: 'adult' }
    const inbox = serve([approval({ ...HIDDEN, title: 'Private category · request #9' })])
    // The refetch after unlocking answers before the mutation's own callbacks run.
    api.PUT.mockImplementation(() => {
      inbox.set([approval(shown)])
      return Promise.resolve(ok({ unlocked: true, unlockedUntil: '2026-11-07T21:14:00Z' }))
    })
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    fireEvent.click(
      await screen.findByRole('button', { name: 'Show the details of private request #9' }),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Show' }))
    const approve = await screen.findByRole('button', { name: /Approve Scene 06/ })
    await waitFor(() => expect(document.activeElement).toBe(approve))
  })

  it('opens an entry that is linked to, and only what has more to say has an arrow', async () => {
    serve([approval(INCEPTION), approval(THRONES), HELD])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A2' })
    const arrow = await screen.findByRole('button', { name: 'More about Game of Thrones' })
    await waitFor(() => expect(document.activeElement).toBe(arrow))
    expect(arrow.getAttribute('aria-expanded')).toBe('true')
    const other = screen.getByRole('button', { name: 'More about Inception' })
    expect(other.getAttribute('aria-expanded')).toBe('false')
    expect(screen.queryByRole('button', { name: /More about Lidarr/ })).toBeNull()
    fireEvent.click(arrow)
    expect(arrow.getAttribute('aria-expanded')).toBe('false')
    // Still the same list around it.
    expect(screen.getByRole('button', { name: 'Approve Inception' })).toBeTruthy()
  })

  it('follows a link once more, and one to another entry', async () => {
    serve([approval(INCEPTION), approval(THRONES)])
    renderWithProviders(
      <>
        <Link to="/admin/inbox?open=approval%3A1">Bell one</Link>
        <Link to="/admin/inbox?open=approval%3A2">Bell two</Link>
        <InboxPage />
      </>,
      { path: '/admin/inbox?open=approval%3A1' },
    )
    const arrow = (title: string) => screen.findByRole('button', { name: `More about ${title}` })
    await waitFor(async () => expect(document.activeElement).toBe(await arrow('Inception')))
    fireEvent.click(screen.getByText('Bell two'))
    await waitFor(async () => expect(document.activeElement).toBe(await arrow('Game of Thrones')))
    fireEvent.click(screen.getByText('Bell one'))
    await waitFor(async () => expect(document.activeElement).toBe(await arrow('Inception')))
  })

  it('opens the entry of a link once it is in the list', async () => {
    const inbox = serve([approval(THRONES)])
    const { client } = renderWithProviders(<InboxPage />, {
      path: '/admin/inbox?open=approval%3A1',
    })
    expect(await screen.findByText('Game of Thrones')).toBeTruthy()
    inbox.set([approval(THRONES), approval(INCEPTION)])
    await act(async () => client.invalidateQueries({ queryKey: ATTENTION_KEY }))
    const arrow = await screen.findByRole('button', { name: 'More about Inception' })
    await waitFor(() => expect(arrow.getAttribute('aria-expanded')).toBe('true'))
    await waitFor(() => expect(document.activeElement).toBe(arrow))
  })

  it('leaves the focus to an admin who writes when a linked entry comes late', async () => {
    const inbox = serve([approval(THRONES)])
    const { client } = renderWithProviders(<InboxPage />, {
      path: '/admin/inbox?open=approval%3A1',
    })
    fireEvent.click(await screen.findByRole('button', { name: /^Decline Game of Thrones/ }))
    const reason = screen.getByRole('textbox', { name: /Reason/ })
    reason.focus()
    inbox.set([approval(THRONES), approval(INCEPTION)])
    await act(async () => client.invalidateQueries({ queryKey: ATTENTION_KEY }))
    const arrow = await screen.findByRole('button', { name: 'More about Inception' })
    await waitFor(() => expect(arrow.getAttribute('aria-expanded')).toBe('true'))
    expect(document.activeElement).toBe(reason)
  })

  it('unticks a request that grew after it was ticked', async () => {
    const inbox = serve([approval(INCEPTION), approval(THRONES)])
    const { client } = renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const box = () => screen.getByRole('checkbox', { name: /Game of Thrones/ })
    await screen.findByText('Inception')
    fireEvent.click(box())
    expect(box().getAttribute('data-state')).toBe('checked')
    inbox.set([approval(INCEPTION), approval(request(2, 8, 'Game of Thrones', [1, 2, 3]))])
    await act(async () => client.invalidateQueries({ queryKey: ATTENTION_KEY }))
    await waitFor(() => expect(box().getAttribute('data-state')).toBe('unchecked'))
  })

  describe('approving all', () => {
    const decided = (...ids: number[]) =>
      ok({ decided: ids, skipped: [], undoable: false, held: [] })

    it('takes every request the admin can see', async () => {
      const inbox = serve([approval(INCEPTION), approval(THRONES)])
      api.POST.mockImplementation(() => {
        inbox.set([])
        return Promise.resolve(decided(1, 2))
      })
      renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
      fireEvent.click(await screen.findByRole('button', { name: 'Approve all 2' }))
      await waitFor(() =>
        expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/approvals/approve', {
          body: {
            requests: [
              { id: 1, memberId: 7 },
              { id: 2, memberId: 8 },
            ],
          },
        }),
      )
      await waitFor(() => expect(screen.getByText('All clear')).toBeTruthy())
      expectFocusNotOnBody()
    })

    it('takes no more at once than the server does', async () => {
      const many = Array.from({ length: 201 }, (_, i) => approval(request(i + 1, 7, `T${i}`, [])))
      serve(many)
      api.POST.mockResolvedValue(decided())
      renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
      fireEvent.click(await screen.findByRole('button', { name: 'Approve 200' }))
      await waitFor(() => expect(api.POST).toHaveBeenCalled())
      expect(api.POST.mock.calls[0]?.[1].body.requests).toHaveLength(200)
    }, 30_000)

    it('leaves out what came in since, what grew since, and what is hidden', async () => {
      const arrival = request(3, 7, 'Arrival', [])
      const inbox = serve([
        approval(INCEPTION),
        approval(THRONES),
        approval(arrival),
        approval({ ...HIDDEN, title: 'Private category · request #9' }),
      ])
      api.POST.mockResolvedValue(decided(1, 2))
      const { client } = renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
      await screen.findByRole('button', { name: 'Approve 3' })
      const grown = request(3, 7, 'Arrival', [1, 2])
      inbox.set([
        approval(INCEPTION),
        approval(THRONES),
        approval(grown),
        approval(request(4, 8, 'Late', [])),
      ])
      await act(async () => client.invalidateQueries({ queryKey: ATTENTION_KEY }))
      expect(await screen.findByText('Late')).toBeTruthy()
      expect(screen.getAllByText('New')).toHaveLength(2)
      fireEvent.click(screen.getByRole('button', { name: 'Approve 2' }))
      await waitFor(() => expect(api.POST).toHaveBeenCalled())
      expect(api.POST.mock.calls[0]?.[1].body.requests.map((r: { id: number }) => r.id)).toEqual([
        1, 2,
      ])
    })
  })

  describe('when answers cross', () => {
    const ARRIVAL = request(3, 7, 'Arrival', [])
    const decided = (id: number) => ok({ decided: [id], skipped: [], undoable: false, held: [] })

    /** As in the app, the lists are read again before an answer's feedback; `after` comes last. */
    function readsFirst({ client }: { client: QueryClient }, after: Promise<void>) {
      client.getMutationCache().config.onSettled = async () => {
        await client.invalidateQueries({ queryKey: ATTENTION_KEY })
        await after
      }
    }

    function later<T>() {
      let resolve: (value: T) => void = () => {}
      const promise = new Promise<T>((done) => {
        resolve = done
      })
      return { promise, resolve }
    }

    beforeEach(() => {
      setWidth(1440)
      toast.error.mockReset()
    })

    it('tells that a whole section was declined, even if the new list comes first', async () => {
      const inbox = serve([approval(INCEPTION), approval(THRONES), CONFLICT])
      api.POST.mockImplementation(() => {
        inbox.set([CONFLICT])
        return Promise.resolve(ok({ decided: [1, 2], skipped: [], undoable: false, held: [] }))
      })
      const after = later<void>()
      readsFirst(renderWithProviders(<InboxPage />, { path: '/admin/inbox' }), after.promise)
      fireEvent.click(await screen.findByRole('checkbox', { name: /Inception/ }))
      fireEvent.click(screen.getByRole('checkbox', { name: /Game of Thrones/ }))
      fireEvent.click(screen.getByRole('button', { name: /^Decline selected/ }))
      fireEvent.change(screen.getByRole('textbox', { name: /Reason/ }), {
        target: { value: 'Not on this server' },
      })
      fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: /^Decline/ }))
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
      await act(async () => after.resolve())
      await waitFor(() => expect(toast).toHaveBeenCalledTimes(1))
      expectFocusNotOnBody()
    })

    it('says in a toast what failed because it was settled elsewhere, and moves on', async () => {
      const inbox = serve([approval(INCEPTION), approval(THRONES)])
      api.POST.mockImplementation(() => {
        inbox.set([approval(THRONES)])
        return Promise.resolve(fail('requests.category_not_ready', 409))
      })
      readsFirst(renderWithProviders(<InboxPage />, { path: '/admin/inbox' }), Promise.resolve())
      const approve = await screen.findByRole('button', { name: 'Approve Inception' })
      approve.focus()
      fireEvent.click(approve)
      await waitFor(() => expect(toast.error).toHaveBeenCalledTimes(1))
      expect(toast.error.mock.calls[0]?.[0]).toBe('Inception')
      await waitFor(() => expect(document.querySelector('[data-item="approval:1"]')).toBeNull())
      expectFocusNotOnBody()
    })

    it('leaves the focus and the words where the admin writes', async () => {
      const answer = later<unknown>()
      api.POST.mockReturnValue(answer.promise)
      const inbox = serve([approval(INCEPTION), approval(THRONES), approval(ARRIVAL)])
      renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A3' })
      fireEvent.click(await screen.findByRole('button', { name: 'Approve Inception' }))
      fireEvent.click(screen.getByRole('button', { name: 'Decline Arrival' }))
      const reason = screen.getByRole('textbox', { name: /Reason/ })
      fireEvent.change(reason, { target: { value: 'Not on this' } })
      inbox.set([approval(THRONES), approval(ARRIVAL)])
      await act(async () => answer.resolve(decided(1)))
      await waitFor(() => expect(toast).toHaveBeenCalledTimes(1))
      await waitFor(() => expect(document.querySelector('[data-item="approval:1"]')).toBeNull())
      expect(document.activeElement).toBe(reason)
      expect((reason as HTMLInputElement).value).toBe('Not on this')
    })

    it('moves on to what came in meanwhile when nothing else is left', async () => {
      const inbox = serve([approval(INCEPTION)])
      api.POST.mockImplementation(() => {
        inbox.set([approval(THRONES)])
        return Promise.resolve(decided(1))
      })
      readsFirst(renderWithProviders(<InboxPage />, { path: '/admin/inbox' }), Promise.resolve())
      const approve = await screen.findByRole('button', { name: 'Approve Inception' })
      approve.focus()
      fireEvent.click(approve)
      await waitFor(() =>
        expect(document.activeElement?.closest('[data-item="approval:2"]')).toBeTruthy(),
      )
    })

    it('keeps the decline dialog until the server has answered', async () => {
      const answer = later<unknown>()
      api.POST.mockReturnValue(answer.promise)
      serve([approval(INCEPTION), approval(THRONES)])
      renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
      fireEvent.click(await screen.findByRole('checkbox', { name: /Inception/ }))
      fireEvent.click(screen.getByRole('button', { name: /^Decline selected/ }))
      const dialog = screen.getByRole('dialog')
      fireEvent.change(within(dialog).getByRole('textbox'), { target: { value: 'No' } })
      fireEvent.click(within(dialog).getByRole('button', { name: /^Decline/ }))
      await waitFor(() => expect(api.POST).toHaveBeenCalled())
      fireEvent.keyDown(dialog, { key: 'Escape' })
      expect(screen.getByRole('dialog')).toBe(dialog)
      await act(async () => answer.resolve(decided(1)))
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    })

    it('says that a link did not run when its password question comes too late', async () => {
      const answer = later<unknown>()
      api.PUT.mockReturnValue(answer.promise)
      serve([CONFLICT])
      renderWithProviders(
        <>
          <Link to="/admin/requests">Away</Link>
          <Routes>
            <Route path="/admin/inbox" element={<InboxPage />} />
            <Route path="*" element={<p>Elsewhere</p>} />
          </Routes>
        </>,
        { path: '/admin/inbox' },
      )
      fireEvent.click(await screen.findByRole('button', { name: /: decide$/ }))
      fireEvent.click(screen.getByRole('button', { name: 'Apply' }))
      fireEvent.click(screen.getByRole('link', { name: 'Away' }))
      await act(async () => answer.resolve(fail('auth.elevation_required', 403)))
      await waitFor(() => expect(toast.error).toHaveBeenCalledTimes(1))
      expect(toast.error.mock.calls[0]?.[0]).toBe('Navidrome account for ben')
    })

    it.each([
      [
        'the button for all',
        (): HTMLElement => screen.getByRole('button', { name: 'Approve all 2' }),
      ],
      ['a tick', (): HTMLElement => screen.getByRole('checkbox', { name: /Game of Thrones/ })],
    ])('keeps the focus when %s goes with the last but one', async (_name, on) => {
      const answer = later<unknown>()
      api.POST.mockReturnValue(answer.promise)
      const inbox = serve([approval(INCEPTION), approval(THRONES)])
      renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
      fireEvent.click(await screen.findByRole('button', { name: 'Approve Inception' }))
      on().focus()
      inbox.set([approval(THRONES)])
      await act(async () => answer.resolve(decided(1)))
      await waitFor(() =>
        expect(document.activeElement?.closest('[data-item="approval:2"]')).toBeTruthy(),
      )
    })

    it('leaves the focus in the selection bar when a row is done', async () => {
      const answer = later<unknown>()
      api.POST.mockReturnValue(answer.promise)
      const inbox = serve([approval(INCEPTION), approval(THRONES), approval(ARRIVAL)])
      renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
      fireEvent.click(await screen.findByRole('checkbox', { name: /Arrival/ }))
      fireEvent.click(screen.getByRole('button', { name: 'Approve Inception' }))
      const decline = screen.getByRole('button', { name: /^Decline selected/ })
      decline.focus()
      inbox.set([approval(THRONES), approval(ARRIVAL)])
      await act(async () => answer.resolve(decided(1)))
      await waitFor(() => expect(document.querySelector('[data-item="approval:1"]')).toBeNull())
      expect(document.activeElement).toBe(decline)
    })

    it('passes over what was answered meanwhile', async () => {
      const answers = [later<unknown>(), later<unknown>()] as const
      api.POST.mockReturnValueOnce(answers[0].promise).mockReturnValueOnce(answers[1].promise)
      const inbox = serve([approval(INCEPTION), approval(THRONES), approval(ARRIVAL)])
      renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
      fireEvent.click(await screen.findByRole('button', { name: /^Approve Game of Thrones/ }))
      const approve = screen.getByRole('button', { name: 'Approve Inception' })
      approve.focus()
      fireEvent.click(approve)
      inbox.set([approval(ARRIVAL)])
      await act(async () => answers[0].resolve(decided(2)))
      await act(async () => answers[1].resolve(decided(1)))
      await waitFor(() =>
        expect(document.activeElement?.closest('[data-item="approval:3"]')).toBeTruthy(),
      )
    })

    it('does not come back to the Inbox once the admin has left it', async () => {
      const answer = later<unknown>()
      api.POST.mockReturnValue(answer.promise)
      serve([approval(INCEPTION), approval(THRONES)])
      renderWithProviders(
        <>
          <Link to="/admin/requests">Away</Link>
          <Routes>
            <Route path="/admin/inbox" element={<InboxPage />} />
            <Route path="*" element={<p>Elsewhere</p>} />
          </Routes>
        </>,
        { path: '/admin/inbox?open=approval%3A1' },
      )
      fireEvent.click(await screen.findByRole('button', { name: 'Approve Inception' }))
      fireEvent.click(screen.getByRole('link', { name: 'Away' }))
      await act(async () => answer.resolve(decided(1)))
      await waitFor(() =>
        expect(toast).toHaveBeenCalledWith('Approved: Inception', { id: undefined }),
      )
      expect(screen.getByText('Elsewhere')).toBeTruthy()
    })

    it('tells the outcome and moves on, even if the new list comes first', async () => {
      const inbox = serve([approval(INCEPTION), approval(THRONES)])
      api.POST.mockImplementation(() => {
        inbox.set([approval(THRONES)])
        return Promise.resolve(decided(1))
      })
      const after = later<void>()
      readsFirst(renderWithProviders(<InboxPage />, { path: '/admin/inbox' }), after.promise)
      const approve = await screen.findByRole('button', { name: 'Approve Inception' })
      approve.focus()
      fireEvent.click(approve)
      // The row is gone, and the answer still has not been told.
      await waitFor(() => expect(document.querySelector('[data-item="approval:1"]')).toBeNull())
      expect(toast).not.toHaveBeenCalled()
      await act(async () => after.resolve())
      await waitFor(() =>
        expect(toast).toHaveBeenCalledWith('Approved: Inception', { id: undefined }),
      )
      expect(document.activeElement?.closest('[data-item="approval:2"]')).toBeTruthy()
    })

    it('puts the focus on no action of another entry when one goes by itself', async () => {
      const inbox = serve([approval(INCEPTION), approval(THRONES)])
      const { client } = renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
      const approve = await screen.findByRole('button', { name: 'Approve Inception' })
      approve.focus()
      inbox.set([approval(THRONES)])
      await act(() => client.invalidateQueries({ queryKey: ATTENTION_KEY }))
      await waitFor(() => expect(document.querySelector('[data-item="approval:1"]')).toBeNull())
      await waitFor(() =>
        expect(document.activeElement).toBe(document.querySelector('[data-item="approval:2"]')),
      )
    })
  })

  it('says what helps with a request that failed', async () => {
    const failed = (patch: object): AttentionItem => ({
      id: 'failed:3',
      kind: 'failed',
      section: 'fix',
      redacted: false,
      acquisition: {
        id: 3,
        title: 'Some Artist',
        category: 'music',
        serviceName: 'Lidarr',
        errorCode: 'rejected',
        redacted: false,
        journey: NO_JOURNEY,
        ...patch,
      } as unknown as AttentionItem['acquisition'],
    })
    const cases: [object, RegExp][] = [
      [
        {},
        /^Lidarr could not take it\. The arrow shows why\. Fix it in Lidarr, then submit it again\.$/,
      ],
      [
        { errorCode: 'artist_not_monitored' },
        /Lidarr monitors the album, but not its artist.*Turn on monitoring of the artist in Lidarr, then submit it again\./,
      ],
      // Nothing is left to fix there.
      [
        { serviceName: null, errorCode: 'source_removed' },
        /^Its source was removed\. Submit it again: it then goes to the category's current source\./,
      ],
    ]
    for (const [patch, text] of cases) {
      serve([failed(patch)])
      const list = renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=failed%3A3' })
      expect((await screen.findAllByText(text)).length).toBeGreaterThan(0)
      list.unmount()
    }
  })

  it.each([
    [{ to: 'wishlist', albums: 1 }, /through Starr: move the open albums/, /Turn on monitoring/],
    // On its way already: nothing to turn on at Lidarr any more.
    [
      { to: 'wishlist', albums: 0, moving: 1 },
      /through Starr: move the open albums/,
      /Turn on monitoring/,
    ],
    [{ to: 'wishlist', albums: 0 }, /Turn on monitoring/, /move the open albums/],
    // Back at Lidarr: what is still with Starr is no way out for this one.
    [{ to: 'service', albums: 1 }, /Turn on monitoring/, /move the open albums/],
  ])('advises moving an album Lidarr will not search for: %o', async (offer, says, not) => {
    serve([
      {
        id: 'failed:3',
        kind: 'failed',
        section: 'fix',
        redacted: false,
        acquisition: {
          id: 3,
          title: 'Some Artist',
          category: 'music',
          serviceName: 'Lidarr',
          errorCode: 'artist_not_monitored',
          redacted: false,
          journey: NO_JOURNEY,
        } as unknown as AttentionItem['acquisition'],
      },
    ])
    const others = api.GET.getMockImplementation() as (...a: unknown[]) => Promise<unknown>
    api.GET.mockImplementation((path: string, init: unknown) =>
      path === '/api/v1/categories/{category}/source/move'
        ? Promise.resolve(ok({ staying: 0, moving: 0, ready: true, notMoved: [], ...offer }))
        : others(path, init),
    )
    renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=failed%3A3' })
    await waitFor(() =>
      expect(api.GET).toHaveBeenCalledWith(
        '/api/v1/categories/{category}/source/move',
        expect.anything(),
      ),
    )
    expect((await screen.findAllByText(says)).length).toBeGreaterThan(0)
    expect(screen.queryByText(not)).toBeNull()
  })

  it('leads from an item to the page that helps, in its details only', async () => {
    const failed = (journey: object, errorCode = 'rejected'): AttentionItem => ({
      id: 'failed:3',
      kind: 'failed',
      section: 'fix',
      redacted: false,
      acquisition: {
        id: 3,
        title: 'Dune',
        category: 'movies',
        serviceName: 'Radarr',
        errorCode,
        redacted: false,
        journey,
      } as unknown as AttentionItem['acquisition'],
    })
    const closed: AttentionItem = {
      id: 'closed',
      kind: 'category_closed',
      section: 'fix',
      redacted: false,
      category: { category: 'movies', sourceName: 'Radarr' },
    }
    const held: AttentionItem = {
      id: 'plan',
      kind: 'account_plan_held',
      section: 'decide',
      redacted: false,
      plan: {
        serviceId: 2,
        serviceName: 'Jellyfin',
        reason: 'overCap',
        destructive: 6,
        cap: 5,
        recent: 0,
      } as unknown as AttentionItem['plan'],
    }
    const old = { serviceId: 5, serviceName: 'Navidrome', error: 'version_unsupported', waiting: 0 }
    const cases: [AttentionItem, string[]][] = [
      [FAILING, ['/troubleshooting/#connecting-services']],
      [{ ...FAILING, service: old }, ['/services/#older-versions']],
      [failed(NO_JOURNEY), ['/troubleshooting/#approved-but-nothing-arrives']],
      [failed(NO_JOURNEY, 'version_unsupported'), ['/services/#older-versions']],
      // That page is about sources that download.
      [failed({ ...NO_JOURNEY, wishlist: true }), []],
      [closed, ['/categories/#requests-stay-closed']],
      [held, ['/accounts/#when-starr-waits-for-your-approval']],
      [SETUP, ['/quick-start/']],
      [HELD, []],
    ]
    for (const [item, pages] of cases) {
      serve([item])
      const closed = renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
      await screen.findByText('1 thing needs you')
      expect(docsLinks()).toEqual(item === SETUP ? pages : [])
      closed.unmount()
      const opened = renderWithProviders(<InboxPage />, {
        path: `/admin/inbox?open=${encodeURIComponent(item.id)}`,
      })
      await waitFor(() => expect(docsLinks()).toEqual(pages))
      opened.unmount()
    }
  })

  it('heads the progress of a one-album request with the album', async () => {
    const music = request(3, 7, 'Radiohead', [])
    const items = music.items.map((i) => ({ ...i, album: { id: 'ok', title: 'OK Computer' } }))
    serve([approval({ ...music, kind: 'artist', category: 'music', items })])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A3' })
    expect(await screen.findByText('OK Computer · Radiohead')).toBeTruthy()
  })

  it.each([
    ['music', '/admin/media/categories/music?section=services#open-in'],
    ['series', '/admin/media/categories/series'],
  ] as const)('leads a stale %s library to where it is mapped', async (category, href) => {
    serve([
      {
        id: 'library_stale:1',
        kind: 'library_stale',
        section: 'setup',
        redacted: false,
        staleLibrary: { category, libraryId: 'lib-1', serviceId: 1, serviceName: 'Server' },
      } as AttentionItem,
    ])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const link = await screen.findByRole('link', { name: 'Map again' })
    expect(link.getAttribute('href')).toBe(href)
  })

  it('says so when ?open= names something already done', async () => {
    serve([approval(INCEPTION)])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A99' })
    expect(await screen.findByText('Nothing waits for this any more.')).toBeTruthy()
    expect(screen.getByText('Inception')).toBeTruthy()
  })

  it('resumes a paused source after a dialog that lists what goes out', async () => {
    serve([HELD])
    api.PUT.mockResolvedValue(ok({ id: 4 }))
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const paused = await screen.findByRole('region', { name: /^Paused/ })
    expect(within(paused).getByText('Lidarr writes paused')).toBeTruthy()
    expect(within(paused).getByText('Mira Okafor – Sundial')).toBeTruthy()
    // The same writes state as on every admin page.
    expect(await within(paused).findByText('Waits for you (2)')).toBeTruthy()
    expect(within(paused).getByText(/Paused by root/)).toBeTruthy()
    fireEvent.click(within(paused).getByRole('button', { name: 'Resume Lidarr writes' }))
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('Mira Okafor – Sundial')).toBeTruthy()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Resume and send' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/services/{id}/writes-paused', {
        params: { path: { id: 4 } },
        body: { paused: false },
      }),
    )
  })

  it('still lists a paused source when the services cannot be read', async () => {
    serve([HELD])
    const served = api.GET.getMockImplementation() as (path: string) => Promise<unknown>
    api.GET.mockImplementation((path: string) =>
      path === '/api/v1/services'
        ? Promise.resolve({
            data: undefined,
            error: { code: 'internal' },
            response: new Response(null, { status: 500 }),
          })
        : served(path),
    )
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const paused = await screen.findByRole('region', { name: /^Paused/ })
    expect(within(paused).getByText('Lidarr writes paused')).toBeTruthy()
    expect(within(paused).getByRole('button', { name: 'Resume Lidarr writes' })).toBeTruthy()
  })

  it('says why account writes paused by themselves and when they may resume', async () => {
    const auto: AttentionItem = {
      id: 'writes:6',
      kind: 'writes_paused',
      section: 'paused',
      redacted: false,
      since: '2026-11-07T08:00:00Z',
      writes: {
        serviceId: 6,
        serviceName: 'Jellyfin',
        adapterType: 'jellyfin',
        kind: 'accounts',
        pausedAt: '2026-11-07T08:00:00Z',
        pausedBy: null,
        automatic: true,
        adminsWithoutTotp: ['lea'],
        canResume: false,
        playlists: 0,
      },
    }
    serve([auto])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const paused = await screen.findByRole('region', { name: /^Paused/ })
    expect(within(paused).getByText('Jellyfin account writes paused')).toBeTruthy()
    expect(await within(paused).findByText(/Paused automatically/)).toBeTruthy()
    expect(within(paused).getByText(/until lea turns on two-step/)).toBeTruthy()
    expect(within(paused).queryByRole('button', { name: /Resume/ })).toBeNull()
  })

  it('resumes the playlists of mixes without a plan to confirm', async () => {
    serve([
      {
        id: 'writes:4',
        kind: 'writes_paused',
        section: 'paused',
        redacted: false,
        since: '2026-11-07T08:00:00Z',
        writes: {
          serviceId: 4,
          serviceName: 'Navidrome',
          adapterType: 'navidrome',
          kind: 'playlists',
          pausedAt: '2026-11-07T08:00:00Z',
          pausedBy: 'root',
          automatic: false,
          adminsWithoutTotp: [],
          canResume: true,
          playlists: 2,
        },
      },
    ])
    api.PUT.mockResolvedValue(ok({}))
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const paused = await screen.findByRole('region', { name: /^Paused/ })
    expect(within(paused).getByText('Playlists of mixes on Navidrome paused')).toBeTruthy()
    expect(within(paused).getByText(/no playlist is written or deleted there/)).toBeTruthy()
    fireEvent.click(within(paused).getByRole('button', { name: 'Resume playlists on Navidrome' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/services/{id}/writes-paused', {
        params: { path: { id: 4 } },
        body: { paused: false },
      }),
    )
  })

  it('resolves a taken account name in the row', async () => {
    serve([CONFLICT])
    api.PUT.mockResolvedValue(ok({}))
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const fix = await screen.findByRole('region', { name: /^Stuck/ })
    expect(within(fix).getByText('Navidrome account for ben')).toBeTruthy()
    fireEvent.click(within(fix).getByRole('button', { name: /: decide$/ }))
    const link = within(fix).getByRole('radio', { name: /Link ben to the existing account/ })
    expect((link as HTMLInputElement).checked).toBe(true)
    fireEvent.click(within(fix).getByRole('button', { name: 'Apply' }))
    await waitFor(() =>
      expect(api.PUT).toHaveBeenCalledWith('/api/v1/members/{id}/service-accounts/{serviceId}', {
        params: { path: { id: 8, serviceId: 2 } },
        body: { decision: 'linked', remoteId: 'r-ben' },
      }),
    )
  })

  it('says what a link does to the account on a live server, and what a first library does', async () => {
    const world = {
      '/api/v1/services': [jellyfin(), navidrome()],
      '/api/v1/members': [ALEX, SAM],
      '/api/v1/accounts/matrix': MATRIX,
      // Series has no library yet: the accounts of its members wait.
      '/api/v1/categories': WATCHED.map((c) => ({
        ...c,
        consumers: c.consumers.map((r) => (r.id === 12 ? { ...r, libraries: [] } : r)),
      })),
    }
    const conflict = { ...CONFLICT, conflict: CONFLICT.conflict && { ...CONFLICT.conflict } }
    if (conflict.conflict)
      Object.assign(conflict.conflict, { serviceId: NAVIDROME, memberId: SAM.id })
    const library: AttentionItem = {
      id: 'library:2:lib-Shows',
      kind: 'library_unmapped',
      section: 'setup',
      redacted: false,
      library: {
        serviceId: JELLYFIN,
        serviceName: 'Jellyfin',
        libraryId: 'lib-Shows',
        name: 'Shows',
        content: 'series',
      },
    } as AttentionItem
    serve([conflict, library], world)
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const fix = await screen.findByRole('region', { name: /^Stuck/ })
    fireEvent.click(within(fix).getByRole('button', { name: /: decide$/ }))
    expect(await within(fix).findByText(/Navidrome is live: within minutes.*disabled/)).toBeTruthy()
    fireEvent.click(within(fix).getByRole('radio', { name: 'No Navidrome account for ben' }))
    expect(within(fix).queryByText(/Navidrome is live/)).toBeNull()

    const pick = screen.getByRole('combobox', { name: /Shows/ })
    fireEvent.change(pick, { target: { value: 'series' } })
    expect(
      screen.getByText(/^Jellyfin: 1 account then sees only the libraries chosen/),
    ).toBeTruthy()
  })

  it('lists the setup checklist with the next step', async () => {
    serve([SETUP])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const setup = await screen.findByRole('region', { name: /^Setup/ })
    expect(within(setup).getByText('3 of 4 done')).toBeTruthy()
    expect(
      within(setup)
        .getByRole('link', { name: 'Next step: Turn on two-step verification for your account' })
        .getAttribute('href'),
    ).toBe('/admin/system/security')
    expect(docsLinks()).toEqual(['/quick-start/'])
  })

  it('approves a selection from a bar that names its actions', async () => {
    setWidth(1440)
    serve([approval(INCEPTION), approval(THRONES)])
    api.POST.mockResolvedValue(ok({ decided: [1, 2], skipped: [], undoable: false, held: [] }))
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Select Inception' }))
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select Game of Thrones' }))
    const bar = screen.getByRole('region', { name: '2 selected' })
    expect(bar.className).toContain('sticky')
    expect(within(bar).queryByRole('button', { name: /Revoke/ })).toBeNull()
    fireEvent.click(within(bar).getByRole('button', { name: 'Approve selected' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/approvals/approve', {
        body: {
          requests: [
            { id: 1, memberId: 7 },
            { id: 2, memberId: 8 },
          ],
        },
      }),
    )
    await waitFor(() =>
      expect(toast).toHaveBeenCalledWith('2 requests approved', { id: undefined }),
    )
  })

  it('has the same actions in the bar on phones, with their count, and says what went wrong', async () => {
    serve([approval(INCEPTION), approval(THRONES)])
    api.POST.mockResolvedValue(fail('unavailable', 503))
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Select Inception' }))
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select Game of Thrones' }))
    const bar = screen.getByRole('region', { name: '2 selected' })
    expect(within(bar).getByRole('button', { name: 'Decline 2' })).toBeTruthy()
    fireEvent.click(within(bar).getByRole('button', { name: 'Approve 2' }))
    expect(await within(bar).findByRole('alert')).toBeTruthy()
    fireEvent.click(within(bar).getByRole('button', { name: 'Clear selection' }))
    await waitFor(() => expect(screen.queryByRole('region', { name: /selected/ })).toBeNull())
  })

  it('stacks rows as cards with full-width actions on phones', async () => {
    serve([approval(INCEPTION)])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const row = (await screen.findByText('Inception')).closest('li') as HTMLElement
    expect(row.className).toContain('max-md:rounded-panel')
    const actions = row.querySelector('[data-actions]') as HTMLElement
    expect(actions.className).toContain('max-md:grid-cols-2')
    expect(actions.className).toContain('max-md:basis-full')
  })

  it('shows a load error with a retry, never an endless loading line', async () => {
    api.GET.mockResolvedValue({
      data: undefined,
      error: { code: 'unavailable' },
      response: new Response(null, { status: 503 }),
    })
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeTruthy()
  })
})

describe('Inbox: on the way out of Lidarr', () => {
  const step = (name: string, status: string) => ({ step: name, status, blockedBy: [] })
  const serve = (wishlist: 'done' | 'open') =>
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(
        ok(
          path === '/api/v1/admin/attention'
            ? { ...attention([]), soundAnalysisHint: true }
            : path === '/api/v1/admin/leaving-lidarr'
              ? {
                  steps: [step('wishlist', wishlist), step('sorter', 'open')],
                  musicServers: [],
                  adapters: [],
                  openAlbums: [],
                  lidarr: [{ id: 5, name: 'Lidarr', artists: {} }],
                }
              : nothingAt(path),
        ),
      ),
    )

  it('names the next step in a line that does not count', async () => {
    serve('done')
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const line = within(await screen.findByRole('region', { name: 'Leave Lidarr' }))
    expect(line.getByText('Leave Lidarr, next: Sorter')).toBeTruthy()
    expect(line.getByRole('link').getAttribute('href')).toBe('/admin/media/categories/music')
    expect(screen.getByText('All clear')).toBeTruthy()
    // That hint has its place at the mixes.
    expect(screen.queryByText('Good to know: the sound analysis')).toBeNull()
  })

  it('says nothing while Lidarr brings the albums', async () => {
    serve('open')
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    await screen.findByText('All clear')
    await waitFor(() => expect(api.GET).toHaveBeenCalledWith('/api/v1/admin/leaving-lidarr'))
    await act(() => new Promise((done) => setTimeout(done, 20)))
    expect(screen.queryByText(/Leave Lidarr/)).toBeNull()
  })
})

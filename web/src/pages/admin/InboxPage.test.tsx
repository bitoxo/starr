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
import { NO_JOURNEY, fail, ok, renderWithProviders } from '@/test/render'
import { setWidth } from '@/test/width'

import { question } from '@/test/sorting'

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

const asked = (): AttentionItem => ({
  id: 'album-question:5',
  kind: 'album_question',
  section: 'decide',
  since: '2026-11-04T10:00:00Z',
  redacted: false,
  albumQuestion: question(),
})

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
  const n = (s: AttentionItem['section']) => items.filter((i) => i.section === s).length
  return {
    total: items.length,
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
    if (path === '/api/v1/categories') return Promise.resolve(ok([]))
    return Promise.resolve(ok([]))
  })
  return {
    set(next: AttentionItem[]) {
      current = attention(next)
    },
  }
}

const decide = () => screen.getByRole('region', { name: /^Decide/ })

describe('Inbox', () => {
  beforeEach(() => {
    api.GET.mockReset()
    api.POST.mockReset()
    api.PUT.mockReset()
    toast.mockReset()
    undo.showUndoToast.mockReset()
  })

  it('shows the sections with one count everywhere and folds empty ones', async () => {
    serve([approval(INCEPTION), approval(THRONES), CONFLICT, HELD, SETUP])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    expect(await screen.findByText('5 things need you')).toBeTruthy()
    const counts = ['Decide', 'Fix', 'Paused', 'Setup'].map((name) => {
      const section = screen.getByRole('region', { name: new RegExp(`^${name}`) })
      const counter = within(section).getByRole('heading').querySelector('[aria-hidden]')
      expect(within(section).getByRole('heading').textContent).toMatch(/ items?$/)
      return Number(counter?.textContent)
    })
    expect(counts).toEqual([2, 1, 1, 1])
    expect(counts.reduce((a, b) => a + b)).toBe(5)
    expect(within(decide()).getByText('Inception')).toBeTruthy()
    expect(within(decide()).getByText('S01, S02 · 2010')).toBeTruthy()
    // No gold in rows and no focusable decorative chips.
    expect(document.querySelector('.bg-polaris')).toBeNull()
    expect(within(decide()).queryByRole('button', { name: /Waiting for approval/ })).toBeNull()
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
    const fix = screen.getByRole('region', { name: /^Fix/ })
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
    const row = (await screen.findByText('Radarr is not reachable')).closest('li')!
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
    expect(row(unknown).getByText(/no MusicBrainz tags.*scanned since/)).toBeTruthy()
    for (const title of [failed, unknown]) {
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
      expect(
        row(title).getByRole('link', { name: 'Open the music category' }).getAttribute('href'),
      ).toBe('/admin/media/categories/music')
    }
  })

  it('still lists what settles itself when nothing else is there', async () => {
    const item: AttentionItem = {
      id: 'own-service-failed:1',
      kind: 'own_service_failed',
      section: 'fix',
      since: '2026-11-04T10:00:00Z',
      redacted: false,
      settlesItself: true,
      ownService: 'First',
      ownServiceRole: 'adapter',
      count: 3,
    }
    const sections = { decide: 0, fix: 0, paused: 0, setup: 0 }
    serve([item], {}, { total: 0, sections })
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    expect(await screen.findByText('First has a problem with 3 albums')).toBeTruthy()
    expect(screen.getByText('Nothing needs you right now')).toBeTruthy()
    expect(screen.queryByText('All clear')).toBeNull()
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
        '/admin/media/categories/music#sorter',
      )
    }
    expect(screen.queryByText(/My tagger/)).toBeNull()
    const other = screen.getByText('First no longer calls')
    expect(row(other).getByRole('link', { name: 'Open the music category' })).toBeTruthy()
  })

  it('asks about one album in one card, which goes at once when it is answered', async () => {
    const inbox = serve([asked()])
    api.POST.mockResolvedValue(ok({}))
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const card = within((await screen.findByText('The Placeholders – Night Bus')).closest('li')!)
    const names = card.getAllByRole('button').map((b) => b.textContent)
    expect(names).toEqual(['Why?', 'Take as is', 'Use my files', 'Get it again'])
    fireEvent.click(card.getByRole('button', { name: 'Get it again: Night Bus' }))
    const dialog = within(await screen.findByRole('dialog'))
    expect(api.POST).not.toHaveBeenCalled()
    inbox.set([])
    fireEvent.click(dialog.getByRole('button', { name: 'Get it again' }))
    await waitFor(() => expect(screen.queryByText('The Placeholders – Night Bus')).toBeNull())
    expect(api.POST).toHaveBeenCalledWith('/api/v1/admin/acquisitions/{id}/wrong-album', {
      params: { path: { id: 5 } },
      body: { reason: 'wrong', delivery: 3 },
    })
  })

  it('does not bring an answered card back with an answer asked for before', async () => {
    serve([asked()])
    api.POST.mockResolvedValue(ok({}))
    const base = api.GET.getMockImplementation()
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    await screen.findByText('The Placeholders – Night Bus')
    let late: (value: unknown) => void = () => {}
    api.GET.mockImplementation((path: string, init: unknown) =>
      path === '/api/v1/admin/attention'
        ? new Promise((resolve) => (late = resolve))
        : base?.(path, init),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Refresh the inbox' }))
    const old = late
    fireEvent.click(screen.getByRole('button', { name: 'Get it again: Night Bus' }))
    fireEvent.click(
      within(await screen.findByRole('dialog')).getByRole('button', { name: 'Get it again' }),
    )
    await waitFor(() => expect(screen.queryByText('The Placeholders – Night Bus')).toBeNull())
    await act(async () => old(ok(attention([asked()]))))
    expect(screen.queryByText('The Placeholders – Night Bus')).toBeNull()
  })

  it('gives the suggested answer the one gold action of the panel', async () => {
    serve([asked()])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=album-question%3A5' })
    const panel = within(
      await screen.findByRole('region', { name: 'The Placeholders – Night Bus' }),
    )
    const gold = panel.getAllByRole('button').filter((b) => b.classList.contains('bg-polaris'))
    expect(gold.map((b) => b.textContent)).toEqual(['Take as is'])
    expect(panel.getByRole('link', { name: 'Open request' }).getAttribute('href')).toBe(
      '/admin/requests?open=9',
    )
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

    it('shows a few in the row and all in the panel', async () => {
      const many = [1, 2, 3, 4, 5].map((id) => match(id))
      await show(many)
      expect(screen.queryByText('Night Harbour 4 (Deluxe)')).toBeNull()
      expect(screen.getByText('2 more. Open the entry to see all.')).toBeTruthy()
      fireEvent.click(screen.getByRole('link', { name: /^Open/ }))
      expect(await screen.findByText('Night Harbour 5 (Deluxe)')).toBeTruthy()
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
    expect(within(decide()).getAllByText(/Over quota/)).toHaveLength(1)
  })

  it('folds an empty section into one line', async () => {
    serve([SETUP])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const fix = await screen.findByRole('region', { name: 'Fix' })
    expect(within(fix).getByText('Nothing waiting')).toBeTruthy()
    expect(within(fix).queryByRole('list')).toBeNull()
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
    expect(within(decide()).getByText(/Nothing waiting/i)).toBeTruthy()
    const [shown] = undo.showUndoToast.mock.calls[0] as [{ onUndo: () => void }]
    inbox.set([approval(INCEPTION), CONFLICT])
    await act(async () => shown.onUndo())
    await waitFor(() => expect(section.hasAttribute('inert')).toBe(false))
    expect(decide()).toBe(section)
    const lines = screen.getAllByText(/Nothing waiting/i)
    expect(lines.filter((line) => line.closest('[inert]'))).toHaveLength(1)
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

  it('opens the detail panel from ?open= with exactly one gold action and back again', async () => {
    serve([approval(INCEPTION), approval(THRONES)])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A2' })
    const heading = await screen.findByRole('heading', { name: 'Game of Thrones', level: 2 })
    expect(document.activeElement).toBe(heading)
    const panel = screen.getByRole('region', { name: 'Game of Thrones' })
    expect(panel.querySelectorAll('.bg-polaris')).toHaveLength(1)
    expect(
      within(panel).getByRole('button', { name: 'Approve Game of Thrones S01, S02' }),
    ).toBeTruthy()
    // Below 1280 px the panel replaces the sections.
    expect(screen.queryByRole('region', { name: /^Decide/ })).toBeNull()
    fireEvent.click(within(panel).getByRole('button', { name: 'Back to inbox' }))
    await waitFor(() =>
      expect(document.activeElement?.getAttribute('aria-label')).toBe(
        'Open details of Game of Thrones',
      ),
    )
  })

  it('starts anew in the panel with the next item, after declining the one before', async () => {
    serve([approval(INCEPTION), approval(THRONES)])
    api.POST.mockResolvedValue(ok({ decided: [1], skipped: [], undoable: false, held: [] }))
    renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A1' })
    fireEvent.click(await screen.findByRole('button', { name: 'Decline Inception' }))
    fireEvent.change(screen.getByRole('textbox', { name: /Reason/ }), {
      target: { value: 'Not on this server' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Decline request' }))
    await screen.findByRole('heading', { name: 'Game of Thrones', level: 2 })
    expect(screen.queryByRole('textbox', { name: /Reason/ })).toBeNull()
    expect(screen.getByRole('button', { name: /^Approve Game of Thrones/ })).toBeTruthy()
  })

  describe('beside the list, when another entry opens', () => {
    const SECOND: AttentionItem = {
      ...CONFLICT,
      id: 'conflict:2:9',
      conflict: CONFLICT.conflict && { ...CONFLICT.conflict, memberId: 9, username: 'mia' },
    }
    const ARRIVAL = request(3, 7, 'Arrival', [])
    const openRow = (title: string) =>
      fireEvent.click(screen.getByRole('link', { name: `Open details of ${title}` }))
    const panel = (title: string) => screen.findByRole('region', { name: title })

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

    it('does not take over the choice made for another account', async () => {
      serve([CONFLICT, SECOND])
      renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=conflict%3A2%3A8' })
      const first = await panel('Navidrome account for ben')
      fireEvent.click(within(first).getByRole('radio', { name: /^No Navidrome account/ }))
      openRow('Navidrome account for mia')
      const second = await panel('Navidrome account for mia')
      const link = within(second).getByRole('radio', { name: /^Link mia/ })
      expect((link as HTMLInputElement).checked).toBe(true)
    })

    it('does not take over the category chosen for another library', async () => {
      const library = (name: string) =>
        ({
          id: `library:${name}`,
          kind: 'library_unmapped',
          section: 'setup',
          redacted: false,
          library: {
            serviceId: JELLYFIN,
            serviceName: 'Jellyfin',
            libraryId: name,
            name,
            content: 'series',
          },
        }) as AttentionItem
      serve([library('Shows'), library('Anime')], { '/api/v1/categories': WATCHED })
      renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=library%3AShows' })
      const select = async (name: RegExp) => {
        await screen.findByRole('heading', { level: 2, name })
        const detail = document.querySelector<HTMLElement>('[data-press-subject]')!
        return (await within(detail).findByRole('combobox')) as HTMLSelectElement
      }
      const first = await select(/Shows/)
      fireEvent.change(first, { target: { value: 'series' } })
      expect(first.value).toBe('series')
      fireEvent.click(screen.getByRole('link', { name: /^Open details of .*Anime/ }))
      expect((await select(/Anime/)).value).toBe('')
    })

    it('stays with what was opened while an approval was under way', async () => {
      const answer = later<unknown>()
      api.POST.mockReturnValue(answer.promise)
      const inbox = serve([approval(INCEPTION), approval(THRONES), approval(ARRIVAL)])
      renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A1' })
      const first = await panel('Inception')
      fireEvent.click(within(first).getByRole('button', { name: 'Approve Inception' }))
      // Not the next one: there the page would go by itself.
      openRow('Arrival')
      const second = await panel('Arrival')
      fireEvent.click(within(second).getByRole('button', { name: /^Decline/ }))
      const reason = within(second).getByRole('textbox', { name: /Reason/ })
      fireEvent.change(reason, { target: { value: 'Not on this' } })
      inbox.set([approval(THRONES), approval(ARRIVAL)])
      await act(async () =>
        answer.resolve(ok({ decided: [1], skipped: [], undoable: false, held: [] })),
      )
      await waitFor(() =>
        expect(toast).toHaveBeenCalledWith('Approved: Inception', { id: undefined }),
      )
      expect(await panel('Arrival')).toBe(second)
      expect((reason as HTMLInputElement).value).toBe('Not on this')
      expect(document.activeElement).toBe(reason)
    })

    it('tells that a whole section was declined, even if the new list comes first', async () => {
      const inbox = serve([approval(INCEPTION), CONFLICT])
      api.POST.mockImplementation(() => {
        inbox.set([CONFLICT])
        return Promise.resolve(ok({ decided: [1], skipped: [], undoable: false, held: [] }))
      })
      const after = later<void>()
      readsFirst(renderWithProviders(<InboxPage />, { path: '/admin/inbox' }), after.promise)
      fireEvent.click(await screen.findByRole('checkbox', { name: /Inception/ }))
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

    it.each(['the panel', 'a row'])(
      'says in a toast what failed from %s because it was settled elsewhere, and moves on',
      async (from) => {
        const inbox = serve([approval(INCEPTION), approval(THRONES)])
        api.POST.mockImplementation(() => {
          inbox.set([approval(THRONES)])
          return Promise.resolve(fail('requests.category_not_ready', 409))
        })
        const inPanel = from === 'the panel'
        readsFirst(
          renderWithProviders(<InboxPage />, {
            path: inPanel ? '/admin/inbox?open=approval%3A1' : '/admin/inbox',
          }),
          Promise.resolve(),
        )
        const place = inPanel ? await panel('Inception') : await screen.findByRole('list')
        const approve = within(place).getByRole('button', { name: 'Approve Inception' })
        approve.focus()
        fireEvent.click(approve)
        await waitFor(() => expect(toast.error).toHaveBeenCalledTimes(1))
        expect(toast.error.mock.calls[0]?.[0]).toBe('Inception')
        await waitFor(() => expect(document.querySelector('[data-item="approval:1"]')).toBeNull())
        expectFocusNotOnBody()
      },
    )

    it('says that a link did not run when its password question comes too late', async () => {
      const answer = later<unknown>()
      api.PUT.mockReturnValue(answer.promise)
      serve([CONFLICT, SECOND])
      renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=conflict%3A2%3A8' })
      const first = await panel('Navidrome account for ben')
      fireEvent.click(within(first).getByRole('button', { name: 'Apply' }))
      openRow('Navidrome account for mia')
      await panel('Navidrome account for mia')
      await act(async () => answer.resolve(fail('auth.elevation_required', 403)))
      await waitFor(() => expect(toast.error).toHaveBeenCalledTimes(1))
      expect(toast.error.mock.calls[0]?.[0]).toBe('Navidrome account for ben')
    })

    it('leaves the focus where the admin writes, with the same entry open', async () => {
      const answer = later<unknown>()
      api.POST.mockReturnValue(answer.promise)
      const inbox = serve([approval(INCEPTION), approval(THRONES), approval(ARRIVAL)])
      renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A3' })
      const open = await panel('Arrival')
      fireEvent.click(screen.getByRole('button', { name: 'Approve Inception' }))
      fireEvent.click(within(open).getByRole('button', { name: /^Decline/ }))
      const reason = within(open).getByRole('textbox', { name: /Reason/ })
      inbox.set([approval(THRONES), approval(ARRIVAL)])
      await act(async () =>
        answer.resolve(ok({ decided: [1], skipped: [], undoable: false, held: [] })),
      )
      await waitFor(() => expect(toast).toHaveBeenCalledTimes(1))
      await waitFor(() => expect(document.querySelector('[data-item="approval:1"]')).toBeNull())
      expect(document.activeElement).toBe(reason)
    })

    it('goes on in the panel without taking the focus from another row', async () => {
      const answer = later<unknown>()
      api.POST.mockReturnValue(answer.promise)
      const inbox = serve([approval(INCEPTION), approval(THRONES), approval(ARRIVAL)])
      renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A1' })
      const first = await panel('Inception')
      fireEvent.click(within(first).getByRole('button', { name: 'Approve Inception' }))
      fireEvent.click(screen.getByRole('button', { name: 'Decline Arrival' }))
      const reason = screen.getByRole('textbox', { name: /Reason/ })
      inbox.set([approval(THRONES), approval(ARRIVAL)])
      await act(async () =>
        answer.resolve(ok({ decided: [1], skipped: [], undoable: false, held: [] })),
      )
      await panel('Game of Thrones')
      expect(document.activeElement).toBe(reason)
      // Only this once.
      fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
      openRow('Arrival')
      expect((await panel('Arrival')).contains(document.activeElement)).toBe(true)
    })

    it('moves the focus on after "Back to inbox" from an entry being answered', async () => {
      setWidth(1024)
      const answer = later<unknown>()
      api.POST.mockReturnValue(answer.promise)
      const inbox = serve([approval(INCEPTION), approval(THRONES)])
      renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A1' })
      const first = await panel('Inception')
      fireEvent.click(within(first).getByRole('button', { name: 'Approve Inception' }))
      fireEvent.click(within(first).getByRole('button', { name: 'Back to inbox' }))
      inbox.set([approval(THRONES)])
      await act(async () =>
        answer.resolve(ok({ decided: [1], skipped: [], undoable: false, held: [] })),
      )
      await waitFor(() => expect(toast).toHaveBeenCalledTimes(1))
      expect(document.activeElement?.closest('[data-item="approval:2"]')).not.toBeNull()
    })

    it('opens what came in meanwhile when nothing else is left', async () => {
      const inbox = serve([approval(INCEPTION)])
      api.POST.mockImplementation(() => {
        inbox.set([approval(THRONES)])
        return Promise.resolve(ok({ decided: [1], skipped: [], undoable: false, held: [] }))
      })
      readsFirst(
        renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A1' }),
        Promise.resolve(),
      )
      const first = await panel('Inception')
      fireEvent.click(within(first).getByRole('button', { name: 'Approve Inception' }))
      expect(await panel('Game of Thrones')).toBeTruthy()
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
      await act(async () =>
        answer.resolve(ok({ decided: [1], skipped: [], undoable: false, held: [] })),
      )
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    })

    it('passes over what was answered meanwhile', async () => {
      const answers = [later<unknown>(), later<unknown>()] as const
      api.POST.mockReturnValueOnce(answers[0].promise).mockReturnValueOnce(answers[1].promise)
      const inbox = serve([approval(INCEPTION), approval(THRONES), approval(ARRIVAL)])
      renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A1' })
      const first = await panel('Inception')
      fireEvent.click(within(first).getByRole('button', { name: 'Approve Inception' }))
      fireEvent.click(screen.getByRole('button', { name: /^Approve Game of Thrones/ }))
      inbox.set([approval(ARRIVAL)])
      const decided = (id: number) => ok({ decided: [id], skipped: [], undoable: false, held: [] })
      await act(async () => answers[1].resolve(decided(2)))
      await act(async () => answers[0].resolve(decided(1)))
      const next = await panel('Arrival')
      await waitFor(() => expect(next.contains(document.activeElement)).toBe(true))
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
      const first = await panel('Inception')
      fireEvent.click(within(first).getByRole('button', { name: 'Approve Inception' }))
      fireEvent.click(screen.getByRole('link', { name: 'Away' }))
      await act(async () =>
        answer.resolve(ok({ decided: [1], skipped: [], undoable: false, held: [] })),
      )
      await waitFor(() =>
        expect(toast).toHaveBeenCalledWith('Approved: Inception', { id: undefined }),
      )
      expect(screen.getByText('Elsewhere')).toBeTruthy()
    })

    it('says what failed by its name once another entry is open', async () => {
      const answer = later<unknown>()
      api.POST.mockReturnValue(answer.promise)
      serve([approval(INCEPTION), approval(THRONES)])
      renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A1' })
      const first = await panel('Inception')
      fireEvent.click(within(first).getByRole('button', { name: 'Approve Inception' }))
      openRow('Game of Thrones')
      await panel('Game of Thrones')
      await act(async () => answer.resolve(fail('requests.category_not_ready', 409)))
      await waitFor(() => expect(toast.error).toHaveBeenCalledTimes(1))
      expect(toast.error.mock.calls[0]?.[0]).toBe('Inception')
      expect(screen.queryByRole('alert')).toBeNull()
    })

    it.each(['the panel', 'a row'])(
      'tells the outcome and moves on from %s, even if the new list comes first',
      async (from) => {
        const inbox = serve([approval(INCEPTION), approval(THRONES)])
        api.POST.mockImplementation(() => {
          inbox.set([approval(THRONES)])
          return Promise.resolve(ok({ decided: [1], skipped: [], undoable: false, held: [] }))
        })
        const inPanel = from === 'the panel'
        const after = later<void>()
        readsFirst(
          renderWithProviders(<InboxPage />, {
            path: inPanel ? '/admin/inbox?open=approval%3A1' : '/admin/inbox',
          }),
          after.promise,
        )
        const place = inPanel ? await panel('Inception') : await screen.findByRole('list')
        const approve = within(place).getByRole('button', { name: 'Approve Inception' })
        approve.focus()
        fireEvent.click(approve)
        // The row is gone, and the answer still has not been told.
        await waitFor(() => expect(document.querySelector('[data-item="approval:1"]')).toBeNull())
        expect(screen.queryByText('Nothing waits for this any more.')).toBeNull()
        expect(toast).not.toHaveBeenCalled()
        await act(async () => after.resolve())
        await waitFor(() =>
          expect(toast).toHaveBeenCalledWith('Approved: Inception', { id: undefined }),
        )
        const next = inPanel
          ? '#inbox-detail-heading'
          : '[data-item="approval:2"] :is(button, input)'
        expect(document.activeElement?.matches(next)).toBe(true)
        if (inPanel) expect(await panel('Game of Thrones')).toBeTruthy()
      },
    )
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
      [{}, /Fix what the technical details name in Lidarr/],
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
      const list = renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
      await screen.findByRole('link', { name: /^Open details of/ })
      expect(docsLinks()).toEqual(item === SETUP ? pages : [])
      list.unmount()
      const panel = renderWithProviders(<InboxPage />, {
        path: `/admin/inbox?open=${encodeURIComponent(item.id)}`,
      })
      await waitFor(() => expect(document.getElementById('inbox-detail-heading')).toBeTruthy())
      expect(docsLinks()).toEqual(pages)
      panel.unmount()
    }
  })

  it('heads the progress of a one-album request with the album', async () => {
    const music = request(3, 7, 'Radiohead', [])
    const items = music.items.map((i) => ({ ...i, album: { id: 'ok', title: 'OK Computer' } }))
    serve([approval({ ...music, kind: 'artist', category: 'music', items })])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox?open=approval%3A3' })
    expect(await screen.findByText('OK Computer · Radiohead')).toBeTruthy()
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
    const fix = await screen.findByRole('region', { name: /^Fix/ })
    expect(within(fix).getByText('Navidrome account for ben')).toBeTruthy()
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
    const fix = await screen.findByRole('region', { name: /^Fix/ })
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

describe('Inbox: the sound analysis', () => {
  const hinted = (items: AttentionItem[], shown = true) =>
    api.GET.mockImplementation((path: string) =>
      Promise.resolve(
        ok(
          path === '/api/v1/admin/attention'
            ? { ...attention(items), soundAnalysisHint: shown }
            : [],
        ),
      ),
    )
  const hint = () => screen.queryByRole('region', { name: 'Good to know: the sound analysis' })

  beforeEach(() => {
    for (const mock of [api.GET, api.DELETE, toast, toast.error]) mock.mockReset()
  })

  it('invites to it below everything else, without a count', async () => {
    hinted([])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    expect(await screen.findByText('Nothing needs you right now')).toBeTruthy()
    expect(screen.getByText('All clear')).toBeTruthy()
    const link = within(hint() as HTMLElement).getByRole('link', { name: 'Have a look' })
    expect(link.getAttribute('href')).toBe('/admin/media/categories/music?section=mixes')
    expect(document.querySelector('.bg-polaris')).toBeNull()
  })

  it('is gone once dismissed, and the focus goes to the heading', async () => {
    hinted([FAILING])
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    const button = await screen.findByRole('button', { name: "Don't show again" })
    api.DELETE.mockImplementation(() => {
      hinted([FAILING], false)
      // As slow as a server: the hint is gone by the time its own callbacks would run.
      return new Promise((resolve) => setTimeout(() => resolve(ok(undefined, 204)), 50))
    })
    button.focus()
    fireEvent.click(button)
    // Not disabled: a browser would take the focus from it.
    await waitFor(() => expect(button.getAttribute('aria-disabled')).toBe('true'))
    expect((button as HTMLButtonElement).disabled).toBe(false)
    await waitFor(() => expect(hint()).toBeNull())
    expect(api.DELETE).toHaveBeenCalledWith('/api/v1/audio-analysis/hint')
    expect(document.activeElement).toBe(screen.getByRole('heading', { name: 'Inbox' }))
    expect(toast).toHaveBeenCalledWith(
      'You find the sound analysis under Categories, Music, Mixes.',
    )
    expect(screen.getByText('1 thing needs you')).toBeTruthy()
  })

  it('stays when dismissing fails, and is not there when it is not offered', async () => {
    hinted([])
    const { unmount } = renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    api.DELETE.mockResolvedValue(fail('unavailable', 500))
    fireEvent.click(await screen.findByRole('button', { name: "Don't show again" }))
    await waitFor(() => expect(toast.error).toHaveBeenCalled())
    expect(hint()).toBeTruthy()
    unmount()
    hinted([], false)
    renderWithProviders(<InboxPage />, { path: '/admin/inbox' })
    await screen.findByText('All clear')
    expect(hint()).toBeNull()
  })
})

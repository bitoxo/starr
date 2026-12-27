import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { useEffect, useState } from 'react'
import { type NavigateFunction, useLocation, useNavigate } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type {
  AlbumDetails,
  ArtistDetails,
  DiscographyAlbum,
  LabelDetails,
  MyRequest,
  PodcastDetails,
  ReleaseType,
  TitleCard,
  TitleDetails,
  TitleRef,
} from '@/api/discover'
import type { Follow } from '@/api/follows'
import type { MyQuota } from '@/api/me'
import { flownCover } from '@/lib/coverMorph'
import { useTitleSheet } from '@/lib/useTitleSheet'
import { expectFocusNotOnBody } from '@/test/focus'
import { FramedImage } from '@/components/FadeImage'
import { mockReducedMotion } from '@/test/motion'
import { fail, NO_JOURNEY, ok, renderWithProviders } from '@/test/render'

import { DetailView, DetailViewHost } from './DetailView'

const api = vi.hoisted(() => ({ POST: vi.fn(), GET: vi.fn(), DELETE: vi.fn() }))
vi.mock('@/api/client', () => ({ api }))
const toast = vi.hoisted(() => Object.assign(vi.fn(), { error: vi.fn() }))
vi.mock('sonner', () => ({ toast }))

function season(number: number, name: string, patch: Partial<TitleDetails['seasons'][0]> = {}) {
  return {
    number,
    name,
    episodeCount: 10,
    airDate: '2011-04-17',
    special: number === 0,
    status: 'new' as const,
    requestedByMe: false,
    ...patch,
  }
}

function trailer(playsHere: boolean, key = 'rlR4PJn8b8I') {
  return { key, url: `https://www.youtube.com/watch?v=${key}`, playsHere }
}

function series(patch: Partial<TitleDetails> = {}): TitleDetails {
  return {
    kind: 'series',
    id: '1399',
    category: 'series',
    title: 'Game of Thrones',
    originalTitle: 'Game of Thrones',
    year: 2011,
    overview: 'Seven noble families fight for control of the land of Westeros.',
    poster: 'got.jpg',
    backdrop: 'got-backdrop.jpg',
    genres: ['Drama'],
    rating: 8.46,
    voteCount: 25000,
    trailer: trailer(false),
    status: 'partially_available',
    requestedByMe: false,
    journeys: [],
    seasons: [
      season(1, 'Season 1', { status: 'available' }),
      season(2, 'Season 2', { status: 'requested' }),
      season(3, 'Season 3'),
    ],
    openIn: [{ service: 'jellyfin', name: 'Kino', url: 'https://watch.example.com/got' }],
    requestable: true,
    seasonCount: 3,
    seriesStatus: 'Returning Series',
    networks: ['HBO'],
    cast: [{ name: 'Emilia Clarke', character: 'Daenerys', profile: 'emilia.jpg' }],
    crew: [{ name: 'David Benioff', role: 'creator' }],
    watchProviders: [],
    details: { originalLanguage: 'en', companies: [], externalIds: { tmdb: 1399 } },
    attributions: [],
    ...patch,
  }
}

function movie(patch: Partial<TitleDetails> = {}): TitleDetails {
  return series({
    kind: 'movie',
    id: '27205',
    category: 'movies',
    title: 'Inception',
    originalTitle: 'Inception',
    status: 'new',
    seasons: [],
    seasonCount: null,
    seriesStatus: null,
    networks: [],
    openIn: [],
    runtimeMinutes: 148,
    releaseDate: '2010-07-16',
    certification: { region: 'DE', rating: '12' },
    tagline: 'Your mind is the scene of the crime.',
    crew: [{ name: 'Christopher Nolan', role: 'director' }],
    watchProviders: [
      { id: 8, kind: 'flatrate', name: 'Netflix', logo: 'netflix.png', region: 'DE' },
      { id: 2, kind: 'rent', name: 'Apple TV', logo: 'apple.png', region: 'DE' },
    ],
    attributions: [
      { data: 'watch_providers', source: 'JustWatch', url: 'https://www.justwatch.com' },
    ],
    ...patch,
  })
}

const FOLLOW: Follow = {
  id: 5,
  kind: 'series',
  titleId: '1399',
  title: 'Game of Thrones',
  year: 2011,
  poster: null,
  category: 'series',
  seasonsThrough: 2,
  createdAt: '2026-11-01T12:00:00Z',
  checkedAt: null,
}

function myRequest(patch: Partial<MyRequest> = {}): MyRequest {
  return {
    id: 9,
    kind: 'series',
    titleId: '1399',
    title: 'Game of Thrones',
    category: 'series',
    state: 'pending_approval',
    follow: false,
    canWithdraw: true,
    canCancel: true,
    canHide: false,
    hidden: false,
    createdAt: '2026-11-01T12:00:00Z',
    updatedAt: '2026-11-01T12:00:00Z',
    openIn: [],
    items: [{ season: 3, state: 'pending_approval', journey: NO_JOURNEY }],
    ...patch,
  }
}

const RADIOHEAD = 'a74b1b7f-71a5-4011-9441-d0b5e4122711'
const OK_COMPUTER = 'b1392450-e666-3926-a536-22c65f834433'
const KID_A = 'c1392450-e666-3926-a536-22c65f834433'
const PARLOPHONE = 'df7d1c7f-ef95-425f-8eef-445b3d7bcbd9'

function disc(id: string, title: string, patch: Partial<DiscographyAlbum> = {}): DiscographyAlbum {
  return {
    id,
    title,
    year: 1997,
    releaseDate: '1997-05-21',
    releaseType: 'album',
    secondaryTypes: [],
    cover: id,
    inDefaultView: true,
    status: 'new',
    requestedByMe: false,
    ...patch,
  }
}

const ARTIST: ArtistDetails = {
  id: RADIOHEAD,
  category: 'music',
  name: 'Radiohead',
  disambiguation: '',
  cover: OK_COMPUTER,
  requestable: true,
  showAll: true,
  journeys: [],
  genres: ['alternative rock'],
  attributions: [
    {
      data: 'genres',
      source: 'MusicBrainz',
      licence: 'CC BY-NC-SA 3.0',
      url: 'https://creativecommons.org/licenses/by-nc-sa/3.0/',
    },
  ],
  albums: [
    disc(OK_COMPUTER, 'OK Computer'),
    disc(KID_A, 'Kid A', { year: 2000 }),
    disc('d1e2f3a4-b5c6-4d7e-8f9a-0b1c2d3e4f5a', 'Live', {
      secondaryTypes: ['live'],
      inDefaultView: false,
    }),
  ],
}

/** The artist page's default view: only what the category's release types admit. */
const ARTIST_DEFAULT: ArtistDetails = {
  ...ARTIST,
  albums: ARTIST.albums.filter((a) => a.inDefaultView),
}

const ALBUM: AlbumDetails = {
  id: OK_COMPUTER,
  category: 'music',
  title: 'OK Computer',
  artist: 'Radiohead',
  artistId: RADIOHEAD,
  year: 1997,
  releaseDate: '1997-05-21',
  releaseType: 'album',
  secondaryTypes: [],
  trackCount: 2,
  disambiguation: '',
  cover: OK_COMPUTER,
  status: 'new',
  requestedByMe: false,
  requestable: true,
  journeys: [],
  openIn: [],
  label: 'Parlophone',
  labelId: PARLOPHONE,
  tracks: [
    { disc: 1, discTitle: '', position: 1, title: 'Airbag', lengthSeconds: 284 },
    {
      disc: 1,
      discTitle: '',
      position: 2,
      title: 'Paranoid Android',
      lengthSeconds: 383,
      artist: 'Radiohead feat. Someone',
    },
  ],
  tracklistRelease: { date: '1997-05-21', country: 'GB', releaseCount: 3 },
  genres: ['alternative rock'],
  attributions: ARTIST.attributions,
}

const LABEL: LabelDetails = {
  id: PARLOPHONE,
  category: 'music',
  name: 'Parlophone',
  disambiguation: 'UK label',
  labelType: 'Original Production',
  country: 'GB',
  founded: 1896,
  dissolved: null,
  ended: false,
  followable: true,
  albums: [
    {
      id: KID_A,
      title: 'Kid A',
      artist: 'Radiohead',
      artistId: RADIOHEAD,
      year: 2000,
      releaseDate: '2000-10-02',
      releaseType: 'ep',
      cover: KID_A,
      status: 'available',
      requestedByMe: false,
    },
    {
      id: OK_COMPUTER,
      title: 'OK Computer',
      artist: 'Radiohead',
      artistId: RADIOHEAD,
      year: 1997,
      releaseDate: '1997-05-21',
      releaseType: 'album',
      cover: OK_COMPUTER,
      status: 'new',
      requestedByMe: false,
    },
  ],
}

const PODCAST: PodcastDetails = {
  id: '1200361736',
  category: 'podcasts',
  title: 'The Daily',
  author: 'The New York Times',
  poster: 'is1-ssl~Podcasts~daily.jpg',
  genres: ['Daily News', 'News'],
  episodeCount: 2847,
  releaseDate: '2026-12-08',
  explicit: false,
  storeUrl: 'https://podcasts.apple.com/us/podcast/the-daily/id1200361736',
  inLibrary: false,
  status: 'new',
  requestedByMe: false,
  journeys: [],
  requestable: false,
  openIn: [],
  attributions: [{ data: 'podcast_directory', source: 'Apple', url: 'https://podcasts.apple.com' }],
}

type Routes = {
  title?: TitleDetails
  podcast?: PodcastDetails
  album?: AlbumDetails
  label?: LabelDetails
  /** The default view (`/api/v1/artists/{id}`). */
  artist?: ArtistDetails
  /** "Show all" (`?all=true`); a string fails with that error code. */
  artistAll?: ArtistDetails | string
  /** Similar artists; a string fails with that error code, a promise answers late. */
  similar?: TitleCard[] | string | Promise<unknown>
  follows?: Follow[]
  mine?: MyRequest[]
  /** The music release types the admin offers (`/api/v1/discover`). */
  releaseTypes?: ReleaseType[]
  quotas?: MyQuota[]
}

function serve({
  title,
  podcast = PODCAST,
  album = ALBUM,
  label = LABEL,
  artist = ARTIST_DEFAULT,
  artistAll = ARTIST,
  similar = [],
  follows = [],
  mine = [],
  releaseTypes = ['album', 'ep'],
  quotas = [],
}: Routes) {
  api.GET.mockImplementation((path: string, init?: { params?: { query?: { all?: boolean } } }) => {
    switch (path) {
      case '/api/v1/discover':
        return Promise.resolve(
          ok([
            {
              category: 'music',
              kind: 'album',
              enabled: true,
              discoverReady: true,
              requestable: true,
              lists: [],
              providers: [],
              genres: [],
              attributions: [],
              releaseTypes,
            },
          ]),
        )
      case '/api/v1/me/quotas':
        return Promise.resolve(ok({ quotas }))
      case '/api/v1/podcasts/{id}':
        return Promise.resolve(ok(podcast))
      case '/api/v1/follows':
        return Promise.resolve(ok(follows))
      case '/api/v1/requests':
        return Promise.resolve(ok(mine))
      case '/api/v1/albums/{id}':
        return Promise.resolve(ok(album))
      case '/api/v1/labels/{id}':
        return Promise.resolve(ok(label))
      case '/api/v1/artists/{id}':
        if (!init?.params?.query?.all) return Promise.resolve(ok(artist))
        return Promise.resolve(typeof artistAll === 'string' ? fail(artistAll, 503) : ok(artistAll))
      case '/api/v1/artists/{id}/similar':
        if (similar instanceof Promise) return similar
        return Promise.resolve(
          typeof similar === 'string' ? fail(similar, 503) : ok({ artists: similar }),
        )
      case '/api/v1/titles/series/{id}/seasons/{number}':
        return Promise.resolve(
          ok({
            number: 3,
            name: 'Season 3',
            overview: '',
            airDate: '2013-03-31',
            episodes: [
              { number: 1, name: 'Valar Dohaeris', airDate: '2013-03-31', runtimeMinutes: 55 },
            ],
          }),
        )
      default:
        return Promise.resolve(title ? ok(title) : fail('catalog.not_found', 404))
    }
  })
}

let navigate: NavigateFunction | null = null
let location = ''
function Spy() {
  const nav = useNavigate()
  const search = useLocation().search
  useEffect(() => {
    navigate = nav
    location = search
  }, [nav, search])
  return null
}

const MEMBER = { kind: 'member', username: 'cara', displayName: 'Cara' }
const ADMIN_IN_MEMBER_VIEW = { ...MEMBER, switchedFrom: { displayName: 'Ada', totpEnabled: false } }

function host(path: string, me?: unknown) {
  return renderWithProviders(
    <>
      <main>
        <h1>Discover</h1>
      </main>
      <Spy />
      <DetailViewHost />
    </>,
    { path, me },
  )
}

beforeEach(() => {
  api.GET.mockReset()
  api.POST.mockReset()
  api.DELETE.mockReset()
  toast.mockReset()
  toast.error.mockReset()
})

describe('DetailView: movie', () => {
  it('shows the facts, the request card, providers with credit', async () => {
    serve({ title: movie() })
    host('/?title=movie-27205')
    const dialog = await screen.findByRole('dialog', { name: 'Inception' })
    expect(within(dialog).getByText('Your mind is the scene of the crime.')).toBeTruthy()
    expect(within(dialog).getByText('Rated 12')).toBeTruthy()
    expect(within(dialog).getByText('2 h 28 min')).toBeTruthy()
    expect(within(dialog).getByRole('button', { name: 'Request movie' })).toBeTruthy()
    expect(within(dialog).getByText('Netflix')).toBeTruthy()
    expect(within(dialog).getByRole('heading', { name: 'Stream' })).toBeTruthy()
    expect(within(dialog).getByRole('link', { name: 'Data from JustWatch' })).toBeTruthy()
    for (const img of Array.from(dialog.querySelectorAll('img'))) {
      expect(img.getAttribute('src')).toMatch(/^\/api\/v1\/images\//)
    }
    expect(document.title).toContain('Inception')
  })

  it('names the rating plainly and shows TMDB and TVDB IDs to admins only', async () => {
    const ids = { tmdb: 1399, imdb: 'tt0944947', tvdb: 121361 }
    serve({
      title: series({ details: { originalLanguage: 'en', companies: [], externalIds: ids } }),
    })
    host('/?title=series-1399')
    let dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    expect(within(dialog).getByText('Rating')).toBeTruthy()
    expect(within(dialog).queryByText(/TMDB rating/)).toBeNull()
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Details' }))
    let details = within(dialog).getByRole('tabpanel', { name: 'Details' })
    expect(within(details).getByText('IMDb tt0944947')).toBeTruthy()
    expect(within(details).queryByText(/TMDB|TVDB/)).toBeNull()
    cleanup()

    host('/?title=series-1399', ADMIN_IN_MEMBER_VIEW)
    dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Details' }))
    details = within(dialog).getByRole('tabpanel', { name: 'Details' })
    expect(within(details).getByText('TMDB 1399')).toBeTruthy()
    expect(within(details).getByText('TVDB 121361')).toBeTruthy()
    cleanup()

    host('/?title=series-1399', { kind: 'admin', username: 'ada', displayName: 'Ada' })
    dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Details' }))
    details = within(dialog).getByRole('tabpanel', { name: 'Details' })
    expect(within(details).getByText('TMDB 1399')).toBeTruthy()
  })

  it('requests the movie with the one gold button', async () => {
    serve({ title: movie() })
    api.POST.mockResolvedValueOnce(
      ok({ request: myRequest({ kind: 'movie', titleId: '27205', items: [] }), skipped: [] }, 201),
    )
    host('/?title=movie-27205')
    fireEvent.click(await screen.findByRole('button', { name: 'Request movie' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/requests', {
        body: { kind: 'movie', titleId: '27205' },
      }),
    )
    expect(await screen.findByText("Your request waits for your admin's approval.")).toBeTruthy()
  })

  it('shows the cast, not clickable, with the director above', async () => {
    serve({ title: movie() })
    host('/?title=movie-27205')
    const dialog = await screen.findByRole('dialog', { name: 'Inception' })
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Cast' }))
    fireEvent.click(within(dialog).getByRole('tab', { name: 'Cast' }))
    const panel = await within(dialog).findByRole('tabpanel', { name: 'Cast' })
    expect(within(panel).getByText('Emilia Clarke')).toBeTruthy()
    expect(within(panel).getByText('Christopher Nolan')).toBeTruthy()
    expect(within(panel).queryByRole('link')).toBeNull()
  })

  it('says when a requested movie is arriving', async () => {
    serve({ title: movie({ status: 'requested', stage: 'arriving', arrivingIn: 'Jellyfin' }) })
    host('/?title=movie-27205')
    const dialog = await screen.findByRole('dialog', { name: 'Inception' })
    expect(within(dialog).getByText('Arriving in Jellyfin')).toBeTruthy()
  })

  it('makes "Open in" the gold action once it is there, with no dead Request', async () => {
    serve({
      title: movie({
        status: 'available',
        openIn: [{ service: 'jellyfin', name: 'Kino', url: 'https://watch.example.com/x' }],
      }),
    })
    host('/?title=movie-27205')
    const dialog = await screen.findByRole('dialog', { name: 'Inception' })
    expect(within(dialog).queryByRole('button', { name: 'Request movie' })).toBeNull()
    const openIn = within(dialog).getByRole('link', { name: 'Open in Jellyfin' })
    expect(openIn.className).toContain('bg-polaris')
  })

  it('opens it in the app chosen there, with the web page beside it', async () => {
    serve({
      title: movie({
        status: 'available',
        openIn: [
          {
            service: 'jellyfin',
            name: 'Kino',
            url: 'https://watch.example.com/x',
            apps: [{ app: 'infuse', url: 'infuse://movie/27205' }],
          },
        ],
      }),
    })
    host('/?title=movie-27205')
    const dialog = await screen.findByRole('dialog', { name: 'Inception' })
    // Nothing chosen: the web page as ever.
    const web = within(dialog).getByRole('link', { name: 'Open in Jellyfin' })
    expect(web.getAttribute('target')).toBe('_blank')
    expect(within(dialog).queryByRole('link', { name: /In the browser/ })).toBeNull()

    fireEvent.pointerDown(within(dialog).getByRole('button', { name: 'Use another app' }), {
      button: 0,
      ctrlKey: false,
    })
    fireEvent.click(await screen.findByRole('menuitemradio', { name: /Infuse/ }))
    const app = await within(dialog).findByRole('link', { name: 'Open in Infuse' })
    expect(app.getAttribute('href')).toBe('infuse://movie/27205')
    // The same tab: a new one would stay behind empty.
    expect(app.getAttribute('target')).toBeNull()
    expect(
      within(dialog)
        .getByRole('link', { name: /^In the browser/ })
        .getAttribute('href'),
    ).toBe('https://watch.example.com/x')
    localStorage.removeItem('starr.app.watch')
  })
})

describe('DetailView: series', () => {
  it('keeps available seasons out of the choice; gold only after choosing', async () => {
    serve({ title: series() })
    host('/?title=series-1399')
    const dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Seasons' }))
    expect(within(dialog).queryByRole('checkbox', { name: 'Season 1' })).toBeNull()
    expect(within(dialog).getByText('Select the seasons you want to request.')).toBeTruthy()
    expect(within(dialog).queryByRole('button', { name: /^Request \d season/ })).toBeNull()
    fireEvent.click(within(dialog).getByRole('checkbox', { name: 'Season 3' }))
    const request = within(dialog).getByRole('button', { name: 'Request 1 season' })
    expect(request.className).toContain('bg-polaris')
  })

  it('floats the bar over the seasons only while it carries the request', async () => {
    serve({ title: series() })
    host('/?title=series-1399')
    const dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Seasons' }))
    const bar = () => dialog.querySelector<HTMLElement>('[data-selection-bar]')
    expect(bar()?.className).not.toMatch(/(^| )sticky( |$)/)
    fireEvent.click(within(dialog).getByRole('checkbox', { name: 'Season 3' }))
    expect(bar()?.className).toMatch(/(^| )sticky( |$)/)
    expect(
      within(bar() as HTMLElement).getByRole('button', { name: 'Request 1 season' }),
    ).toBeTruthy()
  })

  it('says everything is available instead of a dead button', async () => {
    serve({
      title: series({
        status: 'available',
        seasons: [season(1, 'Season 1', { status: 'available' })],
      }),
    })
    host('/?title=series-1399')
    const dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Seasons' }))
    expect(within(dialog).getByText('Everything is available.')).toBeTruthy()
    expect(within(dialog).queryByRole('checkbox')).toBeNull()
  })

  it('requests seasons and keeps the list where it is', async () => {
    serve({ title: series() })
    api.POST.mockResolvedValueOnce(ok({ request: myRequest(), skipped: [] }, 201))
    host('/?title=series-1399')
    const dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Seasons' }))
    fireEvent.click(within(dialog).getByRole('checkbox', { name: 'Season 3' }))
    fireEvent.click(within(dialog).getByRole('button', { name: 'Request 1 season' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/requests', {
        body: { kind: 'series', titleId: '1399', seasons: [3] },
      }),
    )
    expect(
      await within(dialog).findByText("Your request waits for your admin's approval."),
    ).toBeTruthy()
    expect(within(dialog).getByRole('tabpanel', { name: 'Seasons' })).toBeTruthy()
    expect(within(dialog).getByText('Season 1')).toBeTruthy()
  })

  it.each([
    ['brings it into view, its ring showing', true],
    ['leaves the view where it is without a ring (mouse, touch)', false],
  ])('keeps focus on the bar after a request and %s', async (_, ring) => {
    const scroll = vi.fn()
    HTMLElement.prototype.scrollIntoView = scroll
    // jsdom does not know which device moved the focus.
    const matches = HTMLElement.prototype.matches
    const spy = vi.spyOn(HTMLElement.prototype, 'matches').mockImplementation(function (
      this: HTMLElement,
      selector: string,
    ) {
      return selector === ':focus-visible' ? ring : matches.call(this, selector)
    })
    try {
      serve({ title: series() })
      api.POST.mockResolvedValueOnce(ok({ request: myRequest(), skipped: [] }, 201))
      host('/?title=series-1399')
      const dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
      fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Seasons' }))
      fireEvent.click(within(dialog).getByRole('checkbox', { name: 'Season 3' }))
      const bar = dialog.querySelector<HTMLElement>('[data-selection-bar]')
      const request = within(dialog).getByRole('button', { name: 'Request 1 season' })
      request.focus()
      fireEvent.click(request)
      // The same element keeps focus; once it is no longer stuck to the bottom, it scrolls in.
      await waitFor(() => expect(document.activeElement).toBe(bar))
      await waitFor(() => expect(bar?.className).not.toMatch(/(^| )sticky( |$)/))
      if (ring) expect(scroll).toHaveBeenCalledWith({ block: 'nearest', behavior: 'smooth' })
      else expect(scroll).not.toHaveBeenCalled()
    } finally {
      spy.mockRestore()
      delete (HTMLElement.prototype as { scrollIntoView?: unknown }).scrollIntoView
    }
  })

  it('opens a season’s episodes on demand', async () => {
    serve({ title: series() })
    host('/?title=series-1399')
    const dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Seasons' }))
    const toggle = within(dialog).getByRole('button', { name: 'Episodes of Season 3' })
    expect(toggle.getAttribute('aria-expanded')).toBe('false')
    fireEvent.click(toggle)
    expect(await within(dialog).findByText('Valar Dohaeris')).toBeTruthy()
    expect(toggle.getAttribute('aria-expanded')).toBe('true')
    expect(api.GET).toHaveBeenCalledWith('/api/v1/titles/series/{id}/seasons/{number}', {
      params: { path: { id: '1399', number: 3 } },
    })
  })

  it('opens the place for the episodes while they load, and closes it out of reach', async () => {
    serve({ title: series() })
    const served = api.GET.getMockImplementation()
    let answer: () => void = () => {}
    api.GET.mockImplementation((path: string, init: unknown) =>
      path === '/api/v1/titles/series/{id}/seasons/{number}'
        ? new Promise((resolve) => (answer = () => resolve(served?.(path, init))))
        : served?.(path, init),
    )
    host('/?title=series-1399')
    const dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Seasons' }))
    const toggle = within(dialog).getByRole('button', { name: 'Episodes of Season 3' })
    const place = document.getElementById(toggle.getAttribute('aria-controls') ?? '')
    expect(place?.childElementCount).toBe(0)
    fireEvent.click(toggle)
    const opened = place?.querySelector('.disclosure')
    expect(opened?.hasAttribute('data-moving')).toBe(true)
    expect(opened?.querySelector('[aria-busy]')).toBeTruthy()
    act(() => answer())
    expect(await within(dialog).findByText('Valar Dohaeris')).toBeTruthy()
    // The same place: the content changes inside it, it does not open again.
    expect(place?.querySelector('.disclosure')).toBe(opened)
    fireEvent.click(toggle)
    expect(opened?.hasAttribute('inert')).toBe(true)
    await waitFor(() => expect(place?.childElementCount).toBe(0))
  })

  it('says a season without listed episodes has none, without an error', async () => {
    serve({ title: series() })
    const served = api.GET.getMockImplementation()
    api.GET.mockImplementation((path: string, init: unknown) =>
      path === '/api/v1/titles/series/{id}/seasons/{number}'
        ? Promise.resolve(fail('catalog.not_found', 404))
        : served?.(path, init),
    )
    host('/?title=series-1399')
    const dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Seasons' }))
    fireEvent.click(within(dialog).getByRole('button', { name: 'Episodes of Season 3' }))
    expect(await within(dialog).findByText('No episodes listed yet.')).toBeTruthy()
    expect(within(dialog).queryByRole('alert')).toBeNull()
  })

  it('has one follow switch, off until followed', async () => {
    serve({ title: series() })
    api.POST.mockResolvedValueOnce(ok(FOLLOW, 201))
    host('/?title=series-1399')
    const dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    const switches = await within(dialog).findAllByRole('switch')
    expect(switches).toHaveLength(1)
    const toggle = within(dialog).getByRole('switch', { name: 'Follow new seasons' })
    await waitFor(() => expect((toggle as HTMLButtonElement).disabled).toBe(false))
    fireEvent.click(toggle)
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/follows', {
        body: { kind: 'series', titleId: '1399' },
      }),
    )
  })

  it('hides the follow switch for an ended series nobody follows', async () => {
    serve({ title: series({ seriesStatus: 'Ended' }) })
    host('/?title=series-1399')
    const dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    await waitFor(() => expect(api.GET).toHaveBeenCalledWith('/api/v1/follows'))
    expect(within(dialog).queryByRole('switch')).toBeNull()
  })

  it('softens it for an ended series that is followed', async () => {
    serve({ title: series({ seriesStatus: 'Ended' }), follows: [FOLLOW] })
    host('/?title=series-1399')
    const dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    expect(await within(dialog).findByText(/This series has ended/)).toBeTruthy()
    expect(within(dialog).getByRole('switch').getAttribute('data-state')).toBe('checked')
  })

  it('shows the journey inline and withdraws while it waits', async () => {
    const waiting = {
      steps: [
        { step: 'requested' as const, status: 'done' as const },
        { step: 'awaiting_approval' as const, status: 'current' as const },
        { step: 'ready' as const, status: 'upcoming' as const },
      ],
    }
    serve({
      title: series({ requestedByMe: true, journeys: [{ season: 3, journey: waiting }] }),
      mine: [myRequest()],
    })
    api.POST.mockResolvedValueOnce(ok(myRequest({ state: 'cancelled' })))
    host('/?title=series-1399')
    const dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    const card = within(dialog).getByRole('region', { name: 'Request and status' })
    // No popover: the steps are right there.
    expect(within(card).getByText('Requested')).toBeTruthy()
    expect(within(card).queryByRole('button', { name: /Waiting for approval/ })).toBeNull()
    fireEvent.click(await within(card).findByRole('button', { name: 'Withdraw request' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/requests/{id}/withdraw', {
        params: { path: { id: 9 } },
      }),
    )
  })
})

describe('DetailView: withdraw after the refetch', () => {
  it('says so and keeps focus in the card although the button is gone', async () => {
    const waiting = {
      steps: [
        { step: 'requested' as const, status: 'done' as const },
        { step: 'awaiting_approval' as const, status: 'current' as const },
      ],
    }
    let withdrawn = false
    api.GET.mockImplementation((path: string) => {
      if (path === '/api/v1/follows') return Promise.resolve(ok([]))
      if (path === '/api/v1/requests') return Promise.resolve(ok(withdrawn ? [] : [myRequest()]))
      return Promise.resolve(
        ok(
          withdrawn
            ? series()
            : series({ requestedByMe: true, journeys: [{ season: 3, journey: waiting }] }),
        ),
      )
    })
    api.POST.mockImplementation(() => {
      withdrawn = true
      return Promise.resolve(ok(myRequest({ state: 'cancelled' })))
    })
    toast.mockClear()
    host('/?title=series-1399')
    const dialog = await screen.findByRole('dialog', { name: 'Game of Thrones' })
    const card = within(dialog).getByRole('region', { name: 'Request and status' })
    const button = await within(card).findByRole('button', { name: 'Withdraw request' })
    act(() => button.focus())
    fireEvent.click(button)
    await waitFor(() => expect(toast).toHaveBeenCalledWith('Request withdrawn.'))
    await waitFor(() =>
      expect(within(card).queryByRole('button', { name: 'Withdraw request' })).toBeNull(),
    )
    expect(document.activeElement).toBe(card)
  })
})

describe('DetailView: history', () => {
  it('closes past the views it opened inside, so Back does not reopen it', async () => {
    serve({})
    renderWithProviders(
      <>
        <Spy />
        <PageWithOpener />
        <DetailViewHost />
      </>,
    )
    fireEvent.click(screen.getByRole('button', { name: 'Open artist' }))
    const artist = await screen.findByRole('dialog', { name: 'Radiohead' })
    fireEvent.click(within(artist).getByRole('button', { name: /OK Computer/ }))
    const album = await screen.findByRole('dialog', { name: 'OK Computer' })
    fireEvent.keyDown(album, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    // Back went past both overlay entries: the page the overlay was opened from.
    expect(location).toBe('')
    expect(screen.getByRole('button', { name: 'Open artist' })).toBeTruthy()
  })
})

function PageWithOpener() {
  const { open } = useTitleSheet()
  return (
    <main>
      <h1>Discover</h1>
      <button type="button" onClick={() => open({ kind: 'artist', id: RADIOHEAD })}>
        Open artist
      </button>
    </main>
  )
}

describe('DetailView: music', () => {
  it('shows an album’s tracklist first, its artist as a link, genres with credit', async () => {
    serve({})
    host(`/?title=album-${OK_COMPUTER}`)
    const dialog = await screen.findByRole('dialog', { name: 'OK Computer' })
    const tracks = within(dialog).getByRole('tabpanel', { name: 'Tracks' })
    expect(within(tracks).getByText('Paranoid Android')).toBeTruthy()
    expect(within(tracks).getByText('Radiohead feat. Someone')).toBeTruthy()
    expect(within(tracks).getByText('4 min 44 s')).toBeTruthy()
    expect(within(tracks).getByText('Tracklist of the 1997 release')).toBeTruthy()
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Details' }))
    expect(
      within(dialog).getByRole('link', { name: 'Genres from MusicBrainz (CC BY-NC-SA 3.0)' }),
    ).toBeTruthy()
    fireEvent.click(within(dialog).getAllByRole('button', { name: 'Radiohead' })[0]!)
    await waitFor(() => expect(location).toBe(`?title=artist-${RADIOHEAD}`))
  })

  it('opens a label from the album’s label line', async () => {
    serve({})
    host(`/?title=album-${OK_COMPUTER}`)
    const dialog = await screen.findByRole('dialog', { name: 'OK Computer' })
    fireEvent.click(within(dialog).getAllByRole('button', { name: 'Parlophone' })[0]!)
    await waitFor(() => expect(location).toBe(`?title=label-${PARLOPHONE}`))
  })

  it('keeps a label without an MBID as text', async () => {
    serve({ album: { ...ALBUM, labelId: null } })
    host(`/?title=album-${OK_COMPUTER}`)
    const dialog = await screen.findByRole('dialog', { name: 'OK Computer' })
    expect(within(dialog).getByText('Parlophone')).toBeTruthy()
    expect(within(dialog).queryByRole('button', { name: 'Parlophone' })).toBeNull()
  })

  it('shows a label with its facts and recent releases, nothing to request', async () => {
    serve({})
    host(`/?title=label-${PARLOPHONE}`)
    const dialog = await screen.findByRole('dialog', { name: 'Parlophone' })
    expect(api.GET).toHaveBeenCalledWith('/api/v1/labels/{id}', {
      params: { path: { id: PARLOPHONE } },
    })
    expect(within(dialog).getByText('UK label')).toBeTruthy()
    expect(within(dialog).getAllByText('United Kingdom').length).toBeGreaterThan(0)
    expect(within(dialog).getAllByText('Original production').length).toBeGreaterThan(0)
    expect(within(dialog).getAllByText('since 1896').length).toBeGreaterThan(0)
    expect(
      within(dialog).getByText('Labels can’t be requested. Open a release to request it.'),
    ).toBeTruthy()
    // EPs count too, so nothing about the list speaks of albums only.
    expect(within(dialog).getByRole('tab', { name: 'Releases' })).toBeTruthy()
    expect(within(dialog).getByRole('heading', { name: 'Recent releases' })).toBeTruthy()
    expect(within(dialog).getByText('2 recent releases')).toBeTruthy()
    expect(within(dialog).queryByRole('button', { name: /^Request/ })).toBeNull()
    expect(within(dialog).queryByRole('checkbox')).toBeNull()
    // Newest first as the server sends them, each with its artist; an album opens its view.
    const albums = within(dialog).getAllByRole('button', { name: /Radiohead/ })
    expect(albums.map((b) => b.textContent)).toEqual([
      expect.stringContaining('Kid A'),
      expect.stringContaining('OK Computer'),
    ])
    expect(within(dialog).getByText('Available')).toBeTruthy()
    fireEvent.click(albums[1]!)
    await waitFor(() => expect(location).toBe(`?title=album-${OK_COMPUTER}`))
  })

  it('follows a label from its page', async () => {
    serve({})
    api.POST.mockResolvedValueOnce(
      ok(
        {
          id: 6,
          kind: 'label',
          titleId: PARLOPHONE,
          title: 'Parlophone',
          category: 'music',
          knownThrough: '2026-12-12',
          weeklyCap: 10,
          createdAt: '2026-12-12T12:00:00Z',
        },
        201,
      ),
    )
    host(`/?title=label-${PARLOPHONE}`)
    const dialog = await screen.findByRole('dialog', { name: 'Parlophone' })
    const toggle = await within(dialog).findByRole('switch', {
      name: 'Follow new releases on this label',
    })
    await waitFor(() => expect((toggle as HTMLButtonElement).disabled).toBe(false))
    fireEvent.click(toggle)
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/follows', {
        body: { kind: 'label', titleId: PARLOPHONE, name: 'Parlophone' },
      }),
    )
  })

  it('says how a followed label asks for its releases, and offers no switch without a source', async () => {
    serve({
      follows: [
        {
          id: 6,
          kind: 'label',
          titleId: PARLOPHONE,
          title: 'Parlophone',
          category: 'music',
          knownThrough: '2026-12-12',
          weeklyCap: 10,
          createdAt: '2026-12-12T12:00:00Z',
        },
      ],
    })
    host(`/?title=label-${PARLOPHONE}`)
    const dialog = await screen.findByRole('dialog', { name: 'Parlophone' })
    expect(await within(dialog).findByText(/up to 10 a week/)).toBeTruthy()
    expect(within(dialog).getByRole('switch').getAttribute('data-state')).toBe('checked')
    cleanup()
    serve({ label: { ...LABEL, followable: false } })
    host(`/?title=label-${PARLOPHONE}`)
    const other = await screen.findByRole('dialog', { name: 'Parlophone' })
    await waitFor(() => expect(within(other).getByText('UK label')).toBeTruthy())
    expect(within(other).queryByRole('switch')).toBeNull()
  })

  it('says so when a label has nothing of its own among its recent releases', async () => {
    serve({ label: { ...LABEL, albums: [] } })
    host(`/?title=label-${PARLOPHONE}`)
    const dialog = await screen.findByRole('dialog', { name: 'Parlophone' })
    expect(
      within(dialog).getByText('Nothing to list among the label’s newest releases.'),
    ).toBeTruthy()
  })

  it('follows an artist in one tap: the button flips at once, no toast', async () => {
    serve({})
    // The server answers late: the button has flipped long before.
    let answer: (value: unknown) => void = () => {}
    api.POST.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)))
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    // No switch and no hint paragraph: one button, what it brings beside it.
    expect(within(dialog).queryByRole('switch')).toBeNull()
    const follow = await within(dialog).findByRole('button', {
      name: 'Follow',
      description: 'New albums and EPs, including the last 30 days',
    })
    await waitFor(() => expect((follow as HTMLButtonElement).disabled).toBe(false))
    fireEvent.click(follow)
    // Flipped within 100 ms, while the server has not answered yet.
    expect(
      await within(dialog).findByRole('button', { name: 'Following' }, { timeout: 100 }),
    ).toBeTruthy()
    // Following: what it brings, without the last 30 days a new follow adds.
    expect(within(dialog).getByText('New albums and EPs')).toBeTruthy()
    expect(api.POST).toHaveBeenCalledWith('/api/v1/follows', {
      body: { kind: 'artist', titleId: RADIOHEAD, name: 'Radiohead' },
    })
    const stored: Follow = {
      id: 7,
      kind: 'artist',
      titleId: RADIOHEAD,
      title: 'Radiohead',
      category: 'music',
      knownThrough: '2026-12-14',
      createdAt: '2026-12-14T12:00:00Z',
    }
    serve({ follows: [stored] })
    answer(ok(stored, 201))
    // The follows are read anew once the server answered.
    await waitFor(() =>
      expect(api.GET.mock.calls.filter(([path]) => path === '/api/v1/follows').length).toBe(2),
    )
    expect(within(dialog).getByRole('button', { name: 'Following' })).toBeTruthy()
    expect(toast).not.toHaveBeenCalled()
    expect(toast.error).not.toHaveBeenCalled()

    // The same button unfollows, at once too.
    api.DELETE.mockResolvedValueOnce(ok(undefined, 204))
    serve({})
    fireEvent.click(within(dialog).getByRole('button', { name: 'Following' }))
    expect(
      await within(dialog).findByRole('button', { name: 'Follow' }, { timeout: 100 }),
    ).toBeTruthy()
    await waitFor(() =>
      expect(api.DELETE).toHaveBeenCalledWith('/api/v1/follows/{id}', {
        params: { path: { id: 7 } },
      }),
    )
    expect(toast).not.toHaveBeenCalled()
  })

  describe('similar artists', () => {
    const similarArtist = (
      id: string,
      title: string,
      patch: Partial<TitleCard> = {},
    ): TitleCard => ({
      kind: 'artist',
      id,
      title,
      status: 'new',
      requestedByMe: false,
      journeys: [],
      genres: [],
      ...patch,
    })
    const CLOSE = similarArtist('a0000000-0000-4000-8000-000000000002', 'Close Neighbours')
    const MIDDLE = similarArtist('a0000000-0000-4000-8000-000000000003', 'Middle Ground', {
      status: 'available',
    })

    it('are a row with status, open on a tap and are one tab stop with the follow button', async () => {
      serve({ similar: [CLOSE, MIDDLE] })
      host(`/?title=artist-${RADIOHEAD}`)
      const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
      const row = await within(dialog).findByRole('list', { name: 'Similar artists' })
      expect(within(dialog).getByRole('heading', { name: 'Similar artists' })).toBeTruthy()
      const close = within(row).getByRole('button', { name: 'Close Neighbours' })
      const middle = within(row).getByRole('button', { name: /Available.*Middle Ground/ })
      expect(
        within(row)
          .getAllByRole('button')
          .map((b) => b.tabIndex),
      ).toEqual([0, 0, -1, -1])
      close.focus()
      fireEvent.keyDown(close, { key: 'ArrowRight' })
      expect(document.activeElement).toBe(middle)
      fireEvent.click(middle)
      await waitFor(() => expect(location).toBe(`?title=artist-${MIDDLE.id}`))
    })

    it('move the tab stop along with a click on Follow', async () => {
      serve({ similar: [CLOSE, MIDDLE] })
      host(`/?title=artist-${RADIOHEAD}`)
      const row = await screen.findByRole('list', { name: 'Similar artists' })
      act(() => within(row).getByRole('button', { name: 'Follow: Middle Ground' }).focus())
      expect(
        within(row)
          .getAllByRole('button')
          .map((b) => b.tabIndex),
      ).toEqual([-1, -1, 0, 0])
    })

    it('are followed from the row: the button flips at once', async () => {
      serve({ similar: [CLOSE] })
      api.POST.mockReturnValueOnce(new Promise(() => {}))
      host(`/?title=artist-${RADIOHEAD}`)
      const row = await screen.findByRole('list', { name: 'Similar artists' })
      // The row says once what following brings; each button is described by it.
      const follow = await within(row).findByRole('button', {
        name: 'Follow: Close Neighbours',
        description: 'Follow: New albums and EPs, including the last 30 days',
      })
      await waitFor(() => expect((follow as HTMLButtonElement).disabled).toBe(false))
      fireEvent.click(follow)
      expect(
        await within(row).findByRole(
          'button',
          { name: 'Following: Close Neighbours' },
          { timeout: 100 },
        ),
      ).toBeTruthy()
      expect(api.POST).toHaveBeenCalledWith('/api/v1/follows', {
        body: { kind: 'artist', titleId: CLOSE.id, name: 'Close Neighbours' },
      })
    })

    it.each([
      ['there are none', []],
      ['they cannot be read', 'catalog.unavailable'],
      ['they are still being read', new Promise(() => {})],
    ])('are absent while %s, and the page is as ever', async (_, similar) => {
      serve({ similar })
      host(`/?title=artist-${RADIOHEAD}`)
      const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
      expect(within(dialog).getByRole('heading', { name: 'Discography' })).toBeTruthy()
      await waitFor(() =>
        expect(api.GET.mock.calls.some(([p]) => p === '/api/v1/artists/{id}/similar')).toBe(true),
      )
      await act(async () => {})
      expect(within(dialog).queryByText('Similar artists')).toBeNull()
      expect(within(dialog).queryByRole('alert')).toBeNull()
      expect(toast.error).not.toHaveBeenCalled()
    })
  })

  it('unfollows with the stored follow right after the answer, before the list is read anew', async () => {
    serve({})
    api.POST.mockResolvedValueOnce(
      ok(
        {
          id: 7,
          kind: 'artist',
          titleId: RADIOHEAD,
          title: 'Radiohead',
          category: 'music',
          knownThrough: '2026-12-14',
          createdAt: '2026-12-14T12:00:00Z',
        },
        201,
      ),
    )
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    const follow = await within(dialog).findByRole('button', { name: 'Follow' })
    await waitFor(() => expect((follow as HTMLButtonElement).disabled).toBe(false))
    // Reading the follows anew takes long.
    const served = api.GET.getMockImplementation()
    api.GET.mockImplementation((path: string, init?: unknown) =>
      path === '/api/v1/follows' ? new Promise(() => {}) : served?.(path, init),
    )
    fireEvent.click(follow)
    await waitFor(() => expect(api.POST).toHaveBeenCalled())
    api.DELETE.mockResolvedValueOnce(ok(undefined, 204))
    const following = await within(dialog).findByRole('button', { name: 'Following' })
    await waitFor(() => expect(following.getAttribute('aria-busy')).toBeNull())
    fireEvent.click(following)
    await waitFor(() =>
      expect(api.DELETE).toHaveBeenCalledWith('/api/v1/follows/{id}', {
        params: { path: { id: 7 } },
      }),
    )
  })

  it('turns the button back when the follow fails, and says why', async () => {
    serve({})
    api.POST.mockResolvedValueOnce(fail('requests.category_not_ready', 409))
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    const follow = await within(dialog).findByRole('button', { name: 'Follow' })
    await waitFor(() => expect((follow as HTMLButtonElement).disabled).toBe(false))
    fireEvent.click(follow)
    await waitFor(() => expect(toast.error).toHaveBeenCalled())
    expect(within(dialog).getByRole('button', { name: 'Follow' })).toBeTruthy()
    expect(within(dialog).queryByRole('button', { name: 'Following' })).toBeNull()
  })

  it('says what following brings from the release types the admin offers', async () => {
    serve({ releaseTypes: ['album', 'ep', 'single'] })
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    expect(
      await within(dialog).findByText('New albums, EPs and singles, including the last 30 days'),
    ).toBeTruthy()
  })

  it('shows the artist’s picture in the header, round, and the monogram without one', async () => {
    serve({ artist: { ...ARTIST_DEFAULT, cover: 'deezer:artist-id:399' } })
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    const header = dialog.querySelector('header') as HTMLElement
    const picture = header.querySelector('img') as HTMLImageElement
    expect(picture.getAttribute('src')).toBe('/api/v1/images/deezer/500/artist-id:399')
    expect(picture.closest('[data-image-frame]')?.className).toContain('rounded-full')
    expect(within(header).queryByText('R')).toBeNull()
    // A picture that does not load gives way to the monogram.
    fireEvent.error(picture)
    expect(header.querySelector('img')).toBeNull()
    expect(within(header).getByText('R')).toBeTruthy()
  })

  it('draws the monogram for an artist without any picture', async () => {
    serve({ artist: { ...ARTIST_DEFAULT, cover: null } })
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    const header = dialog.querySelector('header') as HTMLElement
    expect(header.querySelector('img')).toBeNull()
    expect(within(header).getByText('R')).toBeTruthy()
  })

  it('sums up the requested albums on the artist page, linked, instead of their timelines', async () => {
    const waiting = {
      steps: [
        { step: 'requested' as const, status: 'done' as const },
        { step: 'awaiting_approval' as const, status: 'current' as const },
      ],
    }
    serve({
      artist: {
        ...ARTIST_DEFAULT,
        journeys: [
          { album: OK_COMPUTER, albumTitle: 'OK Computer', journey: waiting },
          { album: KID_A, albumTitle: 'Kid A', journey: waiting },
        ],
      },
    })
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    const card = within(dialog).getByRole('region', { name: 'Request and status' })
    expect(within(card).getByText('2 albums requested')).toBeTruthy()
    // No timeline here: it lives on each album's page.
    expect(within(card).queryByText('Requested')).toBeNull()
    fireEvent.click(within(card).getByRole('button', { name: 'Kid A' }))
    expect(await screen.findByRole('dialog', { name: 'OK Computer' })).toBeTruthy()
    expect(api.GET).toHaveBeenCalledWith('/api/v1/albums/{id}', {
      params: { path: { id: KID_A } },
    })
  })

  it('keeps the timeline of an album on the album’s page', async () => {
    const waiting = {
      steps: [
        { step: 'requested' as const, status: 'done' as const },
        { step: 'awaiting_approval' as const, status: 'current' as const },
      ],
    }
    serve({
      album: {
        ...ALBUM,
        status: 'requested',
        requestedByMe: true,
        journeys: [{ album: OK_COMPUTER, albumTitle: 'OK Computer', journey: waiting }],
      },
    })
    host(`/?title=album-${OK_COMPUTER}`)
    const dialog = await screen.findByRole('dialog', { name: 'OK Computer' })
    const card = within(dialog).getByRole('region', { name: 'Request and status' })
    expect(within(card).getByText('Requested')).toBeTruthy()
  })

  it('names every album a withdrawal from an album’s page takes back', async () => {
    const waiting = {
      steps: [
        { step: 'requested' as const, status: 'done' as const },
        { step: 'awaiting_approval' as const, status: 'current' as const },
      ],
    }
    serve({
      album: {
        ...ALBUM,
        status: 'requested',
        requestedByMe: true,
        journeys: [{ album: OK_COMPUTER, albumTitle: 'OK Computer', journey: waiting }],
      },
      mine: [
        myRequest({
          kind: 'artist',
          titleId: RADIOHEAD,
          title: 'Radiohead',
          category: 'music',
          items: [
            {
              album: { id: OK_COMPUTER, title: 'OK Computer' },
              state: 'pending_approval',
              journey: NO_JOURNEY,
            },
            {
              album: { id: KID_A, title: 'Kid A' },
              state: 'pending_approval',
              journey: NO_JOURNEY,
            },
          ],
        }),
      ],
    })
    host(`/?title=album-${OK_COMPUTER}`)
    const dialog = await screen.findByRole('dialog', { name: 'OK Computer' })
    expect(
      await within(dialog).findByRole('button', {
        name: 'Withdraw request for OK Computer, Kid A',
      }),
    ).toBeTruthy()
  })

  it('shows a disambiguation short and muted beside the name, never as a paragraph', async () => {
    serve({
      artist: { ...ARTIST_DEFAULT, disambiguation: 'English rock band' },
      album: { ...ALBUM, disambiguation: 'remastered edition' },
    })
    host(`/?title=artist-${RADIOHEAD}`)
    let dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    let note = within(dialog.querySelector('header') as HTMLElement).getByText('English rock band')
    expect(note.tagName).toBe('SPAN')
    expect(note.className).toContain('text-text-3')
    expect(note.getAttribute('title')).toBe('English rock band')
    // The facts keep it in full.
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Details' }))
    expect(within(dialog).getAllByText('English rock band')).toHaveLength(2)

    act(() => navigate?.(`/?title=album-${OK_COMPUTER}`))
    dialog = await screen.findByRole('dialog', { name: 'OK Computer' })
    note = within(dialog.querySelector('header') as HTMLElement).getByText('remastered edition')
    expect(note.tagName).toBe('SPAN')
    fireEvent.mouseDown(within(dialog).getByRole('tab', { name: 'Details' }))
    const details = within(dialog).getByRole('tabpanel', { name: 'Details' })
    expect(within(details).getByText('remastered edition').tagName).not.toBe('P')
  })

  it('shows no standing hints on an album or artist page that can be requested', async () => {
    serve({})
    host(`/?title=album-${OK_COMPUTER}`)
    const album = await screen.findByRole('dialog', { name: 'OK Computer' })
    expect(within(album).queryByText(/withdraw a request until/)).toBeNull()
    act(() => navigate?.(`/?title=artist-${RADIOHEAD}`))
    const artist = await screen.findByRole('dialog', { name: 'Radiohead' })
    expect(within(artist).queryByText(/Pick albums in the discography/)).toBeNull()
    // Nothing requested, nothing to say: no empty request card beside the discography.
    expect(within(artist).queryByRole('region', { name: 'Request and status' })).toBeNull()
  })

  it('requests an album', async () => {
    serve({})
    api.POST.mockResolvedValueOnce(
      ok({ request: myRequest({ kind: 'artist', titleId: RADIOHEAD, items: [] }), skipped: [] }),
    )
    host(`/?title=album-${OK_COMPUTER}`)
    fireEvent.click(await screen.findByRole('button', { name: 'Request album' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/requests', {
        body: { kind: 'album', titleId: OK_COMPUTER },
      }),
    )
  })

  it('loads the whole discography only when "Show all" is pressed', async () => {
    serve({})
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    // The default view alone: albums and EPs, nothing else asked for.
    expect(api.GET).toHaveBeenCalledWith('/api/v1/artists/{id}', {
      params: { path: { id: RADIOHEAD } },
    })
    expect(api.GET).not.toHaveBeenCalledWith('/api/v1/artists/{id}', {
      params: { path: { id: RADIOHEAD }, query: { all: true } },
    })
    expect(within(dialog).queryByRole('button', { name: /^Live/ })).toBeNull()
    const showAll = within(dialog).getByRole('button', { name: 'Show all' })
    expect(showAll.getAttribute('aria-pressed')).toBe('false')
    fireEvent.click(showAll)
    expect(await within(dialog).findByRole('button', { name: /^Live/ })).toBeTruthy()
    expect(api.GET).toHaveBeenCalledWith('/api/v1/artists/{id}', {
      params: { path: { id: RADIOHEAD }, query: { all: true } },
    })
    const fewer = within(dialog).getByRole('button', { name: 'Show fewer' })
    expect(fewer.getAttribute('aria-pressed')).toBe('true')
    fireEvent.click(fewer)
    expect(within(dialog).queryByRole('button', { name: /^Live/ })).toBeNull()
    expect(within(dialog).getByRole('button', { name: 'Show all' })).toBeTruthy()
  })

  it('counts only the releases the discography shows by default, also after "Show all"', async () => {
    // "Show all" brings a live album outside the release types: it does not count.
    serve({})
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    expect(within(dialog).getByText('2 releases')).toBeTruthy()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Show all' }))
    expect(await within(dialog).findByRole('button', { name: /^Live/ })).toBeTruthy()
    expect(within(dialog).getByText('2 releases')).toBeTruthy()
  })

  it('counts no release a page sent but does not show, as where Deezer stands in', async () => {
    // The whole discography in one go, with nothing more to show: the live album stays hidden.
    serve({ artist: { ...ARTIST, showAll: false } })
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    expect(within(dialog).queryByRole('button', { name: /^Live/ })).toBeNull()
    expect(within(dialog).getByText('2 releases')).toBeTruthy()
  })

  it('keeps the default view when "Show all" fails, with a way to try again', async () => {
    serve({ artistAll: 'catalog.unavailable' })
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Show all' }))
    expect(
      await within(dialog).findByText('The rest of the discography couldn’t be loaded.'),
    ).toBeTruthy()
    // The default view stays.
    expect(within(dialog).getByRole('button', { name: /OK Computer/ })).toBeTruthy()
    serve({})
    fireEvent.click(within(dialog).getByRole('button', { name: 'Try again' }))
    expect(await within(dialog).findByRole('button', { name: /^Live/ })).toBeTruthy()
  })

  it('shows every release at once when the artist has no albums or EPs', async () => {
    // The server sends the whole discography then, none of it in the default view.
    const singles = {
      ...ARTIST,
      albums: [disc(KID_A, 'Creep', { releaseType: 'single', inDefaultView: false })],
    }
    serve({ artist: singles })
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    expect(within(dialog).getByRole('button', { name: /Creep/ })).toBeTruthy()
    expect(within(dialog).getByText('1 release')).toBeTruthy()
    // Nothing more to show or hide.
    expect(within(dialog).queryByRole('button', { name: /Show all|Show fewer/ })).toBeNull()
  })

  it('keeps an artist’s ticks and "Show all" after visiting an album', async () => {
    serve({})
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    fireEvent.click(within(dialog).getByRole('checkbox', { name: 'Choose Kid A' }))
    fireEvent.click(within(dialog).getByRole('button', { name: /Show all/ }))
    expect(within(dialog).getByRole('button', { name: 'Request 1 album' })).toBeTruthy()
    fireEvent.click(within(dialog).getByRole('button', { name: /OK Computer/ }))
    const album = await screen.findByRole('dialog', { name: 'OK Computer' })
    // The tile that had focus is gone with the artist view: the album's first tab takes it.
    await waitFor(() =>
      expect(document.activeElement).toBe(within(album).getByRole('tab', { name: 'Tracks' })),
    )
    act(() => navigate?.(-1))
    const back = await screen.findByRole('dialog', { name: 'Radiohead' })
    expect(
      within(back).getByRole('checkbox', { name: 'Choose Kid A' }).getAttribute('data-state'),
    ).toBe('checked')
    expect(within(back).getByRole('button', { name: 'Show fewer' })).toBeTruthy()
  })
})

describe('DetailView: a whole album list', () => {
  /** An artist with `albums` albums to choose (`Album 1`, …), then `more`. */
  function artistWith(albums: number, more: DiscographyAlbum[] = []): ArtistDetails {
    return {
      ...ARTIST_DEFAULT,
      showAll: false,
      albums: [
        ...Array.from({ length: albums }, (_, i) => disc(`album-${i + 1}`, `Album ${i + 1}`)),
        ...more,
      ],
    }
  }
  const ids = (n: number) => Array.from({ length: n }, (_, i) => `album-${i + 1}`)
  const requested = () =>
    ok({ request: myRequest({ kind: 'artist', titleId: RADIOHEAD, items: [] }), skipped: [] })

  async function openArtist(artist: ArtistDetails, quotas: MyQuota[] = []) {
    serve({ artist, quotas })
    host(`/?title=artist-${RADIOHEAD}`)
    return within(await screen.findByRole('dialog', { name: 'Radiohead' }))
  }

  it('selects and clears one group, leaving out what cannot be chosen', async () => {
    const page = await openArtist(
      artistWith(2, [
        disc('there', 'There already', { status: 'available' }),
        disc('mine', 'Asked for', { status: 'requested', requestedByMe: true }),
        disc('ep-1', 'First EP', { releaseType: 'ep' }),
        disc('ep-2', 'Second EP', { releaseType: 'ep' }),
      ]),
    )
    fireEvent.click(page.getByRole('checkbox', { name: 'Choose First EP' }))
    fireEvent.click(page.getByRole('button', { name: 'Select all: Albums' }))
    expect(page.getByText('3 albums selected')).toBeTruthy()
    fireEvent.click(page.getByRole('button', { name: 'Select none: Albums' }))
    expect(page.getByText('1 album selected')).toBeTruthy()
    expect(page.getByRole('checkbox', { name: 'Choose First EP' }).getAttribute('data-state')).toBe(
      'checked',
    )
  })

  it('offers it only for a group with more than one album to choose', async () => {
    const page = await openArtist(
      artistWith(1, [
        disc('there', 'There already', { status: 'available' }),
        disc('ep-1', 'First EP', { releaseType: 'ep' }),
        disc('ep-2', 'Second EP', { releaseType: 'ep' }),
      ]),
    )
    expect(page.getAllByRole('button', { name: /^Select all/ })).toHaveLength(1)
    expect(page.getByRole('button', { name: 'Select all: EPs' })).toBeTruthy()
  })

  it('offers it to nobody where albums cannot be requested', async () => {
    const page = await openArtist({ ...artistWith(3), requestable: false })
    expect(page.queryByRole('button', { name: /^Select all/ })).toBeNull()
  })

  it('selects only what is shown', async () => {
    const page = await openArtist({
      ...artistWith(2, [disc('hidden', 'Hidden album', { inDefaultView: false })]),
      showAll: true,
    })
    fireEvent.click(page.getByRole('button', { name: 'Select all: Albums' }))
    expect(page.getByRole('button', { name: 'Request 2 albums' })).toBeTruthy()
  })

  it('requests 19 albums at once without asking', async () => {
    const page = await openArtist(artistWith(19))
    api.POST.mockResolvedValueOnce(requested())
    fireEvent.click(page.getByRole('button', { name: 'Select all: Albums' }))
    fireEvent.click(page.getByRole('button', { name: 'Request 19 albums' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/requests', {
        body: { kind: 'artist', titleId: RADIOHEAD, albums: ids(19) },
      }),
    )
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('asks before requesting 20 albums, with the count and what the quota means', async () => {
    const page = await openArtist(artistWith(20), [
      { category: 'music', limit: 5, days: 7, used: 2, requestMode: 'auto', nextFreeAt: null },
    ])
    let answer: (response: ReturnType<typeof requested>) => void = () => {}
    api.POST.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)))
    fireEvent.click(page.getByRole('button', { name: 'Select all: Albums' }))
    const request = page.getByRole('button', { name: 'Request 20 albums' })
    fireEvent.click(request)
    const first = within(await screen.findByRole('alertdialog', { name: 'Request 20 albums?' }))
    expect(first.getByText(/Only 3 albums still fit your allowance/)).toBeTruthy()

    // Cancel asks for nothing and keeps the choice, with focus back on the button.
    fireEvent.click(first.getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(api.POST).not.toHaveBeenCalled()
    await waitFor(() => expect(document.activeElement).toBe(request))

    fireEvent.click(request)
    const again = within(await screen.findByRole('alertdialog'))
    fireEvent.click(again.getByRole('button', { name: 'Request 20 albums' }))
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/requests', {
        body: { kind: 'artist', titleId: RADIOHEAD, albums: ids(20) },
      }),
    )
    expect(api.POST).toHaveBeenCalledTimes(1)
    await waitFor(() => expect(document.activeElement).toBe(request))
    act(() => answer(requested()))
    // The button is gone with the choice: focus waits on the bar, not on the page.
    await waitFor(() =>
      expect(document.activeElement?.hasAttribute('data-selection-bar')).toBe(true),
    )
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })
})

describe('DetailView: podcast', () => {
  it('shows the directory facts and Apple as the one way on, without a request', async () => {
    serve({})
    host('/?title=podcast-1200361736')
    const dialog = await screen.findByRole('dialog', { name: 'The Daily' })
    expect(api.GET).toHaveBeenCalledWith('/api/v1/podcasts/{id}', {
      params: { path: { id: '1200361736' } },
    })
    expect(within(dialog).getAllByText('The New York Times').length).toBeGreaterThan(0)
    expect(within(dialog).getAllByText('2,847 episodes').length).toBeGreaterThan(0)
    expect(within(dialog).getByText('Not in your library.')).toBeTruthy()
    const apple = within(dialog).getByRole('link', { name: 'View in Apple Podcasts' })
    expect(apple.getAttribute('href')).toBe(
      'https://podcasts.apple.com/us/podcast/the-daily/id1200361736',
    )
    expect(apple.className).toContain('bg-polaris')
    // Without a podcast source: nothing to request.
    expect(within(dialog).queryByRole('button', { name: /request/i })).toBeNull()
    expect(
      within(dialog).getByRole('link', {
        name: 'Podcast directory data and artwork from Apple',
      }),
    ).toBeTruthy()
    const cover = dialog.querySelector('img')
    expect(cover?.getAttribute('src')).toBe('/api/v1/images/itunes/500/is1-ssl~Podcasts~daily.jpg')
  })

  it('opens it in the library when Audiobookshelf has it; Apple steps back', async () => {
    serve({
      podcast: {
        ...PODCAST,
        inLibrary: true,
        status: 'available',
        requestable: true,
        openIn: [
          {
            service: 'audiobookshelf',
            name: 'Shelf',
            url: 'https://listen.example.com/item/li_1',
          },
        ],
      },
    })
    host('/?title=podcast-1200361736')
    const dialog = await screen.findByRole('dialog', { name: 'The Daily' })
    expect(within(dialog).getAllByText('Available').length).toBeGreaterThan(0)
    expect(
      within(dialog)
        .getByRole('link', { name: /Open in Audiobookshelf/ })
        .getAttribute('href'),
    ).toBe('https://listen.example.com/item/li_1')
    expect(
      within(dialog).getByRole('link', { name: 'View in Apple Podcasts' }).className,
    ).not.toContain('bg-polaris')
    expect(within(dialog).queryByText('Not in your library.')).toBeNull()
    // In the library: not requested again.
    expect(within(dialog).queryByRole('button', { name: 'Request podcast' })).toBeNull()
  })

  it('requests it with the one gold button; Apple steps back', async () => {
    serve({ podcast: { ...PODCAST, requestable: true } })
    api.POST.mockResolvedValueOnce(
      ok(
        {
          request: myRequest({
            kind: 'podcast',
            titleId: '1200361736',
            title: 'The Daily',
            category: 'podcasts',
            items: [],
          }),
          skipped: [],
        },
        201,
      ),
    )
    host('/?title=podcast-1200361736')
    const dialog = await screen.findByRole('dialog', { name: 'The Daily' })
    const button = within(dialog).getByRole('button', { name: 'Request podcast' })
    expect(button.className).toContain('bg-polaris')
    expect(
      within(dialog).getByRole('link', { name: 'View in Apple Podcasts' }).className,
    ).not.toContain('bg-polaris')
    expect(within(dialog).getByText(/Starr subscribes it in your podcast library/)).toBeTruthy()
    fireEvent.click(button)
    await waitFor(() =>
      expect(api.POST).toHaveBeenCalledWith('/api/v1/requests', {
        body: { kind: 'podcast', titleId: '1200361736' },
      }),
    )
  })

  it('shows the journey and reads "listen" once it is ready', async () => {
    const ready = {
      library: 'Audiobookshelf',
      steps: [
        { step: 'requested' as const, status: 'done' as const },
        { step: 'approved_automatically' as const, status: 'done' as const },
        { step: 'getting_it' as const, status: 'done' as const },
        { step: 'ready' as const, status: 'done' as const },
      ],
    }
    serve({
      podcast: {
        ...PODCAST,
        requestable: true,
        status: 'available',
        requestedByMe: true,
        journeys: [{ journey: ready }],
      },
    })
    host('/?title=podcast-1200361736')
    const dialog = await screen.findByRole('dialog', { name: 'The Daily' })
    const card = within(dialog).getByRole('region', { name: 'Request and status' })
    expect(within(card).getByText('Ready to listen to in Audiobookshelf.')).toBeTruthy()
    expect(within(card).queryByRole('button', { name: 'Request podcast' })).toBeNull()
    // The journey leads: Apple steps back.
    expect(
      within(dialog).getByRole('link', { name: 'View in Apple Podcasts' }).className,
    ).not.toContain('bg-polaris')
  })
})

describe('DetailView: not found', () => {
  it('says so at once for a malformed ?title=', async () => {
    serve({})
    host('/?title=nonsense')
    expect(await screen.findByRole('dialog', { name: "This title isn't here" })).toBeTruthy()
    expect(api.GET).not.toHaveBeenCalled()
  })

  it('says so after one 404, without retrying', async () => {
    serve({})
    host('/?title=movie-999999')
    expect(await screen.findByRole('dialog', { name: "This title isn't here" })).toBeTruthy()
    const calls = api.GET.mock.calls.filter(([path]) => path === '/api/v1/titles/{kind}/{id}')
    expect(calls).toHaveLength(1)
    // Its own button, beside the corner X.
    fireEvent.click(screen.getAllByRole('button', { name: 'Close' }).at(-1)!)
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(location).toBe('')
  })
})

describe('DetailView: music not ready', () => {
  it("says music isn't available right now for an album, without retrying", async () => {
    serve({})
    const base = api.GET.getMockImplementation()!
    api.GET.mockImplementation((path: string, init?: unknown) =>
      path === '/api/v1/albums/{id}'
        ? Promise.resolve(fail('discover.not_ready', 409))
        : base(path, init),
    )
    host(`/?title=album-${OK_COMPUTER}`)
    const dialog = await screen.findByRole('dialog', { name: "Music isn't available right now" })
    expect(within(dialog).getByText('Check back later.')).toBeTruthy()
    expect(within(dialog).queryByText(/title is gone/)).toBeNull()
    const calls = api.GET.mock.calls.filter(([path]) => path === '/api/v1/albums/{id}')
    expect(calls).toHaveLength(1)
  })
})

describe('DetailView: focus', () => {
  function Opener({ data, deepLink = false }: { data: TitleDetails; deepLink?: boolean }) {
    const [ref, setRef] = useState<TitleRef | null>(
      deepLink ? { kind: data.kind, id: data.id } : null,
    )
    return (
      <main>
        <h1>Discover</h1>
        {!deepLink && (
          <button type="button" onClick={() => setRef({ kind: data.kind, id: data.id })}>
            Poster
          </button>
        )}
        <DetailView titleRef={ref} open={ref !== null} onClose={() => setRef(null)} />
      </main>
    )
  }

  it('puts focus on the first tab, and back on the poster after Esc', async () => {
    serve({ title: movie() })
    renderWithProviders(<Opener data={movie()} />)
    const poster = screen.getByRole('button', { name: 'Poster' })
    act(() => poster.focus())
    fireEvent.click(poster)
    const dialog = await screen.findByRole('dialog', { name: 'Inception' })
    await waitFor(() =>
      expect(document.activeElement).toBe(within(dialog).getByRole('tab', { name: 'Overview' })),
    )
    fireEvent.keyDown(dialog, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(document.activeElement).toBe(poster)
  })

  it('focuses the first tab at once when the title is cached', async () => {
    serve({ title: movie() })
    renderWithProviders(<Opener data={movie()} />)
    const poster = screen.getByRole('button', { name: 'Poster' })
    fireEvent.click(poster)
    const dialog = await screen.findByRole('dialog', { name: 'Inception' })
    fireEvent.keyDown(dialog, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    // Open again: the data is in the cache now, the tabs render in the first commit.
    fireEvent.click(poster)
    const again = await screen.findByRole('dialog', { name: 'Inception' })
    await waitFor(() =>
      expect(document.activeElement).toBe(within(again).getByRole('tab', { name: 'Overview' })),
    )
  })

  it('gives focus back to the poster when the title was cached', async () => {
    serve({ title: movie() })
    renderWithProviders(<Opener data={movie()} />)
    const poster = screen.getByRole('button', { name: 'Poster' })
    act(() => poster.focus())
    fireEvent.click(poster)
    fireEvent.keyDown(await screen.findByRole('dialog', { name: 'Inception' }), { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    // The tabs render in the first commit now and take focus before Radix's mount autofocus.
    act(() => poster.focus())
    fireEvent.click(poster)
    fireEvent.keyDown(await screen.findByRole('dialog', { name: 'Inception' }), { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(document.activeElement).toBe(poster)
  })

  it('lands on the page heading after a deep link', async () => {
    serve({ title: movie() })
    renderWithProviders(<Opener data={movie()} deepLink />)
    fireEvent.keyDown(await screen.findByRole('dialog', { name: 'Inception' }), {
      key: 'Escape',
    })
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(document.activeElement).toBe(screen.getByRole('heading', { name: 'Discover' }))
    expectFocusNotOnBody()
  })
})

describe('DetailView: motion (A2)', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
    // @ts-expect-error: jsdom has no view transitions; the tests add and remove one.
    delete document.startViewTransition
  })

  function PosterOpener() {
    const { open } = useTitleSheet()
    return (
      <button type="button" onClick={() => open({ kind: 'movie', id: '27205' })}>
        <img src="/api/v1/images/tmdb/w342/x.jpg" alt="" />
        Poster
      </button>
    )
  }

  function clickPoster() {
    const poster = screen.getByRole('button', { name: 'Poster' })
    act(() => poster.focus())
    fireEvent.click(poster)
    return poster.querySelector('img')
  }

  it('morphs the poster into the cover where view transitions exist', () => {
    mockReducedMotion(false)
    document.startViewTransition = vi.fn() as unknown as typeof document.startViewTransition
    renderWithProviders(<PosterOpener />)
    expect(clickPoster()?.style.getPropertyValue('view-transition-name')).toBe('detail-cover')
  })

  it('morphs the placeholder of a poster that has not loaded yet', () => {
    mockReducedMotion(false)
    document.startViewTransition = vi.fn() as unknown as typeof document.startViewTransition
    function Opener() {
      const { open } = useTitleSheet()
      return (
        <button type="button" onClick={() => open({ kind: 'movie', id: '27205' })}>
          <FramedImage src="/api/v1/images/tmdb/w342/slow.jpg" alt="" />
          Poster
        </button>
      )
    }
    renderWithProviders(<Opener />)
    const img = clickPoster()
    expect(img?.style.getPropertyValue('view-transition-name')).toBe('')
    expect(img?.parentElement?.style.getPropertyValue('view-transition-name')).toBe('detail-cover')
  })

  /** The poster's image is loaded (`there`) or not, then its title opens in the overlay. */
  async function flyIn(there: boolean) {
    mockReducedMotion(false)
    document.startViewTransition = vi.fn() as unknown as typeof document.startViewTransition
    vi.spyOn(HTMLImageElement.prototype, 'complete', 'get').mockReturnValue(there)
    vi.spyOn(HTMLImageElement.prototype, 'naturalWidth', 'get').mockReturnValue(there ? 342 : 0)
    let answer: () => void = () => {}
    serve({ title: movie() })
    const served = api.GET.getMockImplementation()
    api.GET.mockImplementation((path: string, init: unknown) =>
      path === '/api/v1/titles/{kind}/{id}'
        ? new Promise((resolve) => (answer = () => resolve(served?.(path, init))))
        : served?.(path, init),
    )
    function Opener() {
      const { open } = useTitleSheet()
      return (
        <button type="button" onClick={() => open({ kind: 'movie', id: '27205' })}>
          <FramedImage src={`/api/v1/images/tmdb/w342/fly-${there}.jpg`} alt="" />
          Poster
        </button>
      )
    }
    renderWithProviders(
      <>
        <Opener />
        <DetailViewHost />
      </>,
    )
    clickPoster()
    const loading = await screen.findByRole('dialog', { name: 'Loading title…' })
    const target = () => document.querySelector<HTMLElement>('[data-cover-target]')
    const before = target()?.style.getPropertyValue('--flown-cover')
    const flyer = target()?.querySelector('.cover-flyer') ?? null
    await waitFor(() =>
      expect(api.GET).toHaveBeenCalledWith('/api/v1/titles/{kind}/{id}', expect.anything()),
    )
    act(() => answer())
    await waitFor(() => expect(loading.querySelector('header')).toBeTruthy())
    const landed = target()?.querySelector('.cover-flyer') ?? null
    return { before, after: target()?.style.getPropertyValue('--flown-cover'), flyer, landed }
  }

  it('keeps the picture that flew in below the skeleton and the cover until that is loaded', async () => {
    const { before, after, flyer, landed } = await flyIn(true)
    expect(before).toContain('/api/v1/images/tmdb/w342/fly-true.jpg')
    expect(after).toBe(before)
    // What flies is one element from the skeleton to the cover: the browser ends a flight whose
    // element goes, and the title often arrives before it is over.
    expect(flyer).not.toBeNull()
    expect(landed).toBe(flyer)
  })

  it('hands the flight on when a Deezer album opens as MusicBrainz’s', () => {
    mockReducedMotion(false)
    document.startViewTransition = vi.fn() as unknown as typeof document.startViewTransition
    let replace: ReturnType<typeof useTitleSheet>['replace'] = () => {}
    function Opener() {
      const sheet = useTitleSheet()
      useEffect(() => {
        replace = sheet.replace
      })
      return (
        <button type="button" onClick={() => sheet.open({ kind: 'album', id: 'deezer:9000' })}>
          <img src="/api/v1/images/deezer/250/album:1.jpg" alt="" />
          Poster
        </button>
      )
    }
    renderWithProviders(<Opener />)
    clickPoster()
    expect(flownCover('album-deezer:9000')).toContain('album:1.jpg')
    act(() => replace({ kind: 'album', id: RADIOHEAD }))
    expect(flownCover(`album-${RADIOHEAD}`)).toContain('album:1.jpg')
    expect(flownCover('album-deezer:9000')).toBeNull()
  })

  it('has no picture to keep when the poster was not loaded yet', async () => {
    expect(await flyIn(false)).toEqual({
      before: '',
      after: '',
      flyer: null,
      landed: null,
    })
  })

  it('does not move anything with reduced motion', () => {
    mockReducedMotion(true)
    document.startViewTransition = vi.fn() as unknown as typeof document.startViewTransition
    renderWithProviders(<PosterOpener />)
    expect(clickPoster()?.style.getPropertyValue('view-transition-name')).toBe('')
  })
})

describe('DetailView: Deezer titles', () => {
  const DEEZER_ALBUM: AlbumDetails = {
    ...ALBUM,
    id: 'deezer:9000',
    artistId: 'deezer:399',
    cover: null,
    label: 'Placeholder Records',
    labelId: null,
    tracklistRelease: null,
    genres: [],
    attributions: [],
    requestable: false,
    musicbrainzMatch: 'notFound',
    musicbrainzId: null,
  }

  /** Albums by id; everything else as `serve` answers it. */
  function serveAlbums(byId: Record<string, AlbumDetails>) {
    serve({})
    const base = api.GET.getMockImplementation()!
    api.GET.mockImplementation((path: string, init?: { params?: { path?: { id?: string } } }) => {
      const album = path === '/api/v1/albums/{id}' && byId[init?.params?.path?.id ?? '']
      return album ? Promise.resolve(ok(album)) : base(path, init)
    })
  }

  it('opens a Deezer album MusicBrainz knows as the MusicBrainz album, in place', async () => {
    serveAlbums({
      'deezer:9000': { ...DEEZER_ALBUM, musicbrainzMatch: 'found', musicbrainzId: OK_COMPUTER },
      [OK_COMPUTER]: ALBUM,
    })
    host(`/?title=album-deezer:9000`)
    await waitFor(() => expect(location).toBe(`?title=album-${OK_COMPUTER}`))
    const dialog = await screen.findByRole('dialog', { name: 'OK Computer' })
    expect(within(dialog).getByRole('button', { name: 'Request album' })).toBeTruthy()
  })

  it('says a Deezer album MusicBrainz lacks cannot be requested yet, naming no service', async () => {
    serveAlbums({ 'deezer:9000': DEEZER_ALBUM })
    host(`/?title=album-deezer:9000`, MEMBER)
    const dialog = await screen.findByRole('dialog', { name: 'OK Computer' })
    expect(within(dialog).getByText("This album can't be requested yet.")).toBeTruthy()
    expect(within(dialog).queryByText(/MusicBrainz|Lidarr|Deezer/)).toBeNull()
    expect(within(dialog).queryAllByRole('link', { name: /MusicBrainz|Harmony/ })).toEqual([])
    expect(within(dialog).queryByRole('button', { name: 'Request album' })).toBeNull()
    expect(location).toBe('?title=album-deezer:9000')
  })

  it('tells an admin in member view why, and links to adding the album', async () => {
    serveAlbums({ 'deezer:9000': DEEZER_ALBUM })
    host(`/?title=album-deezer:9000`, ADMIN_IN_MEMBER_VIEW)
    const dialog = await screen.findByRole('dialog', { name: 'OK Computer' })
    expect(within(dialog).getByText(/requests go by MusicBrainz/)).toBeTruthy()
    expect(
      within(dialog).getByRole('link', { name: 'Add it to MusicBrainz' }).getAttribute('href'),
    ).toBe('https://musicbrainz.org/release/add')
    expect(
      within(dialog)
        .getByRole('link', { name: 'Import it from Deezer with Harmony' })
        .getAttribute('href'),
    ).toBe(
      'https://harmony.pulsewidth.org.uk/release?url=https%3A%2F%2Fwww.deezer.com%2Falbum%2F9000',
    )
    expect(within(dialog).queryByRole('button', { name: 'Request album' })).toBeNull()
  })

  it('offers a member no MusicBrainz link on a Deezer artist page MusicBrainz lacks', async () => {
    serve({
      artist: {
        ...ARTIST_DEFAULT,
        id: 'deezer:399',
        genres: [],
        attributions: [],
        requestable: false,
        musicbrainzMatch: 'notFound',
        albums: [disc('deezer:9002', 'A Newer Album')],
      },
    })
    host(`/?title=artist-deezer:399`, MEMBER)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    expect(
      within(dialog).getByText('Nothing by this artist can be requested yet. Check back later.'),
    ).toBeTruthy()
    expect(within(dialog).queryByText(/MusicBrainz|Lidarr|Deezer/)).toBeNull()
    expect(within(dialog).queryAllByRole('link', { name: /MusicBrainz/ })).toEqual([])
  })

  it('links an admin in member view to adding a Deezer artist to MusicBrainz', async () => {
    serve({
      artist: {
        ...ARTIST_DEFAULT,
        id: 'deezer:399',
        genres: [],
        attributions: [],
        requestable: false,
        musicbrainzMatch: 'notFound',
        albums: [disc('deezer:9002', 'A Newer Album')],
      },
    })
    host(`/?title=artist-deezer:399`, ADMIN_IN_MEMBER_VIEW)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    expect(
      within(dialog)
        .getByRole('link', { name: 'Add the artist to MusicBrainz' })
        .getAttribute('href'),
    ).toBe('https://musicbrainz.org/artist/create')
  })

  it('shows a mapped album from Deezer while MusicBrainz is down, still requestable', async () => {
    serveAlbums({
      [OK_COMPUTER]: {
        ...ALBUM,
        labelId: null,
        tracklistRelease: null,
        attributions: [],
        fallback: 'musicbrainzUnreachable',
      },
    })
    host(`/?title=album-${OK_COMPUTER}`)
    const dialog = await screen.findByRole('dialog', { name: 'OK Computer' })
    // Members aren't told whose data the page shows.
    expect(within(dialog).queryByText(/Deezer/)).toBeNull()
    expect(within(dialog).getByRole('button', { name: 'Request album' })).toBeTruthy()
  })

  it('offers no request for Deezer albums on an artist page shown from Deezer', async () => {
    serve({
      artist: {
        ...ARTIST_DEFAULT,
        genres: [],
        attributions: [],
        fallback: 'musicbrainzUnreachable',
        albums: [disc(OK_COMPUTER, 'OK Computer'), disc('deezer:9002', 'A Newer Album')],
      },
    })
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    expect(within(dialog).queryByText(/shows Deezer|from Deezer/)).toBeNull()
    expect(within(dialog).getAllByRole('checkbox')).toHaveLength(1)
  })

  it('offers Follow but no album requests on a page from stored data', async () => {
    serve({
      artist: {
        ...ARTIST_DEFAULT,
        genres: [],
        attributions: [],
        showAll: false,
        fallback: 'stored',
      },
    })
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    expect(await within(dialog).findByRole('button', { name: 'Follow' })).toBeTruthy()
    expect(within(dialog).queryAllByRole('checkbox')).toHaveLength(0)
    expect(within(dialog).queryByText('Select the albums you want to request.')).toBeNull()
    expect(
      within(dialog).getByText(
        "Some details can't be loaded right now, so albums can't be requested here yet.",
      ),
    ).toBeTruthy()
  })

  it('says nothing about missing releases on a page from stored data', async () => {
    serve({ artist: { ...ARTIST_DEFAULT, genres: [], albums: [], fallback: 'stored' } })
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    expect(await within(dialog).findByRole('button', { name: 'Follow' })).toBeTruthy()
    expect(within(dialog).queryByText('Nothing to show for this artist yet.')).toBeNull()
    expect(
      within(dialog).getByText(
        "Some details can't be loaded right now, so albums can't be requested here yet.",
      ),
    ).toBeTruthy()
    // No count that reads as the whole discography.
    expect(within(dialog).queryByText('0 releases')).toBeNull()
  })

  it('offers no "Show all" where the page has every album already', async () => {
    serve({ artist: { ...ARTIST_DEFAULT, showAll: false } })
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    expect(within(dialog).queryByRole('button', { name: /Show all/ })).toBeNull()
  })

  it('says why Deezer albums of an artist page cannot be chosen', async () => {
    serve({
      artist: {
        ...ARTIST_DEFAULT,
        genres: [],
        fallback: 'musicbrainzUnreachable',
        albums: [disc('deezer:9002', 'A Newer Album')],
      },
    })
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    const hint = within(dialog).getByText("Some albums can't be requested yet.")
    // Without a button the hint is a quiet line after the albums, not a card over them.
    const bar = hint.closest<HTMLElement>('[data-selection-bar]')
    expect(bar?.className).not.toMatch(/(^| )sticky( |$)/)
  })

  it('floats the bar over the albums only while it carries the request', async () => {
    serve({})
    host(`/?title=artist-${RADIOHEAD}`)
    const dialog = await screen.findByRole('dialog', { name: 'Radiohead' })
    const bar = () => dialog.querySelector<HTMLElement>('[data-selection-bar]')
    expect(bar()?.className).not.toMatch(/(^| )sticky( |$)/)
    fireEvent.click(within(dialog).getByRole('checkbox', { name: 'Choose Kid A' }))
    expect(bar()?.className).toMatch(/(^| )sticky( |$)/)
    expect(
      within(bar() as HTMLElement).getByRole('button', { name: 'Request 1 album' }),
    ).toBeTruthy()
  })

  it('says when MusicBrainz could not be asked, without links, even to an admin', async () => {
    serveAlbums({ 'deezer:9000': { ...DEEZER_ALBUM, musicbrainzMatch: 'unknown' } })
    host(`/?title=album-deezer:9000`, ADMIN_IN_MEMBER_VIEW)
    const dialog = await screen.findByRole('dialog', { name: 'OK Computer' })
    expect(
      within(dialog).getByText(
        "Whether this can be requested can't be checked right now. Try again in a moment.",
      ),
    ).toBeTruthy()
    expect(within(dialog).queryByRole('link', { name: 'Add it to MusicBrainz' })).toBeNull()
  })
})

describe('DetailView: trailer', () => {
  const frames = () => document.querySelectorAll('iframe')
  const place = () => document.querySelector('[data-player-place]')
  const start = () => screen.findByRole('button', { name: 'Trailer YouTube' })
  const end = () => screen.getByRole('button', { name: 'End trailer' })

  it('is a link to YouTube while trailers do not play here', async () => {
    serve({ title: movie() })
    host('/?title=movie-27205')
    const link = await screen.findByRole('link', { name: 'Trailer YouTube' })
    expect(link.getAttribute('href')).toBe('https://www.youtube.com/watch?v=rlR4PJn8b8I')
    expect(link.getAttribute('target')).toBe('_blank')
    expect(link.getAttribute('rel')).toBe('noopener noreferrer')
    expect(screen.queryByRole('button', { name: /Trailer/ })).toBeNull()
    // No place is kept for a player that cannot open.
    expect(place()).toBeNull()
    fireEvent.click(link)
    expect(frames()).toHaveLength(0)
  })

  it('shows nothing about a trailer when there is none', async () => {
    serve({ title: movie({ trailer: null }) })
    host('/?title=movie-27205')
    await screen.findByRole('dialog', { name: 'Inception' })
    expect(screen.queryByText('Trailer')).toBeNull()
    expect(place()).toBeNull()
  })

  it('loads the player only on the tap, and one button starts and ends it', async () => {
    serve({ title: movie({ trailer: trailer(true) }) })
    host('/?title=movie-27205')
    const button = await start()
    expect(place()?.getAttribute('data-player-place')).toBe('closed')
    expect(document.documentElement.innerHTML).not.toContain('youtube')

    button.focus()
    fireEvent.click(button)
    const frame = frames()[0]
    expect(frame.getAttribute('src')).toBe(
      'https://www.youtube-nocookie.com/embed/rlR4PJn8b8I?autoplay=1&playsinline=1&rel=0',
    )
    expect(frame.title).toBe('Trailer: Inception')
    expect(frame.getAttribute('referrerpolicy')).toBe('strict-origin-when-cross-origin')
    expect(frame.getAttribute('allow')).toContain('autoplay')
    expect(place()?.getAttribute('data-player-place')).toBe('open')
    // The way out when YouTube refuses the video.
    const link = screen.getByRole('link', { name: 'YouTube' })
    expect(link.getAttribute('href')).toBe('https://www.youtube.com/watch?v=rlR4PJn8b8I')
    // The same button, still focused, now ends it.
    expect(end()).toBe(button)
    expect(document.activeElement).toBe(button)

    fireEvent.click(end())
    expect(frames()).toHaveLength(0)
    expect(screen.queryByRole('link', { name: 'YouTube' })).toBeNull()
    expect(document.activeElement).toBe(button)
    expect(await start()).toBe(button)
  })

  it('ends with the view and with a change of title', async () => {
    serve({ title: movie({ trailer: trailer(true) }) })
    host('/?title=movie-27205')
    fireEvent.click(await start())
    expect(frames()).toHaveLength(1)
    act(() => void navigate?.('/?title=movie-603'))
    // The other title starts closed.
    await start()
    expect(frames()).toHaveLength(0)

    fireEvent.click(await start())
    expect(frames()).toHaveLength(1)
    fireEvent.click(screen.getByRole('button', { name: 'Close' }))
    expect(frames()).toHaveLength(0)
  })

  it('waits for a tap again after an admin turned it off and on', async () => {
    serve({ title: movie({ trailer: trailer(true) }) })
    const { client } = host('/?title=movie-27205')
    fireEvent.click(await start())
    expect(frames()).toHaveLength(1)
    const read = async (playsHere: boolean) => {
      serve({ title: movie({ trailer: trailer(playsHere) }) })
      await act(() => client.invalidateQueries({ queryKey: ['titles'] }))
    }
    await read(false)
    await screen.findByRole('link', { name: 'Trailer YouTube' })
    expect(frames()).toHaveLength(0)
    await read(true)
    await start()
    expect(frames()).toHaveLength(0)
  })

  it('asks for a reload when the page was loaded before trailers were turned on', async () => {
    serve({ title: movie({ trailer: trailer(true) }) })
    host('/?title=movie-27205')
    fireEvent.click(await start())
    const violation = (effectiveDirective: string) =>
      act(() => {
        document.dispatchEvent(
          Object.assign(new Event('securitypolicyviolation'), { effectiveDirective }),
        )
      })
    violation('img-src')
    expect(frames()).toHaveLength(1)
    violation('frame-src')
    expect(frames()).toHaveLength(0)
    expect(screen.getByRole('alert').textContent).toContain('Reload it')
    expect(screen.getByRole('button', { name: 'Reload' })).toBeTruthy()
    expect(screen.getByRole('link', { name: 'YouTube' })).toBeTruthy()
  })

  it('moves the place only with motion allowed', async () => {
    serve({ title: movie({ trailer: trailer(true) }) })
    host('/?title=movie-27205')
    fireEvent.click(await start())
    const moving = (el: Element | null | undefined) =>
      Array.from(el?.classList ?? []).filter((c) => /transition|animate|duration/.test(c))
    expect(moving(place())).not.toHaveLength(0)
    for (const name of [...moving(place()), ...moving(frames()[0].parentElement)]) {
      expect(name).toMatch(/^motion-safe:/)
    }
  })
})

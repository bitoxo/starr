import { describe, expect, it } from 'vitest'

import type { DiscographyAlbum, TitleCard } from '@/api/discover'

import {
  activeYears,
  defaultReleaseCount,
  discographyGroups,
  groupOf,
  labelTypeKey,
  searchGroups,
  toggleGroup,
} from './music'

function album(patch: Partial<DiscographyAlbum>): DiscographyAlbum {
  return {
    id: 'x',
    title: 'x',
    year: null,
    releaseDate: null,
    releaseType: 'album',
    secondaryTypes: [],
    cover: null,
    inDefaultView: true,
    listens: null,
    status: 'new',
    requestedByMe: false,
    ...patch,
  }
}

function card(kind: TitleCard['kind'], id: string): TitleCard {
  return {
    kind,
    id,
    title: id,
    year: null,
    poster: null,
    status: 'new',
    requestedByMe: false,
    journeys: [],
    genres: [],
  }
}

describe('music helpers', () => {
  it('groups secondary types together, whatever the primary type', () => {
    expect(groupOf(album({}))).toBe('album')
    expect(groupOf(album({ releaseType: 'ep' }))).toBe('ep')
    expect(groupOf(album({ releaseType: 'single' }))).toBe('single')
    expect(groupOf(album({ releaseType: 'broadcast' }))).toBe('other')
    expect(groupOf(album({ releaseType: null }))).toBe('other')
    expect(groupOf(album({ secondaryTypes: ['live'] }))).toBe('secondary')
  })

  it('shows only the default view until "show all", groups in a fixed order', () => {
    const albums = [
      album({ id: 'live', secondaryTypes: ['live'], inDefaultView: false }),
      album({ id: 'ep', releaseType: 'ep' }),
      album({ id: 'lp' }),
    ]
    expect(discographyGroups(albums, false).map(([g]) => g)).toEqual(['album', 'ep'])
    expect(discographyGroups(albums, true).map(([g]) => g)).toEqual(['album', 'ep', 'secondary'])
  })

  it('counts what the discography shows by default, or everything when none of it is', () => {
    const live = album({ id: 'live', secondaryTypes: ['live'], inDefaultView: false })
    expect(
      defaultReleaseCount([album({ id: 'lp' }), album({ id: 'ep', releaseType: 'ep' }), live]),
    ).toBe(2)
    // An artist without any of the release types: the page shows every release by default.
    expect(
      defaultReleaseCount([
        live,
        album({ id: 'single', releaseType: 'single', inDefaultView: false }),
      ]),
    ).toBe(2)
    expect(defaultReleaseCount([])).toBe(0)
  })

  it('orders by listens on request, unknown last in the given order, within each group', () => {
    const albums = [
      album({ id: 'new', listens: null }),
      album({ id: 'ep', releaseType: 'ep', listens: 9 }),
      album({ id: 'mid', listens: 50 }),
      album({ id: 'old-unknown', listens: null }),
      album({ id: 'hit', listens: 900 }),
    ]
    const ids = (order: 'newest' | 'played') =>
      discographyGroups(albums, false, order).map(([g, items]) => [g, items.map((a) => a.id)])
    expect(ids('newest')).toEqual([
      ['album', ['new', 'mid', 'old-unknown', 'hit']],
      ['ep', ['ep']],
    ])
    expect(ids('played')).toEqual([
      ['album', ['hit', 'mid', 'new', 'old-unknown']],
      ['ep', ['ep']],
    ])
    expect(discographyGroups(albums, false)).toEqual(discographyGroups(albums, false, 'newest'))
  })

  it('selects the rest of a group, or none of it once all are chosen, leaving other groups', () => {
    expect(toggleGroup(['a', 'b'], new Set(['ep']))).toEqual(new Set(['ep', 'a', 'b']))
    expect(toggleGroup(['a', 'b'], new Set(['ep', 'a']))).toEqual(new Set(['ep', 'a', 'b']))
    expect(toggleGroup(['a', 'b'], new Set(['ep', 'a', 'b']))).toEqual(new Set(['ep']))
  })

  it('splits search results into movies and series, artists, albums, labels, podcasts', () => {
    const groups = searchGroups([
      card('podcast', 'p'),
      card('label', 'l'),
      card('album', 'a'),
      card('movie', 'm'),
      card('artist', 'r'),
      card('series', 's'),
    ])
    expect(groups.map(([g, items]) => [g, items.map((c) => c.id)])).toEqual([
      ['video', ['m', 's']],
      ['artist', ['r']],
      ['album', ['a']],
      ['label', ['l']],
      ['podcast', ['p']],
    ])
    expect(searchGroups([card('movie', 'm')]).map(([g]) => g)).toEqual(['video'])
  })

  it('names MusicBrainz label types by key, other types as they come', () => {
    expect(labelTypeKey('Original Production')).toBe('originalProduction')
    expect(labelTypeKey('Imprint')).toBe('imprint')
    expect(labelTypeKey('Rights Society')).toBe('rightsSociety')
    expect(labelTypeKey('Something New')).toBeNull()
    expect(labelTypeKey(null)).toBeNull()
  })

  it('tells the years a label was active', () => {
    expect(activeYears({ founded: 1990, dissolved: null, ended: false })).toEqual({
      key: 'since',
      from: 1990,
    })
    expect(activeYears({ founded: 1990, dissolved: 2004, ended: true })).toEqual({
      key: 'range',
      from: 1990,
      to: 2004,
    })
    expect(activeYears({ founded: null, dissolved: null, ended: true })).toEqual({ key: 'ended' })
    expect(activeYears({ founded: null, dissolved: 2004, ended: true })).toEqual({
      key: 'until',
      to: 2004,
    })
    expect(activeYears({ founded: 1990, dissolved: null, ended: true })).toEqual({
      key: 'endedSince',
      from: 1990,
    })
    expect(activeYears({ founded: null, dissolved: null, ended: false })).toBeNull()
  })
})

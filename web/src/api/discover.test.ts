import { describe, expect, it } from 'vitest'

import { coverImage, isDeezerId, isSquare, squareImage } from './categories'
import { listKey, uniqueCards, type TitleCard } from './discover'

function card(kind: TitleCard['kind'], id: number): TitleCard {
  return {
    kind,
    id: String(id),
    title: `${kind} ${id}`,
    status: 'new',
    requestedByMe: false,
    journeys: [],
    genres: [],
  }
}

describe('uniqueCards', () => {
  it('keeps each title once across pages, movie and series apart', () => {
    const pages = [
      { items: [card('movie', 1), card('movie', 2)], next: 2 },
      { items: [card('movie', 2), card('series', 2), card('movie', 3)], next: null },
    ]
    expect(uniqueCards(pages).map((c) => `${c.kind}-${c.id}`)).toEqual([
      'movie-1',
      'movie-2',
      'series-2',
      'movie-3',
    ])
    expect(uniqueCards(undefined)).toEqual([])
  })
})

describe('podcasts', () => {
  it('names the directory chart "Top podcasts" and keeps other lists', () => {
    expect(listKey('podcasts', 'popular')).toBe('discover.lists.top_podcasts')
    expect(listKey('music', 'popular')).toBe('discover.lists.popular')
  })

  it('shows square artwork through the proxy, never from Apple', () => {
    expect(isSquare('podcast')).toBe(true)
    expect(isSquare('movie')).toBe(false)
    expect(squareImage('podcast', 'is1-ssl~a~b.jpg', '250')).toBe(
      '/api/v1/images/itunes/250/is1-ssl~a~b.jpg',
    )
    expect(squareImage('album', 'mbid', '250')).toBe('/api/v1/images/caa/250/mbid')
  })
})

describe('deezer', () => {
  it('serves Deezer covers through the deezer source, never from its CDN', () => {
    const ref = 'deezer:cover:00112233445566778899aabbccddeeff'
    expect(squareImage('album', ref, '250')).toBe(
      '/api/v1/images/deezer/250/cover:00112233445566778899aabbccddeeff',
    )
    // Deezer's largest size is 1000.
    expect(coverImage(ref, '1200')).toBe(
      '/api/v1/images/deezer/1000/cover:00112233445566778899aabbccddeeff',
    )
    expect(coverImage('deezer:artist:0123456789abcdef0123456789abcdef', '500')).toBe(
      '/api/v1/images/deezer/500/artist:0123456789abcdef0123456789abcdef',
    )
    expect(coverImage('1b022e01-4da6-387b-8658-8678046e4cef', '500')).toBe(
      '/api/v1/images/caa/500/1b022e01-4da6-387b-8658-8678046e4cef',
    )
  })

  it('tells Deezer ids from MBIDs', () => {
    expect(isDeezerId('deezer:9000')).toBe(true)
    expect(isDeezerId('deezer:09000')).toBe(false)
    expect(isDeezerId('1b022e01-4da6-387b-8658-8678046e4cef')).toBe(false)
  })
})

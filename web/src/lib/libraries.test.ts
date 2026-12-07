import { describe, expect, it } from 'vitest'

import { libraryAllowed, libraryFits } from './libraries'

describe('libraryFits', () => {
  it('flags a library whose content does not match the category', () => {
    expect(libraryFits('movies', 'books')).toBe(false)
    expect(libraryFits('movies', 'series')).toBe(false)
    expect(libraryFits('music', 'movies')).toBe(false)
    expect(libraryFits('adult', 'music')).toBe(false)
  })

  it('accepts matching and mixed libraries', () => {
    expect(libraryFits('movies', 'movies')).toBe(true)
    expect(libraryFits('series', 'series')).toBe(true)
    expect(libraryFits('music', 'music')).toBe(true)
    expect(libraryFits('adult', 'movies')).toBe(true)
    expect(libraryFits('movies', 'other')).toBe(true)
    expect(libraryFits('podcasts', 'podcasts')).toBe(true)
    expect(libraryFits('audiobooks', 'books')).toBe(true)
  })
})

describe('libraryAllowed', () => {
  it('keeps podcast and book libraries to their category, as the server does', () => {
    expect(libraryAllowed('podcasts', 'podcasts')).toBe(true)
    expect(libraryAllowed('audiobooks', 'books')).toBe(true)
    expect(libraryAllowed('podcasts', 'books')).toBe(false)
    expect(libraryAllowed('podcasts', 'other')).toBe(false)
    expect(libraryAllowed('audiobooks', 'podcasts')).toBe(false)
    expect(libraryAllowed('audiobooks', 'movies')).toBe(false)
    expect(libraryAllowed('music', 'podcasts')).toBe(false)
    // Other categories keep every other type (warned about, not refused).
    expect(libraryAllowed('movies', 'books')).toBe(true)
  })
})

import { renderHook } from '@testing-library/react'
import { describe, expect, it } from 'vitest'

import { onlyAlbum, useJourneyTitle } from './journey'

describe('useJourneyTitle', () => {
  it('starts with what the journey is about', () => {
    const title = renderHook(() => useJourneyTitle()).result.current
    expect(title('Verity', 'movie')).toBe('Verity · Movie')
    expect(title('Dark', 'series')).toBe('Dark · Series')
    expect(title('Dark', 'series', 2)).toBe('Dark · Season 2')
    expect(title('Placeholder', 'podcast')).toBe('Placeholder · Podcast')
    expect(title('Placeholder', 'scene')).toBe('Placeholder · Scene')
    expect(title('OK Computer', 'album')).toBe('OK Computer · Album')
    expect(title('Radiohead', 'artist')).toBe('Radiohead · Artist')
    expect(title('Radiohead', 'artist', null, 'OK Computer')).toBe('OK Computer · Radiohead')
  })
})

describe('onlyAlbum', () => {
  const ok = { id: 'ok', title: 'OK Computer' }

  it('is the album of a request of one album, and nothing else', () => {
    expect(onlyAlbum([{ album: ok }])).toBe(ok)
    expect(onlyAlbum([{ album: ok }, { album: { id: 'pool', title: 'Pool' } }])).toBeNull()
    expect(onlyAlbum([{}])).toBeNull()
    expect(onlyAlbum([])).toBeNull()
  })
})

import { describe, expect, it } from 'vitest'

import { parseArtistLines, starterArtists } from './starterArtists'

const A = 'a74b1b7f-71a5-4011-9441-d0b5e4122711'
const B = '0f0e0d0c-0b0a-4908-8706-050403020100'

describe('parseArtistLines', () => {
  it('reads links and bare IDs, one per line', () => {
    const text = [
      `https://musicbrainz.org/artist/${A}`,
      '',
      `  ${B.toUpperCase()}  `,
      `musicbrainz.org/artist/${A}/releases?page=2`,
      `http://mirror.lan:5000/artist/${B}#top`,
    ].join('\r\n')
    expect(parseArtistLines(text)).toEqual({ ids: [A, B, A, B], invalid: [] })
  })

  it('names every line that is no artist', () => {
    const lines = [
      'Radiohead',
      `https://musicbrainz.org/release-group/${A}`,
      `https://musicbrainz.org/artist/${A}0`,
      `${A} ${B}`,
      'https://musicbrainz.org/artist/',
    ]
    expect(parseArtistLines([...lines, A].join('\n'))).toEqual({ ids: [A], invalid: lines })
  })
})

describe('starterArtists', () => {
  it('collapses artists picked and pasted, keeping the known name', () => {
    expect(starterArtists([{ id: A, name: 'Artist A' }], [A, B, B])).toEqual([
      { id: A, name: 'Artist A' },
      { id: B },
    ])
  })
})

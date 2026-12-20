import { describe, expect, it } from 'vitest'

import type { TitleCard } from '@/api/discover'

import { albumQuery, songQuery, albumsMeant } from './findAlbum'

const WANTED = { title: 'Lorem Ipsum', artist: 'The Placeholders', song: 'Blank Page', songs: 2 }

const card = (id: string, title: string, more: Partial<TitleCard> = {}) =>
  ({ kind: 'album', id, title, artist: 'The Placeholders', ...more }) as TitleCard

describe('albumsMeant', () => {
  it('takes the one hit with the same artist and title, however they are written', () => {
    const others = [
      card('x', 'Lorem'),
      card('y', 'Lorem Ipsum', { artist: 'Someone Else' }),
      card('z', 'Lorem Ipsum', { kind: 'artist' }),
      card('n', 'Lorem Ipsum', { artist: null }),
    ]
    for (const hit of [
      card('a', 'Lorem Ipsum'),
      card('a', 'LOREM-IPSUM!'),
      card('a', 'Lórem Ipsum', { artist: 'Placeholders' }),
      card('a', 'Lorem Ipsum', { artist: 'The Placeholders & Guest' }),
      card('a', 'Lorem Ipsum', { artist: 'The Placeholders feat. Guest' }),
    ]) {
      expect(albumsMeant(WANTED, [...others, hit])).toEqual(['a'])
    }
    expect(albumsMeant(WANTED, others)).toEqual([])
  })

  it('prefers the edition that is meant, and takes another one only when it is the only one', () => {
    const plain = card('a', 'Lorem Ipsum')
    const deluxe = card('b', 'Lorem Ipsum (Deluxe Edition)')
    const remaster = card('c', 'Lorem Ipsum - 2011 Remaster')
    expect(albumsMeant(WANTED, [deluxe, plain])).toEqual(['a'])
    expect(albumsMeant({ ...WANTED, title: deluxe.title }, [deluxe, plain])).toEqual(['b'])
    expect(albumsMeant({ ...WANTED, title: deluxe.title }, [plain])).toEqual(['a'])
    expect(albumsMeant(WANTED, [remaster])).toEqual(['c'])
    expect(albumsMeant(WANTED, [deluxe, remaster])).toEqual(['b', 'c'])
    // Another recording, not another edition.
    for (const note of ['(Live)', '(Acoustic Version)', "(Someone's Version)", '- Live Edition']) {
      expect(albumsMeant(WANTED, [card('d', `Lorem Ipsum ${note}`)])).toEqual([])
    }
    const full = card('e', "Lorem Ipsum (Super Deluxe) [Collector's Edition]")
    expect(albumsMeant(WANTED, [full])).toEqual(['e'])
  })

  it('does not choose between two of the same name, but knows an album from its single', () => {
    const single = card('s', 'Lorem Ipsum', { releaseType: 'single' })
    const album = card('a', 'Lorem Ipsum', { releaseType: 'album' })
    expect(albumsMeant(WANTED, [single, album])).toEqual(['s', 'a'])
    expect(albumsMeant({ ...WANTED, songs: 4 }, [single, album])).toEqual(['a'])
    expect(albumsMeant(WANTED, [album, album])).toEqual(['a'])
  })

  it('tells names without letters apart', () => {
    const wanted = { ...WANTED, title: '???' }
    expect(albumsMeant(wanted, [card('a', '!!!')])).toEqual([])
    expect(albumsMeant(wanted, [card('a', '!!!'), card('b', '???')])).toEqual(['b'])
  })
})

it('searches with the artist and what names the album or the song', () => {
  expect(albumQuery(WANTED)).toBe('The Placeholders Lorem Ipsum')
  for (const title of ['Lorem Ipsum (Expanded Edition)', 'Lorem Ipsum - 2011 Remaster']) {
    expect(albumQuery({ ...WANTED, title })).toBe('The Placeholders Lorem Ipsum')
  }
  expect(albumQuery({ ...WANTED, title: '(Deluxe)' })).toBe('The Placeholders (Deluxe)')
  for (const song of ['Blank Page', 'Blank Page (feat. Guest)', 'Blank Page - Live']) {
    expect(songQuery({ ...WANTED, song })).toBe('The Placeholders Blank Page')
  }
  expect(songQuery({ ...WANTED, song: '(Not) Blank' })).toBe('The Placeholders (Not) Blank')
  expect(albumQuery({ ...WANTED, title: 'x'.repeat(500) })).toHaveLength(200)
})

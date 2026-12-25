import { describe, expect, it } from 'vitest'

import type { HeardArtist } from '@/api/heardArtists'

import {
  presetNames,
  sameArtistAs,
  tickedWith,
  toggled,
  whatFollows,
  withPicks,
} from './followArtists'

const HOUR = 3_600_000

const artist = (name: string, over: Partial<HeardArtist> = {}): HeardArtist => ({
  name,
  msHeard: 10 * HOUR,
  plays: 100,
  lastPlayedAt: '2026-12-01T08:00:00Z',
  state: 'matched',
  mbid: `id-${name}`,
  following: false,
  candidates: [],
  ...over,
})
const open = (name: string) => artist(name, { state: 'open', mbid: null })
const unclear = (name: string) => artist(name, { state: 'choose', mbid: null })

describe('presets', () => {
  const many = Array.from({ length: 60 }, (_, i) =>
    artist(`A${i}`, { msHeard: (60 - i) * 0.25 * HOUR }),
  )

  it('takes the most heard, or everybody from five hours on', () => {
    expect(presetNames(many, 'top25').size).toBe(25)
    expect(presetNames(many, 'top50').size).toBe(50)
    // 15 h, 14.75 h, … 5 h.
    expect(presetNames(many, 'hours').size).toBe(41)
  })

  it('ticks names still being looked up or to be chosen, but nobody who cannot be followed', () => {
    const list = [
      open('Open'),
      unclear('Unclear'),
      artist('Followed', { following: true }),
      artist('Nobody', { state: 'notFound', mbid: null }),
      artist('None', { state: 'dismissed', mbid: null }),
      artist('Sure'),
    ]
    expect([...presetNames(list, 'top25')]).toEqual(['Open', 'Unclear', 'Sure'])
  })
})

describe('ticks', () => {
  it('belong to the artist: two names of one are ticked and unticked together', () => {
    const list = [artist('Ada'), artist('Ada B', { mbid: 'id-Ada' }), artist('Cleo')]
    const ticked = toggled(list, new Set(), 'Ada B')
    expect(tickedWith(list, ticked)).toEqual(new Set(['Ada', 'Ada B']))
    expect(toggled(list, ticked, 'Ada').size).toBe(0)
  })

  it('say under which name an artist is already in the list', () => {
    const list = [artist('Ada'), artist('Ada B', { mbid: 'id-Ada' }), open('Cleo'), open('Dan')]
    expect(sameArtistAs(list)).toEqual(new Map([['Ada B', 'Ada']]))
  })
})

describe('what following does', () => {
  it('counts an artist with two names once, and leaves out who is not known yet', () => {
    const list = [
      artist('Ada'),
      artist('Ada B', { mbid: 'id-Ada' }),
      open('Open'),
      unclear('Unclear'),
      artist('Followed', { following: true }),
      artist('Nobody', { state: 'notFound', mbid: null }),
      artist('Not ticked'),
    ]
    const ticked = new Set(list.map((a) => a.name).filter((name) => name !== 'Not ticked'))
    expect(whatFollows(list, ticked)).toEqual({
      mbids: ['id-Ada'],
      open: 1,
      toChoose: ['Unclear'],
    })
  })
})

describe('picks on their way', () => {
  it('are shown as if stored, and say when the artist is followed under another name', () => {
    const list = [
      artist('Ada', { following: true }),
      unclear('Ada B'),
      unclear('Cleo'),
      artist('Dan'),
    ]
    const picks = [
      { name: 'Ada B', mbid: 'id-Ada' },
      { name: 'Cleo', mbid: 'x' },
      { name: 'Cleo', mbid: null },
    ]
    const shown = withPicks(list, picks)
    expect(shown.map(({ state, following }) => [state, following])).toEqual([
      ['matched', true],
      ['matched', true],
      ['dismissed', false],
      ['matched', false],
    ])
    expect(shown[3]).toBe(list[3])
  })
})

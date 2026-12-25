import i18n from 'i18next'
import { beforeAll, describe, expect, it } from 'vitest'

import type { AlbumDetails, ArtistDetails, LabelDetails, TitleCard } from '@/api/discover'
import { peekOf, SHEET_MIN } from '@/lib/peek'

const t = () => i18n.getFixedT('en', 'member')

beforeAll(async () => {
  await i18n.changeLanguage('en')
})

function card(over: Partial<TitleCard>): TitleCard {
  return {
    kind: 'album',
    id: 'id',
    title: 'Title',
    status: 'new',
    requestedByMe: false,
    journeys: [],
    genres: [],
    ...over,
  }
}

const tracks = (n: number) =>
  Array.from({ length: n }, (_, i) => ({
    disc: 1,
    discTitle: '',
    position: i + 1,
    title: `Track ${i + 1}`,
    lengthSeconds: 200 + i,
  }))

const album = (over: Partial<AlbumDetails> = {}) =>
  ({
    trackCount: 12,
    label: 'Parlophone',
    genres: ['alternative rock', 'art rock', 'electronic', 'experimental'],
    tracks: tracks(12),
    disambiguation: '',
    secondaryTypes: [],
    ...over,
  }) as AlbumDetails

describe('peekOf: facts as a sheet or as chips', () => {
  it('shows three facts or more as the ruled sheet, fewer as chips', () => {
    expect(SHEET_MIN).toBe(3)
    // A label with type, country and years: three facts, the sheet.
    const label = peekOf(
      card({ kind: 'label', labelType: 'Imprint', country: 'GB', year: 1990 }),
      {},
      t(),
    )
    expect(label.facts.map((f) => f.key)).toEqual(['type', 'country', 'active'])
    expect(label.sheet).toBe(true)
    // Only a country: one chip.
    const lone = peekOf(card({ kind: 'label', country: 'GB' }), {}, t())
    expect(lone.facts.map((f) => f.key)).toEqual(['country'])
    expect(lone.sheet).toBe(false)
  })

  it('reads a label as the sheet does: its type by name, country and years active', () => {
    const peek = peekOf(
      card({
        kind: 'label',
        labelType: 'Original Production',
        country: 'GB',
        year: 1990,
        dissolved: 2001,
        ended: true,
      }),
      {},
      t(),
    )
    expect(peek.kicker).toEqual(['Label'])
    expect(peek.facts.map((f) => [f.label, f.value])).toEqual([
      ['Type', 'Original production'],
      ['Country', 'United Kingdom'],
      ['Active', '1990–2001'],
    ])
    // A type MusicBrainz names that Starr has no key for stays as it is spelled.
    const other = peekOf(card({ kind: 'label', labelType: 'Bespoke' }), {}, t())
    expect(other.facts[0]?.value).toBe('Bespoke')
  })

  it('lists what a label released last, EPs too, as releases', () => {
    const albums = [{ title: 'Kid A', artist: 'Radiohead', year: 2000, releaseType: 'ep' }]
    const label = { albums } as unknown as LabelDetails
    const peek = peekOf(card({ kind: 'label' }), { label }, t())
    expect(peek.rowsTitle).toBe('Newest releases')
    expect(peek.rows).toEqual([{ lead: '2000', text: 'Kid A', trail: 'Radiohead' }])
  })

  it('counts a podcast’s episodes and its newest episode from the card', () => {
    const peek = peekOf(
      card({
        kind: 'podcast',
        artist: 'NPR',
        releaseDate: '2026-12-03',
        episodeCount: 240,
        explicit: true,
        genres: ['History'],
      }),
      {},
      t(),
    )
    expect(peek.kicker).toEqual(['Podcast', 'Explicit'])
    expect(peek.subtitle).toBe('NPR')
    expect(peek.facts.map((f) => f.key)).toEqual(['latest', 'episodes', 'genres'])
    expect(peek.sheet).toBe(true)
    expect(peek.facts[1]?.value).toBe('240')
    expect(peek.facts[1]?.data).toBe(true)
    expect(peek.rows).toEqual([])
    // A chart entry knows no count: two facts, chips that read on their own.
    const chart = peekOf(
      card({ kind: 'podcast', releaseDate: '2026-12-03', genres: ['News'] }),
      {},
      t(),
    )
    expect(chart.sheet).toBe(false)
    expect(chart.facts[0]?.chip).toMatch(/^New episode /)
  })
})

describe('peekOf: what each kind shows', () => {
  it('gives an album its type, secondary types and artist above the title', () => {
    const peek = peekOf(
      card({
        kind: 'album',
        artist: 'Radiohead',
        releaseType: 'ep',
        secondaryTypes: ['live'],
        year: 1997,
      }),
      {},
      t(),
    )
    expect(peek.kicker).toEqual(['EP', 'Live'])
    expect(peek.subtitle).toBe('Radiohead')
    // Without cached details: the year only, as a chip; no tracks.
    expect(peek.facts.map((f) => f.key)).toEqual(['released'])
    expect(peek.sheet).toBe(false)
    expect(peek.rows).toEqual([])
  })

  it('adds the first three tracks and the details’ facts when they are cached', () => {
    const peek = peekOf(
      card({ kind: 'album', artist: 'Radiohead', releaseDate: '1997-05-21', year: 1997 }),
      { album: album() },
      t(),
    )
    expect(peek.facts.map((f) => f.key)).toEqual(['released', 'tracks', 'label', 'genres'])
    expect(peek.facts[3]?.value).toBe('alternative rock, art rock, electronic')
    expect(peek.sheet).toBe(true)
    expect(peek.rows.map((r) => r.text)).toEqual(['Track 1', 'Track 2', 'Track 3'])
    expect(peek.rows[0]).toMatchObject({ lead: '01', trail: '3 min 20 s' })
    expect(peek.more).toBe('+ 9 more')
  })

  it('puts an album’s disambiguation beside its artist and still shows the tracks', () => {
    const peek = peekOf(
      card({ kind: 'album', artist: 'Radiohead', overview: 'deluxe edition' }),
      { album: album() },
      t(),
    )
    expect(peek.subtitle).toBe('Radiohead · deluxe edition')
    expect(peek.description).toBeNull()
    expect(peek.rows).toHaveLength(3)
  })

  it('shows a podcast’s description instead of a list', () => {
    const peek = peekOf(card({ kind: 'podcast', overview: 'Stories about machines.' }), {}, t())
    expect(peek.description).toBe('Stories about machines.')
    expect(peek.rows).toEqual([])
  })

  it('words a label’s years as a chip that reads on its own', () => {
    const chip = (over: Partial<TitleCard>) =>
      peekOf(card({ kind: 'label', ...over }), {}, t()).facts.find((f) => f.key === 'active')?.chip
    expect(chip({ year: 1990 })).toBe('Active since 1990')
    expect(chip({ year: 1990, dissolved: 2001, ended: true })).toBe('Active 1990–2001')
    expect(chip({ year: 1990, ended: true })).toBe('founded 1990, closed')
    expect(chip({ ended: true })).toBe('closed')
  })

  it('lists an artist’s newest albums of the default view when they are cached', () => {
    const albums = [
      { title: 'Live in Paris', year: 2024, inDefaultView: false },
      { title: 'A Moon Shaped Pool', year: 2016, inDefaultView: true },
      { title: 'The King of Limbs', year: 2011, inDefaultView: true },
      { title: 'In Rainbows', year: 2007, inDefaultView: true },
      { title: 'Hail to the Thief', year: 2003, inDefaultView: true },
    ]
    const peek = peekOf(
      card({ kind: 'artist', overview: 'English rock band' }),
      { artist: { albums, genres: ['rock'], disambiguation: '' } as unknown as ArtistDetails },
      t(),
    )
    expect(peek.kicker).toEqual(['Artist'])
    // An artist's overview is MusicBrainz's disambiguation: it reads as the subtitle.
    expect(peek.subtitle).toBe('English rock band')
    expect(peek.description).toBeNull()
    expect(peek.rows.map((r) => [r.lead, r.text])).toEqual([
      ['2016', 'A Moon Shaped Pool'],
      ['2011', 'The King of Limbs'],
      ['2007', 'In Rainbows'],
    ])
    expect(peek.facts.map((f) => f.key)).toEqual(['genres'])
    // Not cached: nothing to list, nothing reserved.
    expect(peekOf(card({ kind: 'artist' }), {}, t()).rows).toEqual([])
  })

  it('lists a label’s newest albums with their artists when they are cached', () => {
    const albums = [{ title: 'Ma Fleur', year: 2007, artist: 'The Cinematic Orchestra' }]
    const peek = peekOf(
      card({ kind: 'label', overview: 'London-based label' }),
      { label: { albums } as unknown as LabelDetails },
      t(),
    )
    expect(peek.subtitle).toBe('London-based label')
    expect(peek.rows).toEqual([
      { lead: '2007', text: 'Ma Fleur', trail: 'The Cinematic Orchestra' },
    ])
  })
})

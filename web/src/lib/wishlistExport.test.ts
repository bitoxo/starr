import { afterEach, describe, expect, it } from 'vitest'

import type { WishlistAlbum } from '@/api/requests'

import i18n from 'i18next'

import { loadLanguage } from './language'
import { wishlistCsv, wishlistText } from './wishlistExport'

function album(artist: string, title: string, over: Partial<WishlistAlbum> = {}): WishlistAlbum {
  return {
    id: 1,
    artist,
    title,
    cover: null,
    primaryType: 'album',
    secondaryTypes: [],
    releaseDate: '1997-05-21',
    released: true,
    state: 'submitted',
    since: '2026-11-01T12:00:00Z',
    notRecognised: false,
    needsAttention: false,
    requests: [
      { id: 7, member: { id: 1, username: 'mia', displayName: 'Mia Example' }, otherAlbums: 0 },
    ],
    releaseGroup: 'aaaaaaaa-0000-4000-8000-000000000001',
    musicbrainzUrl: 'https://musicbrainz.org/release-group/aaaaaaaa-0000-4000-8000-000000000001',
    ...over,
  }
}

describe('the wishlist as CSV', () => {
  afterEach(() => i18n.changeLanguage('en'))

  it('has one quoted row per album and no member names', () => {
    const csv = wishlistCsv([
      album('The Placeholders', 'First Light', { secondaryTypes: ['live'] }),
    ])
    expect(csv).toBe(
      '\uFEFF"artist","title","type","release_date","release_group_id","musicbrainz_url","order_id"\r\n' +
        '"The Placeholders","First Light","album + live","1997-05-21","aaaaaaaa-0000-4000-8000-000000000001","https://musicbrainz.org/release-group/aaaaaaaa-0000-4000-8000-000000000001","1"\r\n',
    )
    expect(csv).not.toMatch(/mia/i)
  })

  it('keeps commas, quotes, line breaks and other scripts in their cell', () => {
    const csv = wishlistCsv([
      album('A, B & "C"', 'Line\nbreak'),
      album('椎名林檎', 'Ágætis byrjun'),
    ])
    expect(csv).toContain('"A, B & ""C""","Line\nbreak",')
    expect(csv).toContain('"椎名林檎","Ágætis byrjun",')
  })

  it.each(['=1+1', '+44', '-', '@home', '\tTab', '\rReturn', '=HYPERLINK("x")'])(
    'never lets a spreadsheet run %j',
    (title) => {
      const csv = wishlistCsv([album(title, title)])
      expect(csv).toContain(`\r\n"'${title.replaceAll('"', '""')}","'`)
    },
  )

  it('separates with semicolons where a comma marks decimals', async () => {
    await loadLanguage('de')
    await i18n.changeLanguage('de')
    expect(wishlistCsv([album('A', 'B')])).toContain('\r\n"A";"B";"album";')
  })

  it('stays safe where a spreadsheet splits at the other separator', () => {
    expect(wishlistCsv([album('A;=1+1', 'B,@c\n+1')])).toContain(`"A;'=1+1","B,'@c\n'+1"`)
    expect(wishlistCsv([album('x;"=1+1;y', 'B')])).toContain(`"x;'""=1+1;y"`)
    expect(wishlistCsv([album('Well - so, fine', 'AC/DC')])).toContain('"Well - so, fine","AC/DC"')
  })

  it('leaves unknown values empty and makes up no day', () => {
    const csv = wishlistCsv([
      album('A', 'B', {
        primaryType: null,
        releaseDate: '1997-01-01',
        releaseDatePrecision: 'year',
        releaseGroup: null,
        musicbrainzUrl: null,
      }),
      album('C', 'D', { releaseDate: '1997-05-01', releaseDatePrecision: 'month' }),
      album('E', 'F', { releaseDate: null }),
    ])
    expect(csv).toContain('"A","B","","1997","","","1"\r\n')
    expect(csv).toContain('"C","D","album","1997-05",')
    expect(csv).toContain('"E","F","album","",')
  })
})

describe('the wishlist as text', () => {
  it('has one line per album and no member names', () => {
    const text = wishlistText(
      [
        album('=The Placeholders', 'First\r\nLight'),
        album('A', 'B', { releaseDate: null, releaseGroup: null, musicbrainzUrl: null }),
      ],
      () => 'Album',
    )
    expect(text).toBe(
      '=The Placeholders – First Light (Album, 1997-05-21, aaaaaaaa-0000-4000-8000-000000000001) https://musicbrainz.org/release-group/aaaaaaaa-0000-4000-8000-000000000001\n' +
        'A – B (Album)\n',
    )
    expect(text).not.toMatch(/mia/i)
  })
})

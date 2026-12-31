import type { AdminRequest, WishlistAlbum } from '@/api/requests'

import { formatNumber } from './format'

/*
 * Open albums as a file, one line each, without the members who asked. Built here because the page
 * has everything already.
 */

type Exported = Pick<
  WishlistAlbum,
  | 'id'
  | 'artist'
  | 'title'
  | 'primaryType'
  | 'secondaryTypes'
  | 'releaseDate'
  | 'releaseDatePrecision'
  | 'releaseGroup'
  | 'musicbrainzUrl'
>

const CSV_COLUMNS = [
  'artist',
  'title',
  'type',
  'release_date',
  'release_group_id',
  'musicbrainz_url',
  // Names the folder of files the admin brings for the sorter: own/<order_id>.
  'order_id',
]

/** As much of the date as is known: 1997-05-21, 1997-05 or 1997. */
function releaseDate(album: Exported): string {
  const { releaseDatePrecision: precision } = album
  const length = precision === 'year' ? 4 : precision === 'month' ? 7 : 10
  return album.releaseDate?.slice(0, length) ?? ''
}

/**
 * One cell: always quoted, and never something a spreadsheet would run as a formula (a title may
 * begin with `=`, `+`, `-` or `@`). Nor after a separator inside it: a spreadsheet that expects
 * the other separator splits the row there.
 */
function csvCell(value: string): string {
  const safe = value.replace(/(^|[,;\t\r\n])(?="*[=+\-@\t\r])/g, "$1'")
  return `"${safe.replaceAll('"', '""')}"`
}

/**
 * Where a comma marks decimals, as in German, spreadsheets expect semicolons between the cells
 * and show a file with commas in one column.
 */
function csvSeparator(): string {
  return formatNumber(0.5).includes(',') ? ';' : ','
}

/** Starts with a byte order mark: without it Excel misreads everything but plain Latin letters. */
export function albumsCsv(albums: readonly Exported[]): string {
  const separator = csvSeparator()
  const rows = albums.map((a) => [
    a.artist,
    a.title,
    [a.primaryType, ...a.secondaryTypes].filter(Boolean).join(' + '),
    releaseDate(a),
    a.releaseGroup ?? '',
    a.musicbrainzUrl ?? '',
    String(a.id),
  ])
  return `\uFEFF${[CSV_COLUMNS, ...rows].map((row) => `${row.map(csvCell).join(separator)}\r\n`).join('')}`
}

/** One album per line; `types` names its release types in the admin's language. */
export function albumsText(
  albums: readonly Exported[],
  types: (album: Exported) => string,
): string {
  return albums
    .map((a) => {
      const facts = [types(a), releaseDate(a), a.releaseGroup].filter(Boolean).join(', ')
      const line = [`${a.artist} – ${a.title}`, facts && `(${facts})`, a.musicbrainzUrl]
      return `${line.filter(Boolean).join(' ').replace(/\s+/g, ' ')}\n`
    })
    .join('')
}

/** Hand `content` to the browser as a download called `name`. */
export function saveFile(name: string, type: string, content: string) {
  const url = URL.createObjectURL(new Blob([content], { type: `${type};charset=utf-8` }))
  const link = document.createElement('a')
  link.href = url
  link.download = name
  link.click()
  URL.revokeObjectURL(url)
}

export const contains = (text: string, query: string) =>
  text.toLowerCase().includes(query.trim().toLowerCase())

/** Whether the search finds a request by its title or member, so all of it. */
export const named = (r: AdminRequest, query: string) =>
  [r.title, r.member.displayName, r.member.username].some((v) => contains(v, query))

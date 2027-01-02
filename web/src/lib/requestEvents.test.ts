import { describe, expect, it } from 'vitest'

import type { RequestEvent } from '@/api/requests'
import de from '@/locales/de/admin.json'
import en from '@/locales/en/admin.json'

import { eventActor, eventDetail, sourceName, wereByHand } from './requestEvents'

const event = (detail: string | null, patch: Partial<RequestEvent> = {}): RequestEvent => ({
  at: '2026-11-01T12:00:00Z',
  fromState: 'submitted',
  toState: 'available',
  trigger: 'admin',
  actor: 'mira',
  detail,
  ...patch,
})

/** Every line Starr writes, as it is stored. */
const STORED = [
  '2 attached to running acquisitions',
  'new season of a followed series',
  'new album of a followed artist',
  'new album on a followed label',
  'new scene of a followed performer or studio',
  'an album they had noted as missing',
  'no longer in the library',
  'the title is no longer in Radarr',
  'Lidarr monitors the album, but not its artist, so it does not search for it: turn it on',
  'Radarr does not show the movie as monitored after the write',
  'the source Lidarr was removed from Starr',
  'approval undone',
  'acquisition retried',
  'acquisition restarted by a new approval',
  'monitoring switched on again',
  'the move to Starr was called off',
  '“Night Bus” moved from Lidarr to Starr',
  '3 albums moved from Starr to Lidarr',
  '“Night Bus” marked as arrived by hand',
  '“Night Bus” is wanted again',
  '“Night Bus” is the wrong album, wanted again',
  '“Night Bus” is there with the files an admin put back',
  '“Night Bus” is there with the old files an admin kept',
  '“Night Bus” recognised on Server A without a MusicBrainz ID (“Night Bus” by X, 2017)',
  '“Night Bus” is not the album on Server A (“Night Bus (Live)” by X, 2017)',
  '“Night Bus” is not the album on Server A (“Night Bus (Live)”)',
  '“Night Bus” is asked about again',
  '“Night Bus” is still there, says an admin',
]

describe('what Starr wrote into a history', () => {
  it.each(STORED)('has words in every language: %s', (stored) => {
    const [part, ...more] = eventDetail(event(stored))
    expect(more).toEqual([])
    if (!('line' in part)) throw new Error(`not known: ${stored}`)
    const has = (texts: object) =>
      part.line in texts || (`${part.line}_one` in texts && `${part.line}_other` in texts)
    expect(has(en.requests.event)).toBe(true)
    expect(has(de.requests.event)).toBe(true)
  })

  it('leaves out bare counts', () => {
    expect(eventDetail(event('1 item(s)'))).toEqual([])
    expect(eventDetail(event('4 item(s) cancelled'))).toEqual([])
    expect(eventDetail(event(null))).toEqual([])
  })

  it('tells several lines in one apart', () => {
    const both = eventDetail(
      event('new album of a followed artist; 2 attached to running acquisitions'),
    )
    expect(both).toEqual([
      { line: 'foundAlbum', values: {} },
      { line: 'attached', values: { count: '2' } },
    ])
  })

  it('still knows the words of older rows', () => {
    const same = (old: string, now: string) =>
      expect(eventDetail(event(old))).toEqual(eventDetail(event(now)))
    same('the move to the wishlist was called off', 'the move to Starr was called off')
    same('“Night Bus” put back on the wishlist', '“Night Bus” is wanted again')
    expect(['the wishlist', 'Lidarr', undefined].map(sourceName)).toEqual([
      'Starr',
      'Lidarr',
      undefined,
    ])
  })

  it('takes the title out, also one with quotes', () => {
    expect(eventDetail(event('“A “B” C” moved from Lidarr to Starr'))).toEqual([
      { line: 'moved', values: { title: 'A “B” C', from: 'Lidarr', to: 'Starr' } },
    ])
  })

  it('keeps what people and services wrote', () => {
    for (const text of ['We have that; look again', 'Root folder is missing']) {
      expect(eventDetail(event(text))).toEqual([{ text }])
    }
    const reason = event('approval undone', { toState: 'rejected' })
    expect(eventDetail(reason)).toEqual([{ text: 'approval undone' }])
  })
})

it('knows which steps an album took while the admin alone brings files', () => {
  const events = (...details: (string | null)[]) => details.map((detail) => event(detail))
  const now = { before: true, after: true }
  const then = { before: false, after: false }
  const change = { before: false, after: true }
  expect(wereByHand(events(null, null), true)).toEqual([now, now])
  // Lidarr looked for it before it moved, by whatever name the history calls the source.
  for (const move of [
    '“Night Bus” moved from Lidarr to Starr',
    '3 albums moved from a removed source to the wishlist',
    'the source Lidarr was removed from Starr; “Night Bus” moved from a removed source to Starr',
  ])
    expect(wereByHand(events(null, move, null), true)).toEqual([then, change, now])
  // Failed as its source was removed, then submitted again to Starr.
  const removed = 'the source Lidarr was removed from Starr'
  expect(wereByHand(events(null, removed, 'acquisition retried'), true)).toEqual([
    then,
    change,
    now,
  ])
  // Failed there before; its removal then left no line of its own.
  expect(
    wereByHand(events(null, 'the title is no longer in Lidarr', 'acquisition retried'), true),
  ).toEqual([then, change, now])
  // There and back.
  const back = events(
    null,
    '2 albums moved from Starr to Lidarr',
    null,
    '“A” moved from Lidarr to Starr',
  )
  expect(wereByHand(back, true)).toEqual([now, { before: true, after: false }, then, change])
  expect(wereByHand(back, false)).toEqual([then, then, then, then])
})

it('names people, never jobs', () => {
  expect(eventActor(event(null))).toBe('mira')
  expect(eventActor(event(null, { trigger: 'system', actor: 'requests.submit' }))).toBeNull()
  const removed = event('the source Lidarr was removed from Starr', { actor: 'services' })
  expect(eventActor(removed)).toBeNull()
  expect(eventActor(event(null, { actor: 'services' }))).toBe('services')
})

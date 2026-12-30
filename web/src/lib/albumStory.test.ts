import { describe, expect, it } from 'vitest'

import type { WishlistAlbum } from '@/api/requests'
import { correction, day, decision, delivery, detail, EDITION, file } from '@/test/sorting'

import {
  albumStory,
  type AlbumStory,
  choices,
  requestHistory,
  withoutSorterWords,
} from './albumStory'

const NOW = new Date(day(20))
const FILES = [{ acquisitionId: 5, run: 'r1' }]
const BIN = [
  {
    acquisitionId: 5,
    run: 'r1',
    bin: { files: { count: 9, first: [] }, until: '2026-11-30', same: false },
  },
]
const ITEM = { state: 'available', decision: 'approved' } as const
const listed = (status: string, patch = {}) =>
  ({ report: { status, at: day(9) }, deliveredAt: day(9), ...patch }) as unknown as WishlistAlbum
const kindsTakenBack = (story: AlbumStory) =>
  [...story.takenBack.keys()].map((one) => one.kind).sort()

describe('the headline', () => {
  it('says nothing about an album nothing was decided about', () => {
    expect(albumStory(detail([delivery(1, day(1))]), 5).headline).toBeNull()
  })

  it('leaves out other albums', () => {
    const other = delivery(1, day(1), {
      acquisitionId: 6,
      decisions: [decision('wrong_album', day(1))],
    })
    expect(albumStory(detail([other]), 5).headline).toBeNull()
  })

  it('takes the decision that says most of those about one delivery', () => {
    const story = albumStory(
      detail([
        delivery(1, day(1), {
          decisions: [
            decision('same_track', day(2)),
            decision('several_editions', day(2)),
            decision('replaced_old', day(2)),
          ],
        }),
      ]),
      5,
    )
    expect(story.headline).toMatchObject({ decided: { decision: { kind: 'replaced_old' } } })
  })

  it('says how many were sent back once a usual one came', () => {
    const back = (n: number) =>
      delivery(n, day(n), { place: null, decisions: [decision('wrong_album', day(n, 13))] })
    const story = albumStory(detail([back(1), back(2), delivery(3, day(3))]), 5)
    expect(story.headline).toEqual({ type: 'fitsNow', sentBack: 2 })
  })

  it('puts a word that is still to be done first, then a question', () => {
    const decided = [delivery(1, day(1), { decisions: [decision('several_editions', day(1))] })]
    const open = correction('wrong', day(3), { state: 'open' })
    const report = { status: 'unclear', code: 'too_little', at: day(2) } as const
    expect(albumStory(detail(decided, [open]), 5, report).headline?.type).toBe('pending')
    expect(albumStory(detail(decided), 5, report).headline).toEqual({
      type: 'question',
      code: 'too_little',
    })
  })

  it('shows what the admin said last, not the sorter repeating it', () => {
    const story = albumStory(
      detail(
        [
          delivery(1, day(1), {
            decisions: [decision('several_editions', day(1)), decision('admin_chose', day(4))],
          }),
        ],
        [correction('edition', day(3), { movedAt: day(4) })],
      ),
      5,
    )
    expect(story.headline).toMatchObject({ type: 'corrected', correction: { kind: 'edition' } })
    expect(story.decided.map((d) => d.decision.kind)).toEqual(['several_editions'])
  })

  it('names a word that could not be carried out only while it is the last', () => {
    const refused = correction('wrong', day(3), { state: 'refused', code: 'changed' })
    const before = delivery(1, day(1), { decisions: [decision('several_editions', day(1))] })
    expect(albumStory(detail([before], [refused]), 5).refused).toBe(refused)
    const after = delivery(2, day(5), { decisions: [decision('several_editions', day(5))] })
    expect(albumStory(detail([before, after], [refused]), 5).refused).toBeNull()
  })
})

describe('what was taken back', () => {
  const first = delivery(1, day(1), { decisions: [decision('replaced_old', day(1, 13))] })

  it('is what was decided about the files that were wrong', () => {
    const back = delivery(2, day(2), {
      place: null,
      decisions: [decision('not_better', day(2, 13))],
    })
    const story = albumStory(
      detail([first, back], [correction('wrong', day(3), { movedAt: day(3, 13) })]),
      5,
    )
    expect(kindsTakenBack(story)).toEqual(['replaced_old'])
  })

  it('is nothing while the word is open, was refused, or only asks for better files', () => {
    for (const word of [
      correction('wrong', day(3), { state: 'open' }),
      correction('wrong', day(3), { state: 'refused' }),
      correction('poor', day(3)),
    ]) {
      expect(kindsTakenBack(albumStory(detail([first], [word]), 5))).toEqual([])
    }
  })

  it('stands again once the word itself was undone', () => {
    const wrong = correction('wrong', day(3), { id: '1', movedAt: day(3, 13) })
    const back = correction('put_back', day(4), { id: '2', movedAt: day(4, 13) })
    const again = correction('put_back', day(5), { id: '3', movedAt: day(5, 13) })
    expect(kindsTakenBack(albumStory(detail([first], [wrong, back]), 5))).toEqual(['wrong'])
    expect(kindsTakenBack(albumStory(detail([first], [wrong, back, again]), 5))).toEqual([
      'put_back',
      'replaced_old',
    ])
  })

  it('is why a delivery was set aside that is taken after all', () => {
    const aside = delivery(1, day(1), {
      place: null,
      decisions: [decision('other_length', day(1, 13))],
    })
    const take = correction('take', day(3), { delivery: 1, movedAt: day(3, 13) })
    expect(kindsTakenBack(albumStory(detail([aside], [take]), 5))).toEqual(['other_length'])
  })

  it('is only the choice of the edition when another one is chosen', () => {
    const both = delivery(1, day(1), {
      decisions: [decision('several_editions', day(1)), decision('same_track', day(1))],
    })
    const chose = correction('edition', day(3), { movedAt: day(3, 13) })
    expect(kindsTakenBack(albumStory(detail([both], [chose]), 5))).toEqual(['several_editions'])
  })
})

describe('a delivery that is recorded once more', () => {
  const first = delivery(1, day(1), {
    place: null,
    decisions: [decision('other_length', day(1, 13))],
  })
  const again = { ...first, delivery: 2, decisions: [decision('other_names', day(3, 14))] }
  const take = correction('take', day(3), { delivery: 1, state: 'refused', code: 'other_names' })

  it('is shown and offered once', () => {
    const d = detail([first, again], [take])
    const story = albumStory(d, 5)
    expect(story.deliveries).toHaveLength(1)
    expect(requestHistory([], [story]).filter((e) => e.type === 'brought')).toHaveLength(1)
    const can = choices(story, { ...ITEM, state: 'approved' }, undefined, true, NOW)
    expect(can.take.map((one) => one.delivery)).toEqual([2])
  })

  it('does not hide that taking it was refused', () => {
    expect(albumStory(detail([first, again], [take]), 5).refused).toBe(take)
  })
})

describe('which files a word was about', () => {
  const kinds = (n: number, kind: 'several_editions' | 'replaced_old') =>
    delivery(n, day(n), { decisions: [decision(kind, day(n, 13))] })

  it('follows what was put back', () => {
    const back = correction('put_back', day(3), { id: '1', movedAt: day(3, 13) })
    const chose = correction('edition', day(4), { id: '2', movedAt: day(4, 13) })
    const d = detail([kinds(1, 'several_editions'), kinds(2, 'replaced_old')], [back, chose])
    expect(kindsTakenBack(albumStory(d, 5))).toEqual(['replaced_old', 'several_editions'])
  })

  it('leaves the files in place alone when it answered a question', () => {
    const asked = delivery(2, day(2), { place: null })
    const wrong = correction('wrong', day(3))
    const d = detail([kinds(1, 'several_editions'), asked], [wrong])
    expect(kindsTakenBack(albumStory(d, 5))).toEqual([])
  })
})

describe('what an admin can say', () => {
  const sorted = [delivery(1, day(1), { decisions: [decision('several_editions', day(1))] })]
  const can = (
    d = detail(sorted, [], FILES),
    item: Parameters<typeof choices>[1] = ITEM,
    list?: WishlistAlbum,
    sorter = true,
  ) => choices(albumStory(d, 5, list?.report), item, list, sorter, NOW)

  it('is everything about files the sorter knows', () => {
    expect(can()).toMatchObject({ wait: null, wrong: 'files', poor: true, edition: true })
  })

  it('is nothing for a request that ended or waits for approval', () => {
    expect(can(undefined, { state: 'revoked', decision: 'approved' }).wrong).toBeNull()
    expect(
      can(undefined, { state: 'pending_approval', decision: 'pending_approval' }).wrong,
    ).toBeNull()
  })

  it('waits for a word that is open, but not for the search for better files', () => {
    const open = (kind: string) =>
      detail(sorted, [correction(kind, day(3), { state: 'open' })], FILES)
    expect(can(open('put_back'))).toMatchObject({ wait: 'pending', wrong: null })
    expect(can(open('poor'))).toMatchObject({ wait: null, wrong: 'files', poor: false })
  })

  it('waits while the sorter has files of it', () => {
    expect(can(undefined, ITEM, listed('sorting'))).toMatchObject({ wait: 'atWork', wrong: null })
  })

  it('moves no file without the sorter knowing them', () => {
    expect(can(detail([]))).toMatchObject({ wrong: 'untouched', edition: false })
    expect(can(undefined, ITEM, undefined, false)).toMatchObject({
      wrong: 'untouched',
      edition: false,
      putBack: null,
    })
  })

  it('is only that it is another album while the sorter asks', () => {
    const item = { state: 'approved', decision: 'approved' } as const
    expect(can(undefined, item, listed('unclear'))).toMatchObject({
      wrong: 'question',
      poor: false,
      edition: false,
    })
  })

  it('is nothing before anything came', () => {
    const item = { state: 'approved', decision: 'approved' } as const
    const nothing = listed('searching', { deliveredAt: null })
    expect(can(detail([]), item, nothing)).toMatchObject({ wrong: null, poor: false })
  })

  it('is putting back up to and with the last day', () => {
    const old = albumStory(detail(sorted, [], BIN), 5)
    const at = (iso: string) => choices(old, ITEM, undefined, true, new Date(iso)).putBack
    expect(at('2026-11-30T23:00:00Z')).toEqual({ until: '2026-11-30', files: 9, same: false })
    expect(at('2026-12-01T00:00:00Z')).toBeNull()
  })

  it('says that old files return only if they went for these', () => {
    expect(can(detail(sorted, [], BIN)).oldReturn).toBe(true)
    const moved = [correction('put_back', day(3), { movedAt: day(3) })]
    expect(can(detail(sorted, moved, BIN)).oldReturn).toBe(false)
  })

  it('does not promise old files the bin has no longer', () => {
    const gone = [{ ...BIN[0], bin: { ...BIN[0]!.bin, until: '2026-11-19' } }] as typeof BIN
    expect(can(detail(sorted, [], gone)).oldReturn).toBe(false)
  })

  it('knows that files went for a delivery that was taken after all', () => {
    const take = [correction('take', day(3), { delivery: 1, movedAt: day(3) })]
    expect(can(detail(sorted, take, BIN)).oldReturn).toBe(true)
  })

  it('is possible for a delivery without a sorter, and nothing until that is known', () => {
    const item = { state: 'approved', decision: 'approved' } as const
    const d = detail([])
    expect(can(d, item, listed('delivered'), false)).toMatchObject({ wrong: 'untouched' })
    const story = albumStory(d, 5)
    expect(choices(story, ITEM, undefined, undefined, NOW).wrong).toBeNull()
  })

  describe('taking what was set aside', () => {
    const aside = (patch = {}, why = decision('other_length', day(2))) =>
      can(
        detail(
          [...sorted, delivery(2, day(2), { place: null, decisions: [why], ...patch })],
          [],
          FILES,
        ),
      ).take.length

    it('is offered while it can fit', () => {
      expect(aside()).toBe(1)
      expect(aside({}, decision('damaged', day(2)))).toBe(0)
      expect(aside({}, decision('other_length', day(2), { edition: null }))).toBe(0)
      expect(aside({}, decision('other_length', day(2), { edition: { ...EDITION, fit: 0 } }))).toBe(
        0,
      )
      expect(aside({ place: 'music' })).toBe(0)
      expect(aside({ service: null })).toBe(0)
    })

    it('needs the whole album where old files were kept', () => {
      const kept = (fit: number) =>
        decision('kept_old', day(2), { reason: 'worse', edition: { ...EDITION, fit } })
      expect(aside({}, kept(12))).toBe(1)
      expect(aside({}, kept(11))).toBe(0)
    })

    it('needs every file on record', () => {
      expect(aside({ delivered: { count: 2, own: false, files: [file()] } })).toBe(0)
      expect(aside({ delivered: { count: 1, own: false, files: [file({ audio: null })] } })).toBe(0)
    })

    it('ends after four weeks', () => {
      expect(aside({}, decision('other_length', '2026-10-20T12:00:00Z'))).toBe(0)
    })
  })
})

describe('the history', () => {
  it('puts all in order of time and leaves out what the admin’s word says better', () => {
    const at = day(3)
    const event = (when: string, patch = {}) => ({
      at: when,
      fromState: 'available' as const,
      toState: 'approved' as const,
      trigger: 'admin' as const,
      detail: 'is the wrong album, wanted again',
      ...patch,
    })
    const d = detail(
      [delivery(1, day(1), { decisions: [decision('several_editions', day(2))] })],
      [correction('wrong', at)],
    )
    const events = [
      event(at),
      event(at, { toState: 'available' }),
      event(day(4), { detail: 'other' }),
    ] as Parameters<typeof requestHistory>[0]
    const all = requestHistory(events, [albumStory(d, 5)])
    expect(all.map((e) => e.type)).toEqual(['brought', 'decided', 'event', 'said', 'event'])
    expect(all[2]).toMatchObject({ event: { detail: null } })
    expect(all[4]).toMatchObject({ event: { detail: 'other' } })
    expect(all[1]).toMatchObject({ takenBack: { kind: 'wrong' } })
  })
})

it('keeps a service’s words in the journey, not the sorter’s', () => {
  const item = (status: string) =>
    ({ journey: { steps: [{ detail: 'words', reported: { status, at: day(1) } }] } }) as never
  const [sorter, service] = withoutSorterWords([item('unclear'), item('failed')])
  expect(sorter?.journey.steps[0]?.detail).toBeNull()
  expect(service?.journey.steps[0]?.detail).toBe('words')
})

import { describe, expect, it } from 'vitest'

import type { WishlistAlbum } from '@/api/requests'
import {
  correction,
  day,
  decision,
  delivery,
  detail,
  EDITION,
  file,
  question,
} from '@/test/sorting'

import {
  albumStory,
  type AlbumStory,
  choices,
  isLookedFor,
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
    expect(albumStory(detail(decided, [open], [], report), 5).headline?.type).toBe('pending')
    expect(albumStory(detail(decided, [], [], report), 5).headline).toEqual({
      type: 'question',
      code: 'too_little',
    })
  })

  it('asks about a delivery an admin wants after all, and while it is tried again', () => {
    const take = correction('take', day(3), { state: 'open', delivery: 1 })
    const asks = { status: 'unclear', code: 'unknown_files', at: day(4) } as const
    expect(albumStory(detail([], [take], [], asks), 5).headline?.type).toBe('question')
    expect(albumStory(detail([], [take]), 5).headline?.type).toBe('pending')
    const tries = { status: 'sorting', code: 'too_little', at: day(4) } as const
    const story = albumStory(detail([], [], [], tries, question({ code: 'too_little' })), 5)
    expect(story.headline).toEqual({ type: 'question', code: 'too_little' })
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

describe('an album is looked for', () => {
  const open = { state: 'in_progress', decision: 'approved' } as const
  it.each([
    [undefined, true],
    ['not_found', true],
    ['searching', true],
    ['downloading', false],
    ['delivered', false],
    ['sorting', false],
    ['unclear', false],
    ['sorted', false],
  ] as const)('with the report %s: %s', (status, looked) => {
    expect(isLookedFor(open, status && { status })).toBe(looked)
  })
  it('not once it is there or nobody wants it', () => {
    expect(isLookedFor(ITEM)).toBe(false)
    expect(isLookedFor({ ...open, state: 'cancelled' })).toBe(false)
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
      detail(
        [{ ...first, place: 'bin' }, back],
        [correction('wrong', day(3), { movedAt: day(3, 13) })],
      ),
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
    const can = choices(story, { ...ITEM, state: 'approved' }, {}, true, NOW)
    expect(can.take.map((one) => one.delivery)).toEqual([2])
  })

  it('is taken under the number that has the decision', () => {
    const asked = { ...first, delivery: 2, decisions: [] }
    const story = albumStory(detail([first, asked]), 5)
    const offered = (one: AlbumStory) =>
      choices(one, ITEM, {}, true, NOW).take.map((d) => d.delivery)
    expect(offered(story)).toEqual([1])
    const wrong = { ...asked, refused: 'wrong' }
    expect(offered(albumStory(detail([first, wrong]), 5))).toEqual([])
  })

  it('does not hide that taking it was refused', () => {
    expect(albumStory(detail([first, again], [take]), 5).refused).toBe(take)
  })
})

describe('which files a word was about', () => {
  const kinds = (n: number, kind: Parameters<typeof decision>[0]) =>
    delivery(n, day(n), { decisions: [decision(kind, day(n, 13))] })

  const move = (kind: string, n: number, patch = {}) =>
    correction(kind, day(n), { id: `${n}`, movedAt: day(n, 13), ...patch })
  const struck = (...all: Parameters<typeof detail>) =>
    kindsTakenBack(albumStory(detail(...all), 5))

  it('is not known any more once files returned that were taken back', () => {
    const d1 = kinds(1, 'several_editions')
    expect(
      struck(
        [d1, { ...kinds(3, 'by_number'), place: 'bin' }],
        [move('wrong', 2), move('put_back', 4)],
      ),
    ).toEqual(['by_number'])
  })

  it('is open after every putting back, also with a question in between', () => {
    const d1 = kinds(1, 'several_editions')
    const asked = delivery(3, day(3), { place: null })
    expect(struck([d1, asked], [move('edition', 2), move('put_back', 4)])).toEqual([])
    const back = [move('wrong', 2), move('put_back', 2, { movedAt: day(2, 14) })]
    expect(struck([d1, asked], back)).toEqual(['wrong'])
    expect(struck([d1, asked], [...back, move('put_back', 4)])).toEqual([])
  })

  it('is not one that is there now', () => {
    const there = kinds(1, 'several_editions')
    expect(struck([there], [move('put_back', 3)])).toEqual([])
    expect(struck([{ ...there, place: 'bin' }], [move('put_back', 3)])).toEqual([
      'several_editions',
    ])
  })

  it('stay there if they could not be moved', () => {
    const kept = { count: 1, first: ['01 - One.flac'] }
    expect(struck([kinds(1, 'several_editions')], [move('wrong', 2, { kept })])).toEqual([])
  })

  it('is not the one an answer was sorted after', () => {
    const answered = delivery(2, day(2), { decisions: [decision('admin_chose', day(2, 13))] })
    expect(struck([kinds(1, 'several_editions'), answered], [move('put_back', 3)])).toEqual([])
  })

  it('is told by when files were sorted, not by when they came', () => {
    const late = delivery(2, day(2), { settledAt: day(4) })
    expect(struck([kinds(1, 'several_editions'), late], [move('wrong', 5)])).toEqual([])
  })

  it('leaves the files in place alone when it answered a question', () => {
    const asked = delivery(2, day(2), { place: null })
    const wrong = correction('wrong', day(3))
    const d = detail([kinds(1, 'several_editions'), asked], [wrong])
    expect(kindsTakenBack(albumStory(d, 5))).toEqual([])
  })
})

/** The folder and the bin as the sorter keeps them, and what the server would tell of it. */
function played(random: () => number, steps: number) {
  type Files = { deliveries: number[]; edition: number }
  type Bin = { files: Files; refused: boolean; same: boolean; under: Bin | null }
  let folder = null as Files | null
  let bin = null as Bin | null
  const deliveries: ReturnType<typeof delivery>[] = []
  const corrections: ReturnType<typeof correction>[] = []
  /** The folder around each correction. */
  const seen = new Map<string, { before: Files | null; after: Files | null }>()
  const pick = <V>(all: V[]) => all[Math.floor(random() * all.length)] as V
  const at = (step: number) => new Date(Date.parse(day(1)) + step * 60_000).toISOString()

  const sort = (step: number, patch: Parameters<typeof delivery>[2] = {}) => {
    const number = deliveries.length + 1
    const old = folder as Files | null
    // New files take the place of those there, or only add tracks that were missing.
    const adds = !!old && !patch.broughtAt && random() < 0.3
    const gone = adds ? null : old
    const kinds = pick<Parameters<typeof decision>[0][]>([
      [],
      ['several_editions'],
      ['admin_chose'],
      ['by_number'],
    ])
    deliveries.push(
      delivery(number, at(step - random() * 2), {
        delivered: { count: 1, own: false, files: [file({ audio: `a${number}` })] },
        settledAt: at(step),
        decisions: kinds.map((kind) => decision(kind, at(step))),
        ...patch,
      }),
    )
    if (gone) bin = { files: gone, refused: false, same: false, under: null }
    folder = adds
      ? { ...old, deliveries: [...old.deliveries, number] }
      : { deliveries: [number], edition: 0 }
  }
  for (let step = 1; step <= steps; step += 1) {
    const what = pick(['sort', 'sort', 'aside', 'ask', 'wrong', 'put_back', 'edition', 'take'])
    const before = folder as Files | null
    const now = bin as Bin | null
    const word = (patch = {}) => {
      corrections.push(
        correction(what, at(step - 0.5), { id: `${step}`, movedAt: at(step), ...patch }),
      )
      seen.set(`${step}`, { before, after: folder })
    }
    if (what === 'sort') sort(step)
    else if (what === 'aside' || what === 'ask') {
      const number = deliveries.length + 1
      deliveries.push(
        delivery(number, at(step - 0.5), {
          delivered: { count: 1, own: false, files: [file({ audio: `a${number}` })] },
          place: null,
          settledAt: at(step),
          decisions: what === 'ask' ? [] : [decision('other_length', at(step))],
        }),
      )
      if (what === 'ask' && random() < 0.5)
        corrections.push(correction('wrong', at(step + 0.2), { id: `q${step}` }))
    } else if (what === 'edition' && before) {
      folder = { ...before, edition: step }
      const under = now?.same ? now.under : now
      bin = { files: before, refused: true, same: true, under }
      word()
    } else if (what === 'wrong' && before) {
      const old = now?.same ? now.under : now
      folder = old && !old.refused ? old.files : null
      bin = { files: before, refused: true, same: false, under: null }
      word()
    } else if (what === 'put_back' && now) {
      folder = now.files
      bin = before && {
        files: before,
        refused: true,
        same: now.same,
        under: now.same ? now.under : null,
      }
      word()
    } else if (what === 'take') {
      const aside = deliveries.filter((d) => d.decisions[0]?.kind === 'other_length')
      if (aside.length === 0) continue
      const taken = pick(aside)
      sort(step, { delivered: taken.delivered, broughtAt: taken.broughtAt })
      word({ delivery: taken.delivery })
    }
  }
  // The server does not always know where they are; what is struck must be right without it.
  for (const one of deliveries) {
    one.place = folder?.deliveries.includes(one.delivery) && random() < 0.5 ? 'music' : null
  }
  return { folder, bin, deliveries, corrections, seen }
}

it('strikes nothing that holds, whatever happened in whatever order', () => {
  let seed = 7
  const random = () => {
    seed = (seed * 48_271) % 2_147_483_647
    return seed / 2_147_483_647
  }
  let strikes = 0
  let returns = 0
  for (let game = 0; game < 20_000; game += 1) {
    const { folder, bin, deliveries, corrections, seen } = played(random, 3 + (game % 9))
    const files = [
      {
        acquisitionId: 5,
        run: 'r',
        bin: bin && {
          files: { count: 1, first: [] },
          until: '2026-11-30',
          same: bin.same,
        },
      },
    ]
    const story = albumStory(detail(deliveries, corrections, files), 5)
    const told = corrections.map((c) => c.kind + c.id).join(' ')
    for (const [one, by] of story.takenBack) {
      strikes += 1
      if ('id' in one) {
        const [then, undone] = [seen.get(one.id), seen.get(by.id)]
        expect(undone?.before, told).toEqual(then?.after)
        // All is as it was; what was taken into an empty folder went, whatever returned.
        if (one.kind !== 'take') expect(undone?.after, told).toEqual(then?.before)
        // Nor did another word bring it about again.
        if (then?.after) expect(folder, told).not.toEqual(then.after)
      } else if (by.kind !== 'take') {
        const of = deliveries.find((d) => d.decisions.includes(one))?.delivery ?? 0
        expect(seen.get(by.id)?.before?.deliveries, told).toContain(of)
        if (folder?.deliveries.includes(of)) {
          expect(by.kind, told).toBe('edition')
          expect(folder?.edition, told).not.toBe(0)
        }
      }
    }
    if (choices(story, ITEM, {}, true, NOW).oldReturn) {
      returns += 1
      expect((bin?.same ? bin.under : bin)?.refused, told).toBe(false)
    }
  }
  expect(strikes).toBeGreaterThan(1000)
  expect(returns).toBeGreaterThan(100)
})

describe('what an admin can say', () => {
  const sorted = [delivery(1, day(1), { decisions: [decision('several_editions', day(1))] })]
  const can = (
    d = detail(sorted, [], FILES),
    item: Parameters<typeof choices>[1] = ITEM,
    list?: WishlistAlbum,
    sorter = true,
  ) => {
    const reports = list?.report ? [{ acquisitionId: 5, report: list.report }] : []
    return choices(albumStory({ ...d, reports }, 5), item, list ?? {}, sorter, NOW)
  }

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
    const at = (iso: string) => choices(old, ITEM, {}, true, new Date(iso)).putBack
    expect(at('2026-11-30T23:00:00Z')).toEqual({ until: '2026-11-30', files: 9, same: false })
    expect(at('2026-12-01T00:00:00Z')).toBeNull()
  })

  it('says that old files return only if they went for these', () => {
    expect(can(detail(sorted, [], BIN)).oldReturn).toBe(true)
    const moved = [correction('wrong', day(3), { movedAt: day(3) })]
    expect(can(detail(sorted, moved, BIN)).oldReturn).toBe(false)
    // Into an empty folder: the bin still has the wrong ones.
    const next = delivery(2, day(4))
    expect(can(detail([...sorted, next], moved, BIN)).oldReturn).toBe(false)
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
    expect(choices(story, ITEM, {}, undefined, NOW).wrong).toBeNull()
  })

  describe('taking what was set aside', () => {
    const aside = (patch = {}, why = decision('other_length', day(2))) =>
      can(
        detail(
          [
            ...sorted,
            delivery(2, day(2), {
              place: null,
              delivered: { count: 1, own: false, files: [file({ audio: 'bb' })] },
              decisions: [why],
              ...patch,
            }),
          ],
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
      [delivery(1, day(1), { place: 'bin', decisions: [decision('several_editions', day(2))] })],
      [correction('wrong', at, { movedAt: at })],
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

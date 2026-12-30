import type {
  AdminRequestDetail,
  AdminRequestItem,
  RequestEvent,
  WishlistAlbum,
} from '@/api/requests'
import type {
  AlbumCorrection,
  AlbumFiles,
  SorterDecision,
  SorterDecisionKind,
  SorterDelivery,
} from '@/api/sorting'

/*
 * One album's story out of what the server remembers: what was decided last, what an admin said
 * since, which decisions that took back, and what can be said now. Words are in
 * `pages/admin/decisions/`; here is only which of them apply.
 */

/** What became of the files with each kind of decision. */
const OUTCOME: Record<SorterDecisionKind, 'sorted' | 'kept' | 'returned' | 'admin'> = {
  replaced_old: 'sorted',
  several_editions: 'sorted',
  edition_chosen: 'sorted',
  files_left: 'sorted',
  by_number: 'sorted',
  lengths_believed: 'sorted',
  same_track: 'sorted',
  kept_old: 'kept',
  wrong_album: 'returned',
  other_names: 'returned',
  other_length: 'returned',
  damaged: 'returned',
  no_audio: 'returned',
  too_little: 'returned',
  not_all_fit: 'returned',
  rejected_before: 'returned',
  not_better: 'returned',
  admin_chose: 'admin',
}
/** Of several decisions about one delivery, the first of these says most: the order above. */
const WEIGHT = Object.keys(OUTCOME) as SorterDecisionKind[]
/** Decisions about which edition the files are: choosing another one takes them back. */
const ABOUT_EDITION: SorterDecisionKind[] = ['several_editions', 'edition_chosen', 'by_number']
/** What the sorter set aside for one of these can be taken after all, if some of it fits. */
const TAKABLE: SorterDecisionKind[] = [
  'other_length',
  'other_names',
  'too_little',
  'not_all_fit',
  'wrong_album',
  'not_better',
  'kept_old',
]
/** The reports with which the sorter waits for an admin. */
const ASKS = ['unclear', 'rejected']
/** The reports of the sorter; all others are a service's. */
const SORTER_REPORTS = ['sorting', 'sorted', 'returned', ...ASKS]
/** The server lets a delivery be taken this long. */
const TAKE_DAYS = 28

export interface Decided {
  delivery: SorterDelivery
  decision: SorterDecision
}

export type Headline =
  /** An admin's word the sorter has not carried out yet. */
  | { type: 'pending'; correction: AlbumCorrection }
  /** The sorter waits for the admin; `code` says why. */
  | { type: 'question'; code: string }
  | { type: 'decided'; decided: Decided }
  | { type: 'corrected'; correction: AlbumCorrection }
  /** Something was sent back before; what came then was right. */
  | { type: 'fitsNow'; sentBack: number }

export interface AlbumStory {
  deliveries: SorterDelivery[]
  corrections: AlbumCorrection[]
  files: AlbumFiles | null
  headline: Headline | null
  /** The admin's last word, which could not be carried out. */
  refused: AlbumCorrection | null
  /** Better files are looked for. */
  searching: AlbumCorrection | null
  /** What took a decision or a correction back. */
  takenBack: Map<SorterDecision | AlbumCorrection, AlbumCorrection>
  /** Decisions for the history: without those that only repeat an admin's word. */
  decided: Decided[]
}

export const outcome = (kind: SorterDecisionKind) => OUTCOME[kind]

const time = (iso: string) => new Date(iso).getTime()
/** When a correction took effect. */
export const doneAt = (c: AlbumCorrection) => c.movedAt ?? c.at

type Change =
  | { at: number; correction: AlbumCorrection; decided?: undefined }
  | { at: number; decided: Decided[]; correction?: undefined }

/** `report`: what the sorter said last about an album that is on the list. */
export function albumStory(
  detail: AdminRequestDetail,
  acquisitionId: number,
  report?: WishlistAlbum['report'],
): AlbumStory {
  const mine = <T extends { acquisitionId: number }>(all: T[]) =>
    all.filter((one) => one.acquisitionId === acquisitionId)
  const deliveries = mine(detail.deliveries)
  const corrections = mine(detail.corrections)
  const files = mine(detail.files)[0] ?? null
  const done = corrections.filter((c) => c.state === 'done' && c.kind !== 'poor')

  // The sorter's note that an admin chose an edition comes with the admin's own word, at the
  // same moment.
  const words = new Set(done.map((c) => doneAt(c)))
  const decided = deliveries
    .flatMap((delivery) => delivery.decisions.map((decision) => ({ delivery, decision })))
    .filter(({ decision }) => !(decision.kind === 'admin_chose' && words.has(decision.at)))
    .sort((a, b) => time(a.decision.at) - time(b.decision.at))

  const changes: Change[] = done.map((correction) => ({ at: time(doneAt(correction)), correction }))
  for (const one of decided) {
    const at = time(one.decision.at)
    const same = changes.find((c) => c.at === at && c.decided?.[0]?.delivery === one.delivery)
    if (same?.decided) same.decided.push(one)
    else changes.push({ at, decided: [one] })
  }
  // Said of a delivery at the moment it was sorted, the word is the later of the two.
  changes.sort((a, b) => a.at - b.at || Number(!!a.correction) - Number(!!b.correction))

  const takenBack = undo(changes, deliveries)
  const poor = corrections.findLast((c) => c.kind === 'poor' && c.state === 'open') ?? null
  const last = changes.at(-1)
  const lastWord = corrections.at(-1)
  // With the refusal of a delivery comes, once more, why it does not fit.
  const taken = deliveries.find((d) => d.delivery === lastWord?.delivery)
  const since = changes.findLast(
    (c) => !(taken && c.decided?.some((d) => sameFiles(d.delivery) === sameFiles(taken))),
  )
  const shown = once(deliveries)
  return {
    deliveries: shown,
    corrections,
    files,
    headline: headline(corrections, last, shown, report),
    refused:
      lastWord?.state === 'refused' && (!since || since.at <= time(lastWord.at)) ? lastWord : null,
    searching: poor,
    takenBack,
    decided,
  }
}

/** Which decisions and corrections were taken back by which correction. */
function undo(changes: Change[], deliveries: SorterDelivery[]) {
  const by: AlbumStory['takenBack'] = new Map()
  const struck = new Map<AlbumCorrection, (SorterDecision | AlbumCorrection)[]>()
  /** `correction` counts, or does not any more: then what it took back stands again. */
  const apply = (correction: AlbumCorrection, counts: boolean) => {
    for (const one of struck.get(correction) ?? []) {
      if (counts) by.set(one, correction)
      else by.delete(one)
      if ('by' in one) apply(one, !counts)
    }
  }
  const has = (d: SorterDelivery, what: string) =>
    d.decisions.some((one) => OUTCOME[one.kind] === what)
  // Usual deliveries, about which nothing was decided, take their place too.
  const usual = deliveries
    .filter((d) => d.place && d.broughtAt && d.decisions.length === 0)
    .map((delivery) => ({ at: time(delivery.broughtAt ?? ''), delivery }))
  /** The delivery whose files are in the folder, and the one in the bin for it. */
  let there: SorterDelivery | undefined
  let out: SorterDelivery | undefined
  /** What moved the files last, if it was an admin. */
  let mover: AlbumCorrection | undefined
  const put = (delivery: SorterDelivery) => {
    if (delivery === there) return
    out = there
    there = delivery
    mover = undefined
  }
  const swap = () => {
    const before = there
    there = out
    out = before
  }

  for (const { at, correction, decided } of changes) {
    while (usual[0] && usual[0].at <= at) put((usual.shift() as (typeof usual)[number]).delivery)
    if (!correction) {
      const delivery = decided[0]?.delivery
      if (delivery && has(delivery, 'sorted')) put(delivery)
      continue
    }
    let targets: (SorterDecision | AlbumCorrection)[] = []
    if (correction.kind === 'take') {
      const taken = deliveries.find((d) => d.delivery === correction.delivery)
      targets = taken?.decisions.filter((d) => TAKABLE.includes(d.kind)) ?? []
      if (taken) put(deliveries.findLast((d) => sameFiles(d) === sameFiles(taken)) ?? taken)
    } else if (correction.kind === 'edition') {
      targets = there?.decisions.filter((d) => ABOUT_EDITION.includes(d.kind)) ?? []
    } else if (correction.kind === 'put_back' && mover) {
      targets = [mover]
      if (mover.kind !== 'edition') swap()
    } else if (correction.kind === 'put_back' || !aboutQuestion(correction, deliveries)) {
      targets = there?.decisions ?? []
      swap()
    }
    if (correction.movedAt) mover = correction
    struck.set(
      correction,
      targets.filter(
        (one) => !by.has(one) && ('by' in one || time(one.at) <= at) && one !== correction,
      ),
    )
    apply(correction, true)
  }
  return by
}

/** "Wrong" was said of files the sorter asked about, not of those in the folder. */
function aboutQuestion(correction: AlbumCorrection, deliveries: SorterDelivery[]): boolean {
  if (correction.movedAt) return false
  const newest = deliveries.findLast(
    (d) => d.broughtAt != null && time(d.broughtAt) <= time(correction.at),
  )
  return newest !== undefined && !newest.place && newest.decisions.length === 0
}

/** A delivery that is taken after all, or asked about again, is recorded once more. */
const sameFiles = (d: SorterDelivery): unknown =>
  d.service && d.broughtAt && d.delivered
    ? JSON.stringify([d.service, d.broughtAt, d.delivered.files.map((f) => f.audio ?? f.path)])
    : d

/** Each delivery once, with everything that was decided about it. */
function once(deliveries: SorterDelivery[]): SorterDelivery[] {
  const all = new Map<unknown, SorterDelivery>()
  for (const delivery of deliveries) {
    const key = sameFiles(delivery)
    const before = all.get(key)
    all.delete(key)
    all.set(
      key,
      before ? { ...delivery, decisions: [...before.decisions, ...delivery.decisions] } : delivery,
    )
  }
  return [...all.values()]
}

function headline(
  corrections: AlbumCorrection[],
  last: Change | undefined,
  deliveries: SorterDelivery[],
  report: WishlistAlbum['report'],
): Headline | null {
  const pending = corrections.findLast((c) => c.state === 'open' && c.kind !== 'poor')
  if (pending) return { type: 'pending', correction: pending }
  if (report && ASKS.includes(report.status)) return { type: 'question', code: report.code ?? '' }
  const newest = deliveries.at(-1)
  // A usual delivery after all that: nothing was decided about it.
  if (
    newest?.place === 'music' &&
    newest.decisions.length === 0 &&
    newest.broughtAt &&
    (!last || time(newest.broughtAt) > last.at)
  ) {
    const sentBack = deliveries.filter((d) =>
      d.decisions.some((one) => OUTCOME[one.kind] === 'returned'),
    ).length
    return sentBack > 0 ? { type: 'fitsNow', sentBack } : null
  }
  if (!last) return null
  if (last.correction) return { type: 'corrected', correction: last.correction }
  const [first] = [...last.decided].sort(
    (a, b) => WEIGHT.indexOf(a.decision.kind) - WEIGHT.indexOf(b.decision.kind),
  )
  return first ? { type: 'decided', decided: first } : null
}

/** What an admin can say of an album's files now. */
export interface Choices {
  /** Nothing can be said now: a word is still to be done, or the sorter has files of it. */
  wait: 'pending' | 'atWork' | null
  /** Files of it are in the music folder, as far as Starr knows. */
  there: boolean
  /** It stays available whatever is said of files that came later. */
  arrived: boolean
  /**
   * They are another album. `files`: they go to the bin; `question`: those the sorter asks about go
   * back; `untouched`: Starr does not know the files, so none moves.
   */
  wrong: 'files' | 'question' | 'untouched' | null
  /** Files that had to go for them return with `wrong`. */
  oldReturn: boolean
  poor: boolean
  edition: boolean
  /** Deliveries that were set aside and can be taken after all, the newest first. */
  take: SorterDelivery[]
  putBack: { until: string; files: number; same: boolean } | null
}

const NOTHING: Choices = {
  wait: null,
  there: false,
  arrived: false,
  wrong: null,
  oldReturn: false,
  poor: false,
  edition: false,
  take: [],
  putBack: null,
}

/** The reports with which files of the album are on their way or with the sorter. */
const AT_WORK = ['delivered', 'sorting']
const LOADING = ['downloading', 'importing']

/**
 * What the server takes for this album as far as it can be told from here; it has the last word.
 * `listed`: the album on the list, with the last report; `sorter`: there is one; until that is
 * known, nothing is offered.
 */
export function choices(
  story: AlbumStory,
  item: Pick<AdminRequestItem, 'state' | 'decision'>,
  listed: WishlistAlbum | undefined,
  sorter: boolean | undefined,
  now: Date = new Date(),
): Choices {
  const wanted =
    item.decision === 'approved' &&
    !['cancelled', 'revoked', 'rejected', 'removed'].includes(item.state)
  if (!wanted || sorter === undefined) return NOTHING
  const report = listed?.report?.status ?? ''
  const { files, deliveries } = story
  const arrived = item.state === 'available'
  const inPlace =
    arrived ||
    deliveries.some((d) => d.place === 'music') ||
    // Without a sorter, "delivered" is the last word of a service.
    (listed?.deliveredAt != null && !(sorter && AT_WORK.includes(report)))
  const asks = ASKS.includes(report)
  if (story.headline?.type === 'pending') return { ...NOTHING, wait: 'pending' }
  if (sorter && AT_WORK.includes(report)) return { ...NOTHING, wait: 'atWork' }

  const today = now.toISOString().slice(0, 10)
  const bin = files?.bin
  const lastMove = story.corrections.findLast((c) => c.movedAt && c.kind !== 'take')
  const came = story.deliveries.findLast((d) => d.place === 'music')?.broughtAt
  const taken = story.corrections.findLast((c) => c.movedAt && c.kind === 'take')?.movedAt
  const sortedAt = Math.max(...[came, taken].map((at) => (at ? time(at) : 0)))
  const sinceSorted = !lastMove?.movedAt || sortedAt > time(lastMove.movedAt)
  const kept = bin?.until != null && bin.until >= today
  return {
    wait: null,
    there: inPlace,
    arrived,
    wrong: asks ? 'question' : !inPlace ? null : files && sorter ? 'files' : 'untouched',
    oldReturn: kept && !bin?.same && sinceSorted,
    poor: inPlace && !asks && !story.searching,
    edition: sorter && !!files && inPlace && !asks,
    take:
      sorter && !asks && !LOADING.includes(report)
        ? deliveries.filter((d) => canTake(d, story.takenBack, now)).reverse()
        : [],
    putBack:
      sorter && kept && bin?.until
        ? { until: bin.until, files: bin.files.count, same: bin.same }
        : null,
  }
}

export const hasChoice = (c: Choices) => !!c.wrong || c.poor || c.edition || c.take.length > 0

function canTake(d: SorterDelivery, takenBack: AlbumStory['takenBack'], now: Date): boolean {
  const files = d.delivered?.files ?? []
  const known = files.length > 0 && files.length === d.delivered?.count
  if (d.delivery < 1 || !d.service || d.place || !known || files.some((f) => !f.audio)) return false
  const why = d.decisions.findLast((one) => {
    const { edition } = one
    if (!TAKABLE.includes(one.kind) || !edition || edition.fit === 0) return false
    return one.kind !== 'kept_old' || edition.fit === edition.tracks
  })
  return !!why && !takenBack.has(why) && now.getTime() - time(why.at) < TAKE_DAYS * 86_400_000
}

export type HistoryEntry = { at: string; acquisitionId?: number } & (
  | { type: 'event'; event: RequestEvent }
  | { type: 'brought'; delivery: SorterDelivery }
  | { type: 'decided'; decided: Decided; takenBack?: AlbumCorrection }
  | { type: 'said'; correction: AlbumCorrection; takenBack?: AlbumCorrection }
)
const ORDER: HistoryEntry['type'][] = ['event', 'brought', 'decided', 'said']

/** The request's own history and what happened to its albums' files, in order of time. */
export function requestHistory(events: RequestEvent[], stories: AlbumStory[]): HistoryEntry[] {
  const said = new Set(
    stories.flatMap((s) => s.corrections.flatMap((c) => [c.at, c.movedAt ?? c.at])).map(time),
  )
  const entries: HistoryEntry[] = events.flatMap((event): HistoryEntry[] => {
    if (!said.has(time(event.at))) return [{ type: 'event', at: event.at, event }]
    // The admin's word stands beside it and says more than the server's note.
    return event.fromState === event.toState
      ? []
      : [{ type: 'event', at: event.at, event: { ...event, detail: null } }]
  })
  for (const story of stories) {
    for (const delivery of story.deliveries) {
      if (!delivery.broughtAt || !delivery.delivered) continue
      const { acquisitionId, broughtAt: at } = delivery
      entries.push({ type: 'brought', at, acquisitionId, delivery })
    }
    for (const decided of story.decided) {
      entries.push({
        type: 'decided',
        at: decided.decision.at,
        acquisitionId: decided.delivery.acquisitionId,
        decided,
        takenBack: story.takenBack.get(decided.decision),
      })
    }
    for (const correction of story.corrections) {
      entries.push({
        type: 'said',
        at: correction.at,
        acquisitionId: correction.acquisitionId,
        correction,
        takenBack: story.takenBack.get(correction),
      })
    }
  }
  return entries.sort(
    (a, b) => time(a.at) - time(b.at) || ORDER.indexOf(a.type) - ORDER.indexOf(b.type),
  )
}

/**
 * The items without the sorter's own words, which are English and stand under "Why?"; a service's
 * stay.
 */
export function withoutSorterWords(items: AdminRequestItem[]): AdminRequestItem[] {
  return items.map((item) => ({
    ...item,
    journey: {
      ...item.journey,
      steps: item.journey.steps.map((step) =>
        step.reported && SORTER_REPORTS.includes(step.reported.status)
          ? { ...step, detail: null }
          : step,
      ),
    },
  }))
}

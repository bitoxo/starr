import type {
  AdminRequestDetail,
  AdminRequestItem,
  RequestEvent,
  WishlistReport,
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
  admin_replaced: 'admin',
  admin_kept_old: 'admin',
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

const asks = (report?: WishlistReport | null) => !!report && ASKS.includes(report.status)
const time = (iso: string) => new Date(iso).getTime()
/** When a correction took effect. */
export const doneAt = (c: AlbumCorrection) => c.movedAt ?? c.at

type Change =
  | { at: number; correction: AlbumCorrection; decided?: undefined }
  | { at: number; decided: Decided[]; correction?: undefined }

/** What was said last about an album, and what the sorter asks. */
export const reportOn = (detail: AdminRequestDetail, acquisitionId: number) =>
  detail.reports?.find((one) => one.acquisitionId === acquisitionId)

export function albumStory(detail: AdminRequestDetail, acquisitionId: number): AlbumStory {
  const { report, question } = reportOn(detail, acquisitionId) ?? {}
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

  const takenBack = undo(corrections, deliveries)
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
    headline: headline(corrections, last, shown, asks(report) ? report : question),
    refused:
      lastWord?.state === 'refused' && (!since || since.at <= time(lastWord.at)) ? lastWord : null,
    searching: poor,
    takenBack,
    decided,
  }
}

/** When the sorter was done with it; without a record of the files, when it decided last. */
const settled = (d: SorterDelivery) => time(d.settledAt ?? d.decisions.at(-1)?.at ?? '')
/** It was sent back or set aside. Of any other, the files may have come into the folder. */
const wentAside = (d: SorterDelivery) =>
  d.decisions.some(({ kind }) => ['returned', 'kept'].includes(OUTCOME[kind]))

/**
 * Which decisions and corrections were taken back by which correction. Only what the record
 * proves: one that is left out still has the correction right below it in the history, but one too
 * many says something false about the files.
 */
function undo(corrections: AlbumCorrection[], deliveries: SorterDelivery[]) {
  const by: AlbumStory['takenBack'] = new Map()
  const moves = corrections.filter((c) => c.state === 'done' && c.movedAt && c.kind !== 'poor')
  const sorted = deliveries.filter((d) => !wentAside(d)).sort((a, b) => settled(a) - settled(b))
  moves.forEach((correction, index) => {
    const { kind } = correction
    const at = time(doneAt(correction))
    const last = sorted.findLast((d) => settled(d) <= at)
    // A delivery that was taken after all is sorted at the moment that word is done.
    const since = moves
      .slice(0, index)
      .filter((move) => !last || time(doneAt(move)) >= settled(last))
    const mover = since.at(-1)
    // What was sorted last is in the folder until an admin moves it; another edition of it is the
    // same files.
    const isThere =
      last?.decisions.some((d) => OUTCOME[d.kind] === 'sorted') &&
      since.every((move) => move.kind === 'edition' || move.kind === 'take')
    let targets: (SorterDecision | AlbumCorrection)[] = isThere ? (last?.decisions ?? []) : []
    if (kind === 'take') {
      const taken = deliveries.find((d) => d.delivery === correction.delivery)
      targets = taken?.decisions.filter((d) => TAKABLE.includes(d.kind)) ?? []
    } else if (kind === 'edition') {
      targets = targets.filter((d) => ABOUT_EDITION.includes(d.kind as SorterDecisionKind))
    } else if (kind === 'put_back') {
      if (mover) targets = [mover]
      // Files return that were taken back, and which ones is not on record.
      by.clear()
    }
    // Some of the files did not move: then it is not all taken back.
    if (correction.kept.count > 0) return
    for (const one of targets) {
      if (!by.has(one) && time(one.at) <= at) by.set(one, correction)
    }
  })
  // A sort the record lacks can have been between them: what is there was not taken back.
  for (const { place, decisions } of deliveries) {
    for (const one of decisions) {
      const kind = by.get(one)?.kind
      if (place === 'music' && (kind === 'wrong' || kind === 'put_back')) by.delete(one)
    }
  }
  return by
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
  /** What the sorter waits for, by its code. */
  asked: { code?: string | null } | null | undefined,
): Headline | null {
  const pending = corrections.findLast((c) => c.state === 'open' && c.kind !== 'poor')
  // That a delivery is wanted after all waits for the answer, not for the sorter.
  if (pending && !(asked && pending.kind === 'take'))
    return { type: 'pending', correction: pending }
  if (asked) return { type: 'question', code: asked.code ?? '' }
  const newest = deliveries.at(-1)
  // A usual delivery after all that: nothing was decided about it.
  if (
    newest?.place === 'music' &&
    newest.decisions.length === 0 &&
    (!last || settled(newest) > last.at)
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

/** Somebody still wants it, whether it is there or not. */
export const isWanted = (item: Pick<AdminRequestItem, 'state' | 'decision'>) =>
  item.decision === 'approved' &&
  !['cancelled', 'revoked', 'rejected', 'removed'].includes(item.state)

/** The reports with which files of the album are on their way or with the sorter. */
const AT_WORK = ['delivered', 'sorting']
const LOADING = ['downloading', 'importing']

/**
 * It is wanted and nobody has files of it: with some on their way or at the sorter, that it is
 * looked for would be old news.
 */
export const isLookedFor = (
  item: Pick<AdminRequestItem, 'state' | 'decision'>,
  report?: Pick<WishlistReport, 'status'> | null,
) =>
  isWanted(item) &&
  item.state !== 'available' &&
  ![...AT_WORK, ...LOADING, ...ASKS, 'sorted'].includes(report?.status ?? '')

/**
 * What the server takes for this album as far as it can be told from here; it has the last word.
 * `last`: what was said last about it, and when it was delivered to the list; `sorter`: there is one;
 * until that is known, nothing is offered.
 */
export function choices(
  story: AlbumStory,
  item: Pick<AdminRequestItem, 'state' | 'decision'>,
  last: { report?: WishlistReport | null; deliveredAt?: string | null },
  sorter: boolean | undefined,
  now: Date = new Date(),
): Choices {
  if (!isWanted(item) || sorter === undefined) return NOTHING
  const report = last.report?.status ?? ''
  const { files, deliveries } = story
  const arrived = item.state === 'available'
  const inPlace =
    arrived ||
    deliveries.some((d) => d.place === 'music') ||
    // Without a sorter, "delivered" is the last word of a service.
    (last.deliveredAt != null && !(sorter && AT_WORK.includes(report)))
  const waits = ASKS.includes(report)
  if (story.headline?.type === 'pending') return { ...NOTHING, wait: 'pending' }
  if (sorter && AT_WORK.includes(report)) return { ...NOTHING, wait: 'atWork' }

  const today = now.toISOString().slice(0, 10)
  const bin = files?.bin
  // Once an admin moved files, the sorter replaces no old ones by itself, and what is in the bin
  // stays there.
  const moved = story.corrections.some((c) => c.movedAt && c.kind !== 'take' && c.kind !== 'poor')
  const kept = bin?.until != null && bin.until >= today
  return {
    wait: null,
    there: inPlace,
    arrived,
    wrong: waits ? 'question' : !inPlace ? null : files && sorter ? 'files' : 'untouched',
    oldReturn: kept && !bin?.same && !moved,
    poor: inPlace && !waits && !story.searching,
    edition: sorter && !!files && inPlace && !waits,
    take: sorter && !waits && !LOADING.includes(report) ? takable(story, now) : [],
    putBack:
      sorter && kept && bin?.until
        ? { until: bin.until, files: bin.files.count, same: bin.same }
        : null,
  }
}

export const hasChoice = (c: Choices) => !!c.wrong || c.poor || c.edition || c.take.length > 0

/** What the files of a delivery are, whatever its number; unknown if one is not on record. */
function content({ delivered }: SorterDelivery): string | undefined {
  const audio = delivered?.files.flatMap((f) => f.audio ?? []) ?? []
  return audio.length > 0 && audio.length === delivered?.count ? audio.sort().join() : undefined
}

/** Under the number that has the decision: the server looks there. */
function takable({ deliveries, decided }: AlbumStory, now: Date): SorterDelivery[] {
  // In the folder or the bin, or another album by the word of an admin.
  const out = new Set(
    [...deliveries, ...decided.map((d) => d.delivery)]
      .filter((d) => d.place || d.refused === 'wrong')
      .map(content),
  )
  const found: SorterDelivery[] = []
  for (const { delivery, decision } of decided.toReversed()) {
    const { kind, edition, at } = decision
    const files = content(delivery)
    if (!files || out.has(files) || delivery.delivery < 1 || !delivery.service) continue
    if (!TAKABLE.includes(kind) || !edition || edition.fit === 0) continue
    if (kind === 'kept_old' && edition.fit !== edition.tracks) continue
    if (now.getTime() - time(at) >= TAKE_DAYS * 86_400_000) continue
    out.add(files)
    found.push(delivery)
  }
  return found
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

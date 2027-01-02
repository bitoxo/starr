import type { AttentionItem } from '@/api/attention'
import type { AlbumAnswer, AlbumQuestion, SortingCandidate } from '@/api/sorting'
import { answersTo, onlyBack } from '@/lib/albumQuestion'

/*
 * The Inbox goes by what an entry wants from the admin, not by what it is about: suggestions to
 * accept together, what only they know, requests to approve, and what is stuck. Pure; `looks`:
 * some service would look for an album again.
 */

export type Place = 'suggested' | 'yours' | 'approve' | 'stuck' | 'paused' | 'setup' | 'quiet'

/** In the order of the page. */
export const PLACES: Place[] = [
  'suggested',
  'yours',
  'approve',
  'stuck',
  'paused',
  'setup',
  'quiet',
]

/** The answers that can be given together, and taken back for a moment. */
export type Collected = 'take' | 'again'

/** Taking the new files as they are moves some out of the music folder: they may be missed. */
export const movesFiles = ({ answer, available, came }: AlbumQuestion) =>
  answer?.oldFiles != null || (available && came !== 'own')

/**
 * What Starr suggests, if the admin may say yes to it among others. `null`: only they know, because
 * files of the music folder would go, they brought the files, or something has to be done by hand.
 */
export function collectedAnswer(question: AlbumQuestion, looks: boolean): Collected | null {
  const { suggested, byHand } = answersTo(question, looks)
  if (byHand || question.came === 'own') return null
  if (suggested === 'again') return 'again'
  return suggested === 'take' && !movesFiles(question) ? 'take' : null
}

export function placeOf(item: AttentionItem, looks: boolean): Place {
  if (item.settlesItself) return 'quiet'
  if (item.kind === 'approval') return 'approve'
  if (item.albumQuestion) {
    const { byHand } = answersTo(item.albumQuestion, looks)
    if (byHand && byHand !== 'old') return 'stuck'
    return collectedAnswer(item.albumQuestion, looks) ? 'suggested' : 'yours'
  }
  switch (item.section) {
    case 'decide':
      return 'yours'
    case 'fix':
      return 'stuck'
    default:
      return item.section
  }
}

/** The entries of each place, in the server's order (oldest first). */
export function byPlace(items: AttentionItem[], looks: boolean): Record<Place, AttentionItem[]> {
  const out: Record<Place, AttentionItem[]> = {
    suggested: [],
    yours: [],
    approve: [],
    stuck: [],
    paused: [],
    setup: [],
    quiet: [],
  }
  for (const item of items) out[placeOf(item, looks)].push(item)
  // As the page groups them.
  const answer = (item: AttentionItem) =>
    item.albumQuestion && collectedAnswer(item.albumQuestion, looks) === 'again' ? 1 : 0
  out.suggested.sort((a, b) => answer(a) - answer(b))
  return out
}

/**
 * What an admin has seen: the question, the delivery it is about, the suggestion, and all that says
 * what an answer does. If one of them is another by now, nothing the admin did before counts for it.
 */
export const askedKey = (question: AlbumQuestion, looks: boolean) =>
  [
    question.acquisitionId,
    question.delivery,
    question.answer?.question ?? '',
    question.code ?? '',
    collectedAnswer(question, looks) ?? '',
    movesFiles(question),
    onlyBack(question),
    question.came,
    looks,
  ].join(':')

/** The same for a request: a member can add to it while it waits. */
export const requestKey = ({ id, request }: AttentionItem) =>
  [id, ...(request?.items.map((i) => i.id) ?? [])].join(':')

export type TakenEdition = Pick<SortingCandidate, 'tracks' | 'missing'> & {
  id: string
  date?: string | null
}

/** What the admin changed at a line. */
export interface Changed {
  on?: boolean
  answer?: Collected
  /** Another edition than the suggested one. */
  edition?: TakenEdition
}

/** One album of the suggestions, with what is to be sent for it. */
export interface Line {
  question: AlbumQuestion
  key: string
  suggested: Collected
  answer: Collected
  edition: TakenEdition | undefined
  on: boolean
  /** It came while the admin was reading, so it waits for their tick. */
  fresh: boolean
}

export function lineOf(
  { albumQuestion: question }: AttentionItem,
  looks: boolean,
  known: ReadonlySet<string>,
  picks: Readonly<Record<string, Changed>>,
): Line | null {
  const suggested = question && collectedAnswer(question, looks)
  if (!question || !suggested) return null
  const key = askedKey(question, looks)
  const fresh = !known.has(key)
  const pick = picks[key]
  // Where files would go, a dialog names them first.
  const answer =
    pick?.answer === 'take' && movesFiles(question) ? suggested : (pick?.answer ?? suggested)
  return {
    question,
    key,
    suggested,
    answer,
    edition: answer === 'take' ? pick?.edition : undefined,
    on: pick?.on ?? !fresh,
    fresh,
  }
}

/** What the server takes in one call. */
export const MOST_ANSWERS = 200

export const ticked = (lines: readonly Line[]) => lines.filter((l) => l.on).slice(0, MOST_ANSWERS)

export function answerOf({ question, answer, edition }: Line): AlbumAnswer | null {
  const { acquisitionId, delivery, answer: asked } = question
  if (answer === 'again') return { answer, acquisitionId, delivery }
  const taken = edition?.id ?? asked?.edition?.id
  return asked && taken ? { answer, acquisitionId, question: asked.question, edition: taken } : null
}

export const answersOf = (lines: readonly Line[]) =>
  ticked(lines).flatMap((line) => answerOf(line) ?? [])

/** How many of each; `back`: it goes back and nobody looks for the album. */
export function countAnswers(lines: readonly Line[]) {
  const counts = { take: 0, again: 0, back: 0 }
  for (const { answer, question } of ticked(lines)) {
    counts[answer === 'again' && onlyBack(question) ? 'back' : answer] += 1
  }
  return counts
}

/**
 * Where the focus goes after `id` is done: the next entry of the page (`ordered`), else the one
 * before; those in `gone` were done together with it.
 */
export function nextAfter(
  ordered: readonly AttentionItem[],
  id: string,
  gone: ReadonlySet<string> = new Set([id]),
): string | null {
  const index = ordered.findIndex((i) => i.id === id)
  if (index < 0) return null
  const stays = (i: AttentionItem) => i.id !== id && !gone.has(i.id)
  return (
    ordered.slice(index + 1).find(stays)?.id ?? ordered.slice(0, index).findLast(stays)?.id ?? null
  )
}

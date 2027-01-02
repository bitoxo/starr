import type { AlbumQuestion } from '@/api/sorting'

/*
 * Which answers there are to what the sorter asks about an album, and which one Starr suggests:
 * only those the server takes for this question. The words are in `pages/admin/decisions/`.
 */

/** `take`: the files as they are; `own`: the admin brings some; `again`: the services look once more. */
export type Answer = 'take' | 'own' | 'again'

export interface Answers {
  /** The suggested one first. */
  offered: Answer[]
  suggested: Answer | null
  /** What the files need is outside of Starr, for this reason. */
  byHand: ByHand | null
}
/** What the server calls work outside of Starr: no answer helps before it is done. */
const OUTSIDE = ['add_edition', 'check_music_file', 'rename_file'] as const
export type ByHand = (typeof OUTSIDE)[number] | 'old'

export const outsideOf = ({ needs }: AlbumQuestion) => OUTSIDE.find((one) => one === needs)

/** Music that is there already is in the way, whatever is brought. */
const OLD = ['other_edition', 'unknown_files', 'already_there']
/** So much of an edition has to be there for it to be suggested as it is. */
const ENOUGH = 3 / 4

/** `services`: somebody would look for the album again. */
export function answersTo(question: AlbumQuestion, services: boolean): Answers {
  const { answer, code } = question
  const own = question.came === 'own'
  const outside = outsideOf(question)
  // Other files of the admin don't help; what a service brought can still be refused.
  if (outside) return { offered: own ? [] : ['again'], suggested: null, byHand: outside }
  const old = OLD.includes(code ?? '')
  const edition = answer?.edition
  const offered: Answer[] = []
  if (answer) offered.push('take')
  if (!old) offered.push('own')
  if (!own) offered.push('again')
  const fits = answer?.oldFiles != null || (edition && edition.fit >= edition.tracks * ENOUGH)
  const suggested: Answer | null =
    answer && fits
      ? 'take'
      : own
        ? old
          ? null
          : 'own'
        : services
          ? 'again'
          : answer
            ? 'take'
            : old
              ? 'again'
              : 'own'
  return {
    offered: offered.sort((a, b) => Number(b === suggested) - Number(a === suggested)),
    suggested,
    byHand: old && !answer ? 'old' : null,
  }
}

/** What came goes back and nobody looks for the album: it is there, and no better files are wanted. */
export const onlyBack = (question: AlbumQuestion) => question.available && !question.searching

/** The folder in which the sorter looks for files an admin brings for an album. */
export const ownFolder = (acquisitionId: number) => `incoming/own/${acquisitionId}/`

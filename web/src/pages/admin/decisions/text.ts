import type { TFunction } from 'i18next'
import { useTranslation } from 'react-i18next'

import type { AlbumCorrection, DecidedEdition, SorterDecision, SorterDelivery } from '@/api/sorting'
import type { Decided, Headline } from '@/lib/albumStory'

/*
 * The words for what the sorter decided and what an admin said about it. The server only sends
 * kinds, codes and numbers; a code nobody here knows gets a general sentence, never itself.
 */

type T = TFunction<['admin', 'common', 'member']>

const KEPT = [
  'incomplete',
  'other_tracks',
  'worse',
  'no_better',
  'unsure',
  'members_lose',
  'not_allowed',
] as const
const ASKED = [
  'several_editions',
  'not_all_fit',
  'too_little',
  'other_length',
  'other_names',
  'other_edition',
  'unknown_files',
  'already_there',
  'no_editions',
  'no_files',
  'too_much',
  'unreadable',
  'library_unreadable',
  'name_taken',
  'tagging_failed',
  'wrong_album',
  'incomplete',
] as const
const REFUSED = ['changed', 'gone', 'name_taken', 'own_files', 'no_editions'] as const
/** Taken after all, a delivery can still turn out not to fit. */
const NOT_FIT = [
  'other_length',
  'other_names',
  'too_little',
  'not_all_fit',
  'wrong_album',
  'incomplete',
  'damaged',
  'not_better',
]
/** Names of files that could not be moved: enough to find them. */
const KEPT_SHOWN = 5
const WORDS = ['wrong', 'poor', 'put_back', 'take', 'edition'] as const
export type Word = (typeof WORDS)[number]

const known = <K extends string>(all: readonly K[], code: string | null | undefined): K | 'other' =>
  all.find((one) => one === code) ?? 'other'

export const wordOf = (correction: AlbumCorrection): Word | undefined =>
  WORDS.find((word) => word === correction.kind)

/** Said of what a service brought, and not of the files in the folder. */
const sentBack = ({ kind, delivery }: AlbumCorrection) => kind === 'wrong' && delivery != null

/** "2017, 12 tracks", as far as it is known. */
export function editionLabel(edition: Pick<DecidedEdition, 'date' | 'tracks'>, t: T): string {
  const tracks = t('member:music.tracks', { count: edition.tracks })
  const year = edition.date?.slice(0, 4)
  return year ? t('decisions.edition', { year, tracks }) : tracks
}

function sentence(
  { delivery, decision }: { delivery: Pick<SorterDelivery, 'service'>; decision: SorterDecision },
  t: T,
): string {
  const { kind, edition } = decision
  const names = {
    service: delivery.service ?? t('decisions.aService'),
    by: decision.by ?? t('decisions.anAdmin'),
    edition: edition ? editionLabel(edition, t) : '',
  }
  switch (kind) {
    case 'several_editions':
      return decision.others?.length
        ? t('decisions.sentence.several_editions', names)
        : t('decisions.sentence.several_editions_unknown', names)
    case 'files_left':
      return t('decisions.sentence.files_left', { count: decision.left?.count ?? 0 })
    case 'same_track':
      return t('decisions.sentence.same_track', { count: decision.doubles?.length ?? 0 })
    case 'lengths_believed':
      return t('decisions.sentence.lengths_believed', { count: decision.lengths?.length ?? 0 })
    case 'replaced_old':
      return t('decisions.sentence.replaced_old', { count: decision.old?.count ?? 0 })
    case 'admin_kept_old':
      return t('decisions.sentence.admin_kept_old', { ...names, count: decision.old?.count ?? 0 })
    case 'admin_replaced':
      return t('decisions.sentence.admin_replaced', { ...names, count: decision.old?.count ?? 0 })
    case 'kept_old':
      return [
        t(`decisions.sentence.kept_old.${known(KEPT, decision.reason)}`),
        t('decisions.sentence.kept_old_new'),
      ].join(' ')
    case 'other_length':
      return t('decisions.sentence.other_length', {
        ...names,
        count: decision.lengths?.length || 1,
      })
    case 'damaged':
      return t('decisions.sentence.damaged', { ...names, count: decision.damaged?.count || 1 })
    default:
      return t(`decisions.sentence.${kind}`, names)
  }
}

/** A sentence may begin with "a service"; the name of an admin stays as it is. */
function decidedText(one: Decided, t: T): string {
  const text = sentence(one, t)
  return one.decision.by ? text : text.charAt(0).toUpperCase() + text.slice(1)
}

export function useDecisionText() {
  const { t } = useTranslation(['admin', 'common', 'member'])
  const names = useNames()
  const said = (correction: AlbumCorrection): string => {
    const word = wordOf(correction)
    if (!word) return ''
    if (sentBack(correction)) return t('decisions.said.sent_back', { by: correction.by })
    // Not done, or not yet: it was only wanted.
    const wanted = correction.state !== 'done'
    return t(`decisions.${wanted ? 'wanted' : 'said'}.${word}`, { by: correction.by })
  }
  const kept = ({ kept: files }: AlbumCorrection): string =>
    files.count > 0
      ? t('decisions.kept', { count: files.count, names: names(files, KEPT_SHOWN) })
      : ''
  /** `own`: the admin put the files there, as only then these two are the last word on them. */
  const asked = (code: string | null | undefined, own = true): string =>
    !own && (code === 'wrong_album' || code === 'incomplete')
      ? t(`decisions.asked.brought.${code}`)
      : t(`decisions.question.${known(ASKED, code)}`)
  return {
    /** Why the sorter does not go on by itself. */
    asked,
    edition: (edition: Pick<DecidedEdition, 'date' | 'tracks'>) => editionLabel(edition, t),
    decided: (one: Decided) => decidedText(one, t),
    said,
    /** Files that could not be moved for it. */
    kept,
    searching: (correction: AlbumCorrection): string =>
      t('decisions.searching.text', { by: correction.by }),
    /** Why an admin's word could not be carried out. */
    refused: ({ code }: AlbumCorrection): string =>
      t('decisions.refused.text', { why: refusal(code, t) }),
    refusal: (code: string | null | undefined): string => refusal(code, t),
    /** The one sentence on what happened last. */
    headline: (headline: Headline, searched: boolean): string => {
      switch (headline.type) {
        case 'pending': {
          const { correction } = headline
          const word = wordOf(correction)
          return word && word !== 'poor'
            ? t(`decisions.pending.${word}`, { by: correction.by })
            : said(correction)
        }
        case 'question':
          return asked(headline.code)
        case 'decided':
          return decidedText(headline.decided, t)
        case 'fitsNow':
          return t('decisions.fitsNow', { count: headline.sentBack })
        case 'corrected': {
          const { correction } = headline
          const wrong = correction.kind === 'wrong'
          const stay = kept(correction)
          return [
            said(correction),
            wrong && correction.movedAt && !stay && t('decisions.now.bin'),
            wrong && searched && t('decisions.now.wanted'),
            wrong &&
              searched &&
              !correction.movedAt &&
              !sentBack(correction) &&
              t('decisions.now.untouched'),
            stay,
          ]
            .filter(Boolean)
            .join(' ')
        }
      }
    },
  }
}

function refusal(code: string | null | undefined, t: T): string {
  return NOT_FIT.includes(code ?? '')
    ? t('decisions.refused.not_fit')
    : t(`decisions.refused.${known(REFUSED, code)}`)
}

/** "a, b and 3 more": the server names the first 20. */
export function useNames() {
  const { t } = useTranslation('admin')
  return ({ count, first }: { count: number; first: string[] }, show = first.length): string => {
    const shown = first.slice(0, show)
    const left = count - shown.length
    return left > 0
      ? `${shown.join(', ')} ${t('decisions.why.more', { count: left })}`.trim()
      : shown.join(', ')
  }
}

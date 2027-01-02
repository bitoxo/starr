import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import type { AttentionItem } from '@/api/attention'
import { useSortingQuestion } from '@/api/sorting'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { Disclosure } from '@/components/Disclosure'
import { MotionRow } from '@/components/MotionRow'
import { PosterThumb } from '@/components/PosterThumb'
import { UnderWay } from '@/components/Spinner'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { answersTo, onlyBack } from '@/lib/albumQuestion'
import {
  answerOf,
  type Collected,
  countAnswers,
  type Line,
  MOST_ANSWERS,
  movesFiles,
  type Changed,
  ticked,
} from '@/lib/inbox'
import { pressSubject } from '@/lib/pressGuard'
import { commonMotion, type RowMotion, useRows } from '@/lib/rows'
import { toastsAbove } from '@/lib/toastsAbove'

import {
  Editions,
  OwnFilesButton,
  SorterStopped,
  TakeDialog,
  useAgainEffects,
} from '../decisions/AnswerDialog'
import { Choice, EffectBox } from '../decisions/parts'
import { AlbumDetails, Fresh, More, RetrySorting, useAlbumWords } from './albums'
import { albumName } from './items'
import { InboxEntry, useActionError } from './useActionError'
import { useAnswers } from './useAnswers'
import type { Picks } from './usePicks'

/** The button for all of them, for where the focus was. */
const BAR = 'suggested'

type OnPick = (change: Changed) => void

/** What a line does, and so the group it stands in. */
type Group = Collected | 'back'
const GROUPS: Group[] = ['take', 'again', 'back']

/**
 * What Starr suggests for albums it is not sure about, one line for each. All that stand here when
 * the admin comes are ticked; one button says yes to them, and how many of each there are.
 */
export function Suggestions({
  items,
  picks,
  looks,
  isOpen,
  onToggle,
  onResolved,
}: {
  items: AttentionItem[]
  picks: Picks
  looks: boolean
  isOpen: (id: string) => boolean
  onToggle: (id: string) => void
  onResolved: (ids: string[], from?: string) => void
}) {
  const { t } = useTranslation('admin')
  const headingId = useId()
  const rows = useRows(items, (item) => item.id)
  const lines = items.flatMap((item) => picks.line(item) ?? [])
  const itemOf = new Map(items.map((i) => [i.albumQuestion?.acquisitionId, i.id]))
  const { send, stillAsks, busy } = useAnswers((settled) =>
    onResolved(
      settled.flatMap((id) => itemOf.get(id) ?? []),
      BAR,
    ),
  )
  const { error, clear, fail } = useActionError()
  const errorMessage = useApiErrorMessage()
  /** Why a line could not be taken; it belongs to the line as it was. */
  const [reasons, setReasons] = useState<Readonly<Record<string, string>>>({})
  const counts = countAnswers(lines)
  const on = ticked(lines)
  const bar = useRef<HTMLDivElement>(null)
  const shown = rows.length > 0
  // The error belongs to the lines it came with.
  if (error && items.length === 0) clear()
  const here = useRef(false)
  useEffect(() => {
    here.current = true
    return () => {
      here.current = false
    }
  }, [])
  useLayoutEffect(() => (shown ? toastsAbove(bar.current) : undefined), [shown])
  if (!shown) return null

  const groupOf = (item: AttentionItem): Group | null => {
    const line = picks.line(item)
    if (!line) return null
    return line.suggested === 'again' && onlyBack(line.question) ? 'back' : line.suggested
  }
  const accept = async () => {
    clear()
    const given = on.flatMap((line) => {
      const answer = answerOf(line)
      return answer ? [{ answer, question: line.question }] : []
    })
    try {
      const failed = await send(given)
      const keys = on.filter((l) => failed.has(l.question.acquisitionId))
      const why = (l: Line) => errorMessage(failed.get(l.question.acquisitionId))
      setReasons(Object.fromEntries(keys.map((l) => [l.key, why(l)])))
      // Its line is gone or about something else by now, or the admin is on another page.
      const only = on.length === 1 ? keys[0] : undefined
      if (only && !(here.current && stillAsks(only.question, looks))) {
        toast.error(only.question.title, {
          description: t('inbox.rowError', { message: why(only) }),
        })
      }
      // The next press is not about them again.
      picks.pickAll(
        keys.map((l) => l.key),
        false,
      )
    } catch (e) {
      fail(e, null)
    }
  }
  const words = GROUPS.filter((group) => counts[group] > 0).map((group) =>
    t(`inbox.suggestions.count.${group}`, { count: counts[group] }),
  )
  const label = words.join(', ')
  const motion = items.length === 0 ? 'leaving' : commonMotion(rows)
  const allOn = lines.every((l) => l.on)

  return (
    <MotionRow
      as="section"
      motion={motion}
      aria-labelledby={items.length > 0 ? headingId : undefined}
      className="mt-7 rounded-panel border border-line bg-night-1"
    >
      <div className="flex items-start gap-3 px-4 pt-4 pb-3">
        {lines.length > 1 && (
          <Checkbox
            className="mt-2"
            aria-label={t('inbox.suggestions.all')}
            checked={allOn ? true : on.length > 0 ? 'indeterminate' : false}
            onCheckedChange={() =>
              picks.pickAll(
                lines.map((l) => l.key),
                !allOn,
              )
            }
          />
        )}
        <div className="min-w-0 flex-1">
          <h2 id={headingId} className="type-display text-xl font-bold text-text">
            {t('inbox.suggestions.title', { count: items.length })}
          </h2>
          <p className="mt-0.5 text-sm text-text-2">{t('inbox.suggestions.hint')}</p>
          <SorterStopped />
        </div>
      </div>
      {GROUPS.map((group) => {
        const its = rows.filter(({ item }) => groupOf(item) === group)
        if (its.length === 0) return null
        return (
          <section key={group} aria-labelledby={`${headingId}-${group}`}>
            <h3
              id={`${headingId}-${group}`}
              className="border-t border-line px-4 pt-3 pb-1 text-sm font-semibold text-text-2"
            >
              {t(`inbox.suggestions.group.${group}`)}
            </h3>
            <ul className="divide-y divide-line">
              {its.map(({ key, item, motion: rowMotion }) => {
                const line = picks.line(item)
                return (
                  line && (
                    <SuggestedLine
                      key={key}
                      item={item}
                      line={line}
                      looks={looks}
                      motion={motion === 'still' ? rowMotion : 'still'}
                      open={isOpen(item.id)}
                      reason={line.on ? undefined : reasons[line.key]}
                      onToggle={() => onToggle(item.id)}
                      onPick={(change) => picks.pick(line.key, change)}
                      onResolved={() => onResolved([item.id])}
                    />
                  )
                )
              })}
            </ul>
          </section>
        )
      })}
      <div
        ref={bar}
        data-together={BAR}
        {...pressSubject(on.map((l) => l.key).join())}
        className="sticky bottom-(--bar-room) z-10 flex flex-wrap items-center gap-x-4 gap-y-2 rounded-b-panel border-t border-line bg-night-1 px-4 py-3"
      >
        <ActionButton
          variant="primary"
          className="h-auto min-h-11 whitespace-normal max-sm:w-full"
          busy={busy}
          disabled={on.length === 0}
          onClick={() => void accept()}
        >
          {label ? label.charAt(0).toUpperCase() + label.slice(1) : t('inbox.suggestions.none')}
        </ActionButton>
        {lines.filter((l) => l.on).length > MOST_ANSWERS && (
          <p className="text-sm text-text-2">
            {t('inbox.suggestions.most', { count: MOST_ANSWERS })}
          </p>
        )}
        {error && (
          <p role="alert" className="basis-full text-sm text-bad">
            {t('inbox.rowError', { message: error })}
          </p>
        )}
      </div>
    </MotionRow>
  )
}

function SuggestedLine({
  item,
  line,
  looks,
  motion,
  open,
  reason,
  onToggle,
  onPick,
  onResolved,
}: {
  item: AttentionItem
  line: Line
  looks: boolean
  motion: RowMotion
  open: boolean
  reason?: string
  onToggle: () => void
  onPick: OnPick
  onResolved: () => void
}) {
  const { t } = useTranslation('admin')
  const words = useAlbumWords()
  const boxId = useId()
  const detailsId = useId()
  const { question, answer, edition, on, fresh } = line
  const name = albumName(question)
  const back = answer === 'again' && onlyBack(question)
  return (
    <MotionRow motion={motion} data-item={item.id} className="px-4 py-3">
      <div className="flex items-center gap-3">
        <Checkbox
          id={boxId}
          aria-label={t('inbox.suggestions.tick', { title: name })}
          checked={on}
          onCheckedChange={(next) => onPick({ on: next === true })}
        />
        <label htmlFor={boxId} className="flex min-w-0 flex-1 cursor-pointer items-center gap-3">
          <PosterThumb file={question.cover} title={name} category="music" />
          <span className="min-w-0 flex-1 text-sm text-text-2">
            <span className="flex flex-wrap items-center gap-x-2 text-base">
              <span className="font-semibold break-words text-text">{name}</span>
              {fresh && <Fresh />}
            </span>
            {words.matter(question, answer, edition)}{' '}
            <span className="font-medium text-text">
              {answer === 'take'
                ? words.take(question, edition)
                : t(`inbox.suggestions.${back ? 'back' : 'again'}`)}
            </span>
            {reason && (
              <span role="alert" className="block text-bad">
                {t('inbox.rowError', { message: reason })}
              </span>
            )}
          </span>
        </label>
        <More title={name} open={open} controls={detailsId} onToggle={onToggle} />
      </div>
      <div id={detailsId}>
        <Disclosure open={open}>
          <InboxEntry value={{ id: item.id, onGone: onResolved }}>
            <LineDetails line={line} looks={looks} onPick={onPick} onResolved={onResolved} />
          </InboxEntry>
        </Disclosure>
      </div>
    </MotionRow>
  )
}

/** The other answers, the edition, why Starr asks, and the way to the request. */
function LineDetails({
  line,
  looks,
  onPick,
  onResolved,
}: {
  line: Line
  looks: boolean
  onPick: OnPick
  onResolved: () => void
}) {
  const { t } = useTranslation('admin')
  const name = useId()
  const effectsId = useId()
  const { question, answer } = line
  const { edition } = question.answer ?? {}
  const moves = movesFiles(question)
  // What the admin saw on opening: the answer is to that.
  const [seen, setSeen] = useState(question)
  const [replacing, setReplacing] = useState(false)
  const againEffects = useAgainEffects()
  const again = onlyBack(question) ? 'back' : 'again'
  return (
    <div className="flex flex-col gap-3 pt-3 pb-1 sm:pl-7">
      <fieldset className="flex flex-col gap-2">
        <legend className="sr-only">{t('inbox.suggestions.answers')}</legend>
        {edition && !moves && (
          <>
            <Choice
              name={name}
              checked={answer === 'take'}
              onChange={() => onPick({ answer: 'take', on: true })}
              label={t('decisions.asked.take.action')}
            >
              {t('decisions.why.fit', { fit: edition.fit, count: edition.tracks })}
            </Choice>
            {answer === 'take' && <EditionChoice line={line} onPick={onPick} />}
          </>
        )}
        <Choice
          name={name}
          checked={answer === 'again'}
          describedBy={answer === 'again' ? effectsId : undefined}
          onChange={() => onPick({ answer: 'again', on: true })}
          label={t(`decisions.asked.${again}.action`)}
        >
          {t('decisions.asked.again.text')}
        </Choice>
        {answer === 'again' && (
          <EffectBox id={effectsId} title={t('decisions.correct.consequences')}>
            {againEffects(question, looks).map((effect) => (
              <li key={effect}>{effect}</li>
            ))}
          </EffectBox>
        )}
      </fieldset>
      <AlbumDetails question={question}>
        {edition && moves && (
          <Button
            size="sm"
            variant="ghost"
            onClick={() => {
              setSeen(question)
              setReplacing(true)
            }}
          >
            {t('decisions.asked.take.action')}
          </Button>
        )}
        {answersTo(question, looks).offered.includes('own') && (
          <OwnFilesButton question={question} variant="ghost" />
        )}
        {question.retry && <RetrySorting question={question} onResolved={onResolved} />}
      </AlbumDetails>
      <TakeDialog
        question={seen}
        open={replacing}
        onClose={() => setReplacing(false)}
        onAnswered={() => {
          setReplacing(false)
          onResolved()
        }}
      />
    </div>
  )
}

/** Which edition the files are taken as: read when asked for, as the sorter found them. */
function EditionChoice({
  line: { question: asked, edition },
  onPick,
}: {
  line: Line
  onPick: OnPick
}) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const sorting = useSortingQuestion(asked.acquisitionId)
  const question = sorting.data?.question
  // An answer to another question would not be taken.
  const same = question?.id === asked.answer?.question
  // The sorter asks anew while this is open: its new question is read too.
  const { refetch } = sorting
  const behind = sorting.isSuccess && !same
  const wanted = asked.answer?.question
  useEffect(() => {
    if (behind) void refetch()
  }, [behind, wanted, refetch])
  const chosen = edition?.id ?? asked.answer?.edition?.id
  return (
    <div className="flex flex-col gap-2 border-l border-line pl-3 sm:ml-4">
      {(sorting.isPending || (behind && sorting.isFetching)) && (
        <p role="status" className="text-sm text-text-2">
          <UnderWay>{t('decisions.asked.take.looking')}</UnderWay>
        </p>
      )}
      {sorting.isError && (
        <p role="alert" className="text-sm text-bad">
          {errorMessage(sorting.error)}
        </p>
      )}
      {behind && !sorting.isFetching && (
        <p role="alert" className="text-sm text-warn">
          {t('common:apiErrors.sorting.outdated')}
        </p>
      )}
      {question?.changed && same && (
        <p className="text-sm text-warn">{t('decisions.asked.take.changed')}</p>
      )}
      {question && same && (
        <Editions
          question={question}
          chosen={question.candidates.find((c) => c.edition.id === chosen)}
          asked={asked}
          disabled={false}
          onChoose={(id) => {
            const one = question.candidates.find((c) => c.edition.id === id)
            if (!one) return
            onPick({
              answer: 'take',
              on: true,
              edition: {
                id,
                date: one.edition.date,
                tracks: one.tracks,
                missing: one.missing,
              },
            })
          }}
        />
      )}
    </div>
  )
}

import { type ReactNode, useId } from 'react'
import { useTranslation } from 'react-i18next'

import { useAcquisitionServices } from '@/api/acquisitionServices'
import { useApiErrorMessage } from '@/api/errors'
import { useAdminRequest } from '@/api/requests'
import type { AlbumQuestion } from '@/api/sorting'
import { TechnicalDetails } from '@/components/TechnicalDetails'
import { albumStory } from '@/lib/albumStory'
import { answersTo, onlyBack } from '@/lib/albumQuestion'

import { AnswerButton } from '../inbox/AnswerButton'
import { OwnFilesButton, useAgainEffects, useAgainInShort } from './AnswerDialog'
import { DecisionReasons } from './DecisionReasons'
import { useDecisionText } from './text'
import { Why } from './Why'

/*
 * An album at which the sorter waits for an admin: one question, a suggestion and at most three
 * answers, as the opened request shows it. The Inbox has its lines in `../inbox/albums.tsx`.
 */

/** Until the services are known, one of them is taken to look: the buttons shall not jump. */
function useAnswers(question: AlbumQuestion) {
  const services = useAcquisitionServices().data
  const looks = services?.some((s) => s.role === 'adapter' && s.state !== 'paused') ?? true
  return { ...answersTo(question, looks), looks }
}

/** What came, what is wrong with it, and what Starr suggests. */
export function AskedText({
  question,
  againId,
}: {
  question: AlbumQuestion
  /** Of the line that describes the button for "get it again". */
  againId: string
}) {
  const { t } = useTranslation('admin')
  const text = useDecisionText()
  const { offered, suggested, byHand, looks } = useAnswers(question)
  const inShort = useAgainInShort()
  const { answer, service, came, available, code } = question
  const edition = answer?.edition
  let suggestion = ''
  if (suggested === 'take') {
    suggestion =
      answer?.oldFiles != null
        ? t('decisions.asked.suggest.replace', { count: answer.oldFiles })
        : t('decisions.asked.suggest.take', { fit: edition?.fit, count: edition?.tracks ?? 0 })
  } else if (suggested) {
    const back = suggested === 'again' && onlyBack(question)
    suggestion = t(`decisions.asked.suggest.${back ? 'back' : suggested}`)
  }
  return (
    <div className="flex max-w-prose flex-col gap-1 text-sm break-words text-text-2">
      <p>
        {service && (came === 'revived' || came === 'brought')
          ? t(`decisions.asked.came.${came === 'revived' ? 'revivedFrom' : 'broughtBy'}`, {
              service,
            })
          : t(`decisions.asked.came.${came}`)}{' '}
        <span className="text-text">{text.asked(code, came === 'own')}</span>
      </p>
      {available && <p>{t('decisions.asked.available')}</p>}
      {byHand && <p>{t(`decisions.asked.byHand.${byHand}`)}</p>}
      {suggestion && <p className="text-text">{suggestion}</p>}
      {/* It is given at once: what matters most of it stands here before, the rest under "Why?". */}
      {offered.includes('again') && (
        <p id={againId}>
          {t('decisions.asked.label', {
            answer: t(`decisions.asked.${onlyBack(question) ? 'back' : 'again'}.action`),
            title: inShort(question, looks),
          })}
        </p>
      )}
    </div>
  )
}

/** The same reasons as at the request, read once somebody asks for them. */
export function AskedWhy({
  question,
  children,
}: {
  question: AlbumQuestion
  children?: ReactNode
}) {
  return (
    <Why title={question.title}>
      <AskedReasons question={question} />
      {children}
    </Why>
  )
}

/** All that comes of "get it again", where it is one of the answers. */
export function AgainEffects({ question }: { question: AlbumQuestion }) {
  const { t } = useTranslation('admin')
  const { offered, looks } = useAnswers(question)
  const againEffects = useAgainEffects()
  const titleId = useId()
  if (!offered.includes('again')) return null
  return (
    <div className="flex flex-col gap-1.5 pt-2 text-sm">
      <p id={titleId} className="font-semibold text-text">
        {t('decisions.asked.label', {
          answer: t(`decisions.asked.${onlyBack(question) ? 'back' : 'again'}.action`),
          title: t('decisions.correct.consequences'),
        })}
      </p>
      <ul
        aria-labelledby={titleId}
        className="flex list-disc flex-col gap-1 pl-5 text-text-2 marker:text-text-3"
      >
        {againEffects(question, looks).map((effect) => (
          <li key={effect}>{effect}</li>
        ))}
      </ul>
    </div>
  )
}

function AskedReasons({ question }: { question: AlbumQuestion }) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const { acquisitionId, requestId = null, message } = question
  const detail = useAdminRequest(requestId)
  const story = detail.data && albumStory(detail.data, acquisitionId)
  return (
    <>
      {detail.isLoading && (
        <p role="status" className="text-sm text-text-2">
          {t('common:status.loading')}
        </p>
      )}
      {detail.isError && (
        <p role="alert" className="text-sm text-bad">
          {errorMessage(detail.error)}
        </p>
      )}
      {story && story.deliveries.length > 0 && <DecisionReasons story={story} />}
      {message && <TechnicalDetails text={message} />}
      {!message && story?.deliveries.length === 0 && (
        <p className="text-sm text-text-2">{t('decisions.asked.noReasons')}</p>
      )}
    </>
  )
}

/**
 * The answers as buttons, the suggested one first, with the words and the undo of the Inbox.
 * `onAnswered`: the question is settled.
 */
export function AskedAnswers({
  question,
  main,
  againId,
  onAnswered,
}: {
  question: AlbumQuestion
  againId: string
  /** Of the suggested one; the others are quiet. */
  main: 'primary' | 'secondary'
  onAnswered: () => void
}) {
  const { offered, suggested, looks } = useAnswers(question)
  const words = offered.flatMap((answer) =>
    answer === 'take' && question.answer?.oldFiles != null ? [answer, 'keep_old' as const] : answer,
  )
  return words.map((word) => {
    const variant = word === suggested ? main : 'ghost'
    return word === 'own' ? (
      <OwnFilesButton key={word} question={question} variant={variant} />
    ) : (
      <AnswerButton
        key={word}
        word={word}
        question={question}
        looks={looks}
        describedBy={word === 'again' ? againId : undefined}
        variant={variant}
        onResolved={onAnswered}
      />
    )
  })
}

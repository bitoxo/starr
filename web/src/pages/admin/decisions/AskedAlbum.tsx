import { type ReactNode, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { useAcquisitionServices } from '@/api/acquisitionServices'
import { useApiErrorMessage } from '@/api/errors'
import { useAdminRequest } from '@/api/requests'
import type { AlbumQuestion } from '@/api/sorting'
import { TechnicalDetails } from '@/components/TechnicalDetails'
import { Button } from '@/components/ui/button'
import { albumStory } from '@/lib/albumStory'
import { type Answer, answersTo, onlyBack } from '@/lib/albumQuestion'

import { AnswerButton } from '../inbox/AnswerButton'
import { AnswerDialog } from './AnswerDialog'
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
export function AskedText({ question }: { question: AlbumQuestion }) {
  const { t } = useTranslation('admin')
  const text = useDecisionText()
  const { suggested, byHand } = useAnswers(question)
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
    </div>
  )
}

/** The same reasons as at the request, read once somebody asks for them. */
export function AskedWhy({ question }: { question: AlbumQuestion }) {
  return (
    <Why title={question.title}>
      <AskedReasons question={question} />
    </Why>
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
 * The answers as buttons, the suggested one first. Each opens a dialog that says what happens to
 * the files before anything does; only that old files stay needs none, as it can be undone. `onAnswered`: the question is settled.
 */
export function AskedAnswers({
  question,
  main,
  onAnswered,
}: {
  question: AlbumQuestion
  /** Of the suggested one; the others are quiet. */
  main: 'primary' | 'secondary'
  onAnswered: () => void
}) {
  const { t } = useTranslation('admin')
  const { offered, suggested, looks } = useAnswers(question)
  const [open, setOpen] = useState<Answer | null>(null)
  // What the admin saw on opening: the answer is to that, also if the sorter asks anew meanwhile.
  const [seen, setSeen] = useState<{ answer: Answer; question: AlbumQuestion } | null>(null)
  const old = question.answer?.oldFiles != null
  const action = (answer: Answer) =>
    answer === 'take' && old
      ? t('inbox.yours.replace')
      : t(`decisions.asked.${answer === 'again' && onlyBack(question) ? 'back' : answer}.action`)
  const buttons: ReactNode[] = offered.map((answer) => (
    <Button
      key={answer}
      size="sm"
      variant={answer === suggested ? main : 'ghost'}
      aria-label={t('decisions.asked.label', {
        answer: action(answer),
        title: question.title,
      })}
      onClick={() => {
        setSeen({ answer, question })
        setOpen(answer)
      }}
    >
      {action(answer)}
    </Button>
  ))
  if (old) {
    buttons.splice(
      offered.indexOf('take') + 1,
      0,
      <AnswerButton
        key="keep_old"
        word="keep_old"
        question={question}
        looks={looks}
        onResolved={onAnswered}
      />,
    )
  }
  return (
    <>
      {buttons}
      {seen && (
        <AnswerDialog
          answer={seen.answer}
          question={seen.question}
          searched={looks}
          open={open !== null}
          onClose={() => setOpen(null)}
          onAnswered={() => {
            setOpen(null)
            onAnswered()
          }}
        />
      )}
    </>
  )
}

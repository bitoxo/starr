import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useApiErrorMessage } from '@/api/errors'
import type { AlbumAnswer, AlbumQuestion } from '@/api/sorting'
import { ActionButton } from '@/components/ActionButton'
import { onlyBack } from '@/lib/albumQuestion'
import { askedKey } from '@/lib/inbox'
import { pressSubject } from '@/lib/pressGuard'

import { TakeDialog } from '../decisions/AnswerDialog'
import { useActionError } from './useActionError'
import { useAnswers } from './useAnswers'

export type Word = 'take' | 'keep_old' | 'again'

/**
 * One answer to the sorter, in the Inbox and at the opened request. One that moves nothing in the
 * music folder is given at once and can be undone; for the others a dialog names the files first.
 */
export function AnswerButton({
  word,
  question,
  looks,
  variant = 'ghost',
  describedBy,
  onResolved,
}: {
  word: Word
  question: AlbumQuestion
  looks: boolean
  variant?: 'primary' | 'secondary' | 'ghost'
  /** The id of the text that says what comes of it. */
  describedBy?: string
  onResolved: () => void
}) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const { send, stillAsks, busy } = useAnswers(onResolved)
  const { error, clear, fail } = useActionError()
  // An error belongs to the question it came with.
  const key = askedKey(question, looks)
  const [about, setAbout] = useState(key)
  if (about !== key) {
    setAbout(key)
    clear()
  }
  // What the admin saw on opening: the answer is to that, also if the sorter asks anew meanwhile.
  const [seen, setSeen] = useState<AlbumQuestion | null>(null)
  const [open, setOpen] = useState(false)
  const { acquisitionId, delivery, answer, title } = question
  const label =
    word === 'again'
      ? t(`decisions.asked.${onlyBack(question) ? 'back' : 'again'}.action`)
      : word === 'keep_old'
        ? t('inbox.yours.keep')
        : t(answer?.oldFiles != null ? 'inbox.yours.replace' : 'decisions.asked.take.action')

  const give = async (given: AlbumAnswer) => {
    clear()
    try {
      const reasons = await send([{ answer: given, question }])
      const reason = reasons.get(acquisitionId)
      if (!reason) return
      if (stillAsks(question, looks)) fail(reason, title)
      else {
        toast.error(title, { description: t('inbox.rowError', { message: errorMessage(reason) }) })
      }
    } catch (e) {
      fail(e, title)
    }
  }
  const press = () => {
    if (word === 'again') void give({ answer: word, acquisitionId, delivery })
    else if (word === 'keep_old') {
      if (answer) void give({ answer: word, acquisitionId, question: answer.question })
    } else {
      setSeen(question)
      setOpen(true)
    }
  }
  return (
    <>
      <ActionButton
        size="sm"
        variant={variant}
        busy={busy}
        {...pressSubject(key)}
        aria-label={t('decisions.asked.label', { answer: label, title })}
        aria-describedby={describedBy}
        onClick={press}
      >
        {label}
      </ActionButton>
      {error && (
        <p role="alert" className="basis-full text-sm text-bad">
          {t('inbox.rowError', { message: error })}
        </p>
      )}
      {seen && (
        <TakeDialog
          question={seen}
          open={open}
          onClose={() => setOpen(false)}
          onAnswered={() => {
            setOpen(false)
            onResolved()
          }}
        />
      )}
    </>
  )
}

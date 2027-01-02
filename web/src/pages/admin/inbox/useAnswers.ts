import { useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import type { AdminAttention } from '@/api/attention'
import { ApiError, errorCode, useApiErrorMessage } from '@/api/errors'
import { REQUESTS } from '@/api/requests'
import {
  type AlbumAnswer,
  type AlbumQuestion,
  useAnswerAlbums,
  useTakeBackAnswers,
} from '@/api/sorting'
import { onlyBack } from '@/lib/albumQuestion'
import { ATTENTION_KEY } from '@/lib/attention'
import { askedKey } from '@/lib/inbox'
import { firstHeading, focusElement } from '@/lib/returnFocus'
import { showUndoToast } from '@/lib/undo'

import { rowOf } from './useKeptFocus'

export interface Given {
  answer: AlbumAnswer
  question: AlbumQuestion
}

/**
 * Answers to the sorter that move nothing in the music folder: given without a question back, with
 * an undo for as long as the server waits. `onSettled`: these albums no longer ask, before it is
 * told; not all of them by this answer.
 * `send` resolves to why single ones were not possible; it rejects if nothing was sent.
 */
export function useAnswers(onSettled: (acquisitionIds: number[]) => void) {
  const { t } = useTranslation('admin')
  const client = useQueryClient()
  const answerAlbums = useAnswerAlbums()
  const takeBackAnswers = useTakeBackAnswers()
  const errorMessage = useApiErrorMessage()

  const readAgain = () => {
    void client.invalidateQueries({ queryKey: ATTENTION_KEY })
    void client.invalidateQueries({ queryKey: REQUESTS })
  }

  const takeBack = async (id: string, acquisitionIds: number[]) => {
    try {
      await takeBackAnswers.mutateAsync(id)
      toast(t('inbox.answers.undone'))
    } catch (error) {
      // Too late is no fault, and its text says so.
      if (errorCode(error) === 'sorting.too_late') toast(errorMessage(error))
      else toast.error(errorMessage(error))
    }
    void client.invalidateQueries({ queryKey: REQUESTS })
    await client.invalidateQueries({ queryKey: ATTENTION_KEY })
    // The press was on the message, which goes: on to the first question that is back, once drawn.
    setTimeout(() => {
      const active = document.activeElement
      if (active && active !== document.body && !active.closest('[data-sonner-toast]')) return
      const back = acquisitionIds.map((one) => rowOf(`album-question:${one}`)).find(Boolean)
      const to = back ?? firstHeading()
      if (to) focusElement(to, { quiet: true })
    })
  }

  /** One album by its name and what becomes of it, several by their number. */
  const message = (given: Given[], taken: number[], outdated: number, impossible: number) => {
    const only = given.length === 1 ? given[0] : undefined
    if (only && taken.length === 1) {
      const { answer } = only.answer
      const word = answer === 'again' && onlyBack(only.question) ? 'back' : answer
      return t(`inbox.answers.done.${word}`, { title: only.question.title })
    }
    if (only && outdated === 1) return t('inbox.answers.changed', { title: only.question.title })
    return `${[
      t('inbox.answers.taken', { count: taken.length }),
      outdated > 0 && t('inbox.answers.outdated', { count: outdated }),
      impossible > 0 && t('inbox.answers.impossible', { count: impossible }),
    ]
      .filter(Boolean)
      .join(', ')}.`
  }

  /** Whether the album still asks this, also if the page shows an older list. */
  const stillAsks = (question: AlbumQuestion, looks: boolean) =>
    client
      .getQueryData<AdminAttention>(ATTENTION_KEY)
      ?.items.some(
        ({ albumQuestion: now }) => now && askedKey(now, looks) === askedKey(question, looks),
      ) === true

  const send = async (given: Given[]): Promise<Map<number, ApiError>> => {
    const { results, undo } = await answerAlbums.mutateAsync(given.map(({ answer }) => answer))
    const of = (result: string) => results.filter((one) => one.result === result)
    const taken = of('taken').map(({ acquisitionId }) => acquisitionId)
    const reasons = new Map(
      of('impossible').map((one) => [
        one.acquisitionId,
        new ApiError(one.code ?? 'sorting.outdated', 409),
      ]),
    )
    // The list is read again before the answer comes here: what was settled elsewhere is gone.
    const asked = new Set(
      client
        .getQueryData<AdminAttention>(ATTENTION_KEY)
        ?.items.map((i) => i.albumQuestion?.acquisitionId),
    )
    const settled = results
      .filter((one) => one.result === 'taken' || !asked.has(one.acquisitionId))
      .map(({ acquisitionId }) => acquisitionId)
    if (settled.length > 0) onSettled(settled)
    else readAgain()
    // Why a single one was not possible is for the caller to tell, where it was asked.
    if (given.length > 1 || reasons.size === 0) {
      const text = message(given, taken, of('outdated').length, reasons.size)
      if (undo && undo.until > Date.now() + 1000) {
        showUndoToast({
          message: text,
          until: undo.until,
          onUndo: () => void takeBack(undo.id, taken),
        })
      } else toast(text)
    }
    return reasons
  }

  return { send, stillAsks, busy: answerAlbums.isPending }
}

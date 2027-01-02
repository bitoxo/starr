import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useApiErrorMessage } from '@/api/errors'
import { type SorterDelivery, usePutBack, useWrongAlbum } from '@/api/sorting'
import { ActionButton } from '@/components/ActionButton'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import type { Choices } from '@/lib/albumStory'
import { formatDateTime } from '@/lib/format'

import { ChooseEdition } from './ChooseEdition'
import { EffectBox } from './parts'
import { useServerNames } from './servers'

/** An album whose files an admin can correct. */
export interface CorrectableAlbum {
  acquisitionId: number
  title: string
  /** The state of the files the admin sees. */
  run?: string
  choices: Choices
}

/** A number: that delivery, set aside before, has the right files. */
export type Problem = 'wrong' | 'edition' | 'poor' | number

/**
 * The admin has named the problem, not the technique. Before anything happens the dialog says what
 * becomes of the files and what cannot be brought back.
 */
export function CorrectAlbumDialog({
  album,
  problem,
  changed,
  open,
  onClose,
}: {
  album: CorrectableAlbum
  problem: Problem
  /** The files are others by now than those of `album`. */
  changed: boolean
  open: boolean
  onClose: () => void
}) {
  const { acquisitionId: id, title, run } = album
  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="max-w-lg">
        {problem === 'edition' && run ? (
          // It moves nothing before the admin has seen what each edition changes.
          <ChooseEdition id={id} title={title} run={run} onBack={onClose} onDone={onClose} />
        ) : (
          <Correct album={album} problem={problem} changed={changed} onClose={onClose} />
        )}
      </DialogContent>
    </Dialog>
  )
}

function Correct({
  album,
  problem,
  changed,
  onClose,
}: {
  album: CorrectableAlbum
  problem: Problem
  changed: boolean
  onClose: () => void
}) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const wrongAlbum = useWrongAlbum()
  const putBack = usePutBack()
  const [error, setError] = useState<string | null>(null)
  const { acquisitionId: id, title, run, choices } = album
  const busy = wrongAlbum.isPending || putBack.isPending
  const delivery = choices.take.find((d) => d.delivery === problem)
  const text = typeof problem === 'number' ? 'take' : problem

  const confirm = async () => {
    if (busy) return
    if (changed) {
      setError(t('common:apiErrors.acquisitions.outdated'))
      return
    }
    setError(null)
    try {
      if (typeof problem === 'number') {
        await putBack.mutateAsync({ id, run, delivery: problem })
      } else if (problem !== 'edition') {
        // A word on what the sorter asks about says nothing of the files in the folder.
        const about = problem === 'wrong' && choices.wrong !== 'files' ? undefined : run
        await wrongAlbum.mutateAsync({ id, reason: problem, run: about })
      }
    } catch (e) {
      setError(errorMessage(e))
      return
    }
    const done = problem === 'wrong' && stays(choices) ? 'question' : text
    if (done !== 'edition') toast(t(`decisions.correct.${done}.done`, { title }))
    onClose()
  }

  return (
    <form
      noValidate
      className="flex flex-col gap-5"
      onSubmit={(e) => {
        e.preventDefault()
        void confirm()
      }}
    >
      <DialogHeader>
        <DialogTitle>
          {t('decisions.correct.title', {
            title,
            problem: t(`decisions.correct.${text}.name`, { service: delivery?.service }),
          })}
        </DialogTitle>
        <DialogDescription>
          {t(`decisions.correct.${text}.hint`, { when: delivery && takenOn(delivery) })}
        </DialogDescription>
      </DialogHeader>
      <DialogBody>
        <Effects problem={problem} choices={choices} />
        {error && (
          <p role="alert" className="text-sm text-bad">
            {error}
          </p>
        )}
      </DialogBody>
      <DialogFooter>
        <Button type="button" variant="ghost" onClick={onClose}>
          {t('common:actions.cancel')}
        </Button>
        <ActionButton type="submit" variant="primary" busy={busy}>
          {t(`decisions.correct.${text}.confirm`)}
        </ActionButton>
      </DialogFooter>
    </form>
  )
}

/** Only what came later goes back: the album stays available. */
const stays = (choices: Choices) => choices.arrived && choices.wrong === 'question'

export const takenOn = ({ broughtAt }: SorterDelivery) =>
  broughtAt ? formatDateTime(broughtAt) : '–'

/** What comes of a choice, before it is made. */
function Effects({ problem, choices }: { problem: Problem; choices: Choices }) {
  const { t } = useTranslation('admin')
  const servers = useServerNames()
  const lost = t('decisions.correct.effect.lost', { servers })
  const effect = (key: 'bin' | 'question' | 'untouched') => t(`decisions.correct.effect.${key}`)
  const lines =
    problem === 'wrong'
      ? [
          effect(choices.wrong === 'files' ? 'bin' : (choices.wrong ?? 'untouched')),
          choices.wrong === 'files' && choices.oldReturn && t('decisions.correct.effect.oldReturn'),
          t(`decisions.correct.effect.${stays(choices) ? 'stillThere' : 'wantedAgain'}`),
          t('decisions.correct.effect.notAgain'),
          choices.wrong === 'files' && lost,
        ]
      : problem === 'poor'
        ? [
            t(`decisions.correct.effect.${choices.arrived ? 'poorStay' : 'poorStayThere'}`),
            t('decisions.correct.effect.poorReplace'),
            t('decisions.correct.effect.notAgain'),
            lost,
          ]
        : [
            t('decisions.correct.effect.takeSorted'),
            choices.there && t('decisions.correct.effect.takeReplace'),
            choices.there && lost,
          ]
  return (
    <EffectBox title={t('decisions.correct.consequences')}>
      {lines
        .filter((line) => line !== false)
        .map((line) => (
          <li key={line}>{line}</li>
        ))}
    </EffectBox>
  )
}

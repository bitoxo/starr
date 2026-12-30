import { Fragment, useId, useState } from 'react'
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
import { Choice, EffectBox } from './parts'
import { useServerNames } from './servers'

/** An album whose files an admin can correct. */
export interface CorrectableAlbum {
  acquisitionId: number
  title: string
  /** The state of the files the admin sees. */
  run?: string
  choices: Choices
}

type Problem = 'wrong' | 'edition' | 'poor' | number

/**
 * "Something wrong?": the admin names the problem, not the technique. Offered is only what the
 * server takes for this album now, and each choice says before what happens to the files and what
 * cannot be brought back.
 */
export function CorrectAlbumDialog({
  album,
  changed,
  open,
  onClose,
}: {
  album: CorrectableAlbum
  /** The files are others by now than those of `album`. */
  changed: boolean
  open: boolean
  onClose: () => void
}) {
  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="max-w-lg">
        <Correct album={album} changed={changed} onClose={onClose} />
      </DialogContent>
    </Dialog>
  )
}

function Correct({
  album,
  changed,
  onClose,
}: {
  album: CorrectableAlbum
  changed: boolean
  onClose: () => void
}) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const wrongAlbum = useWrongAlbum()
  const putBack = usePutBack()
  const [chosen, setChosen] = useState<Problem | null>(null)
  const [editions, setEditions] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const name = useId()
  const effectsId = useId()
  const { acquisitionId: id, title, run, choices } = album
  const busy = wrongAlbum.isPending || putBack.isPending

  if (editions && run) {
    return (
      <ChooseEdition
        id={id}
        title={title}
        run={run}
        onBack={() => setEditions(false)}
        onDone={onClose}
      />
    )
  }

  const options: { problem: Problem; name: string; hint: string; confirm: string }[] = [
    ...(['wrong', 'edition', 'poor'] as const)
      .filter((problem) => choices[problem])
      .map((problem) => ({
        problem,
        name: t(`decisions.correct.${problem}.name`),
        hint: t(`decisions.correct.${problem}.hint`),
        confirm: t(`decisions.correct.${problem}.confirm`),
      })),
    ...choices.take.map((delivery) => ({
      problem: delivery.delivery,
      name: t('decisions.correct.take.name', { service: delivery.service }),
      hint: t('decisions.correct.take.hint', { when: takenOn(delivery) }),
      confirm: t('decisions.correct.take.confirm'),
    })),
  ]
  const option = options.find((one) => one.problem === chosen)

  const confirm = async () => {
    if (!option || busy) return
    if (changed) {
      setError(t('common:apiErrors.acquisitions.outdated'))
      return
    }
    const { problem } = option
    if (problem === 'edition') {
      setEditions(true)
      return
    }
    setError(null)
    try {
      if (typeof problem === 'number') {
        await putBack.mutateAsync({ id, run, delivery: problem })
      } else {
        // A word on what the sorter asks about says nothing of the files in the folder.
        const about = problem === 'wrong' && choices.wrong !== 'files' ? undefined : run
        await wrongAlbum.mutateAsync({ id, reason: problem, run: about })
      }
    } catch (e) {
      setError(errorMessage(e))
      return
    }
    const done =
      typeof problem === 'number'
        ? 'take'
        : problem === 'wrong' && stays(choices)
          ? 'question'
          : problem
    toast(t(`decisions.correct.${done}.done`, { title }))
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
        <DialogTitle>{t('decisions.correct.title', { title })}</DialogTitle>
        <DialogDescription>{t('decisions.correct.description')}</DialogDescription>
      </DialogHeader>
      <DialogBody>
        <fieldset className="flex flex-col gap-2" disabled={busy}>
          <legend className="sr-only">{t('decisions.correct.problems')}</legend>
          {options.map(({ problem, name: label, hint }) => (
            <Fragment key={problem}>
              <Choice
                name={name}
                checked={problem === chosen}
                describedBy={problem === chosen ? effectsId : undefined}
                onChange={() => {
                  setChosen(problem)
                  setError(null)
                }}
                label={label}
              >
                {hint}
              </Choice>
              {problem === chosen && <Effects id={effectsId} problem={problem} choices={choices} />}
            </Fragment>
          ))}
        </fieldset>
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
        <ActionButton type="submit" variant="primary" busy={busy} disabled={!option}>
          {option?.confirm ?? t('decisions.correct.next')}
        </ActionButton>
      </DialogFooter>
    </form>
  )
}

/** Only what came later goes back: the album stays available. */
const stays = (choices: Choices) => choices.arrived && choices.wrong === 'question'

const takenOn = ({ broughtAt }: SorterDelivery) => (broughtAt ? formatDateTime(broughtAt) : '–')

/** What comes of a choice, before it is made. */
function Effects({ id, problem, choices }: { id: string; problem: Problem; choices: Choices }) {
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
        : problem === 'edition'
          ? [t('decisions.correct.effect.edition')]
          : [
              t('decisions.correct.effect.takeSorted'),
              choices.there && t('decisions.correct.effect.takeReplace'),
              choices.there && lost,
            ]
  return (
    <EffectBox id={id} title={t('decisions.correct.consequences')}>
      {lines
        .filter((line) => line !== false)
        .map((line) => (
          <li key={line}>{line}</li>
        ))}
    </EffectBox>
  )
}

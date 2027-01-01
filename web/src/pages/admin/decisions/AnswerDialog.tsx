import { Fragment, type ReactNode, useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useAcquisitionServices } from '@/api/acquisitionServices'
import { useApiErrorMessage } from '@/api/errors'
import {
  type AlbumQuestion,
  type SortingCandidate,
  type SortingQuestion,
  type SortingReplacement,
  useReplaceOldFiles,
  useSendBack,
  useSortingQuestion,
  useTakeAsEdition,
} from '@/api/sorting'
import { ActionButton } from '@/components/ActionButton'
import { CopyButton } from '@/components/CopyButton'
import { Spinner } from '@/components/Spinner'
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
import { type Answer, onlyBack, ownFolder } from '@/lib/albumQuestion'

import { useActionError } from '../inbox/useActionError'
import { EditionFacts } from './ChooseEdition'
import { Choice, EffectBox } from './parts'
import { useServerNames } from './servers'
import { useDecisionText, useNames } from './text'

/** Names of tracks and files shown before "and 3 more". */
const SHOWN = 5

interface Asked {
  question: AlbumQuestion
  onClose: () => void
  onAnswered: () => void
}

interface Form extends Asked {
  /** The answer is on its way. */
  onBusy: (busy: boolean) => void
}

/** What comes of one answer to the sorter, and the word that makes it so. */
export function AnswerDialog({
  answer,
  open,
  searched,
  ...asked
}: Asked & {
  answer: Answer
  open: boolean
  /** Some service would look for the album again. */
  searched: boolean
}) {
  // Closed before the server said something, nobody would hear what came of it.
  const [busy, setBusy] = useState(false)
  const onClose = () => !busy && asked.onClose()
  const form = { ...asked, onClose, onBusy: setBusy }
  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="max-w-lg">
        {answer === 'take' ? (
          <Take {...form} />
        ) : answer === 'own' ? (
          <OwnFiles
            acquisitionId={asked.question.acquisitionId}
            title={asked.question.title}
            asked={asked.question.came === 'own' ? 'again' : 'first'}
            onClose={asked.onClose}
          />
        ) : (
          <Again {...form} searched={searched} />
        )}
      </DialogContent>
    </Dialog>
  )
}

/** The sorter carries an answer out itself: one that stands still does nothing. */
export function SorterStopped() {
  const { t } = useTranslation('admin')
  const sorter = useAcquisitionServices().data?.find((s) => s.role === 'sorter')
  const stopped = sorter?.state === 'paused' || sorter?.state === 'silent' ? sorter.state : null
  return stopped && <p className="text-sm text-warn">{t(`decisions.pending.${stopped}`)}</p>
}

function Problem({ error }: { error: unknown }) {
  const errorMessage = useApiErrorMessage()
  return (
    error != null && (
      <p role="alert" className="text-sm text-bad">
        {errorMessage(error)}
      </p>
    )
  )
}

/** Take the files as they are: as one of the editions, or in the place of old ones. */
function Take({ question: asked, onClose, onAnswered, onBusy }: Form) {
  const { t } = useTranslation(['admin', 'common'])
  const { acquisitionId: id, title } = asked
  const sorting = useSortingQuestion(id)
  const edition = useTakeAsEdition()
  const replace = useReplaceOldFiles()
  // While it is open the dialog says it itself.
  const { fail } = useActionError()
  const [chosen, setChosen] = useState<string | null>(null)
  const question = sorting.data?.question
  const old = question?.replacement
  // The likeliest one, until the admin says otherwise.
  const candidate =
    question?.candidates.find((c) => c.edition.id === chosen) ?? question?.candidates[0]
  const ready = question != null && (old != null || candidate != null)
  const busy = edition.isPending || replace.isPending
  const failed = edition.error ?? replace.error

  const confirm = () => {
    if (!question || busy) return
    const answer = old
      ? replace.mutateAsync({ id, question: question.id })
      : candidate &&
        edition.mutateAsync({ id, question: question.id, edition: candidate.edition.id })
    if (!answer) return
    onBusy(true)
    // Not `mutate` with callbacks: the card may be gone by then, and they with it.
    void answer
      .then(
        () => {
          const fills = asked.available && asked.came === 'own' && !old
          toast(t(`decisions.asked.take.${fills ? 'told' : 'done'}`, { title }))
          onAnswered()
        },
        (e: unknown) => fail(e, title),
      )
      .finally(() => onBusy(false))
  }

  return (
    <form
      noValidate
      className="flex flex-col gap-5"
      onSubmit={(e) => {
        e.preventDefault()
        confirm()
      }}
    >
      <DialogHeader>
        <DialogTitle>
          {t(
            asked.answer?.oldFiles != null
              ? 'decisions.asked.replace.title'
              : 'decisions.asked.take.title',
            { title },
          )}
        </DialogTitle>
        <DialogDescription>
          {t(
            asked.answer?.oldFiles != null
              ? 'decisions.asked.replace.text'
              : 'decisions.asked.take.text',
          )}
        </DialogDescription>
      </DialogHeader>
      <DialogBody>
        <div role="status" className="empty:hidden">
          {sorting.isFetching && (
            <p className="flex items-center gap-3 text-sm text-text-2">
              <Spinner className="size-4 shrink-0" />
              {t('decisions.asked.take.looking')}
            </p>
          )}
        </div>
        {!sorting.isFetching && ready && (
          <>
            {question.changed && (
              <p className="text-sm text-warn">{t('decisions.asked.take.changed')}</p>
            )}
            {old ? (
              <OldFiles old={old} />
            ) : (
              <Editions
                question={question}
                chosen={candidate}
                asked={asked}
                disabled={busy}
                onChoose={(next) => {
                  setChosen(next)
                  edition.reset()
                }}
              />
            )}
            <SorterStopped />
          </>
        )}
        {sorting.isError && !sorting.isFetching ? (
          <Problem error={sorting.error} />
        ) : (
          !sorting.isFetching &&
          !ready && (
            <p role="alert" className="text-sm text-bad">
              {t('common:apiErrors.sorting.outdated')}
            </p>
          )
        )}
        <Problem error={failed} />
      </DialogBody>
      <DialogFooter>
        <Button type="button" variant="ghost" disabled={busy} onClick={onClose}>
          {t('common:actions.cancel')}
        </Button>
        {failed || sorting.isError ? (
          <ActionButton
            type="button"
            busy={sorting.isFetching}
            doing="loading"
            onClick={() => {
              edition.reset()
              replace.reset()
              setChosen(null)
              void sorting.refetch()
            }}
          >
            {t('decisions.asked.take.reload')}
          </ActionButton>
        ) : (
          <ActionButton
            type="submit"
            variant="primary"
            busy={busy}
            disabled={!ready || sorting.isFetching}
          >
            {t(old ? 'decisions.asked.replace.confirm' : 'decisions.asked.take.confirm')}
          </ActionButton>
        )}
      </DialogFooter>
    </form>
  )
}

/** Each edition the files can be, and what comes of taking them as it. */
export function Editions({
  question,
  chosen,
  asked: { available, came, searching },
  disabled,
  onChoose,
}: {
  question: SortingQuestion
  chosen?: SortingCandidate
  asked: AlbumQuestion
  disabled: boolean
  onChoose: (edition: string) => void
}) {
  const { t } = useTranslation('admin')
  const text = useDecisionText()
  const names = useNames()
  const servers = useServerNames()
  const name = useId()
  const effectsId = useId()
  const { candidates, editionsKnown } = question
  // Nothing the album has goes for files of the admin: they only fill what it lacks.
  const own = came === 'own'
  const fills = available && own
  return (
    <fieldset className="flex flex-col gap-2" disabled={disabled}>
      <legend className="sr-only">{t('decisions.asked.take.editions')}</legend>
      {!editionsKnown && (
        <p className="mb-2 text-sm text-text-2">{t('decisions.editions.notKnown')}</p>
      )}
      {candidates.map((one) => (
        <Fragment key={one.edition.id}>
          <Choice
            name={name}
            checked={one === chosen}
            describedBy={one === chosen ? effectsId : undefined}
            onChange={() => onChoose(one.edition.id)}
            label={
              one.edition.date || one.edition.title
                ? text.edition({ date: one.edition.date, tracks: one.tracks })
                : t('decisions.editions.unnamed', { id: one.edition.id.slice(0, 8) })
            }
          >
            <EditionFacts edition={one.edition} fit={one.fit} tracks={one.tracks} />
          </Choice>
          {one === chosen && (
            <EffectBox id={effectsId} title={t('decisions.correct.consequences')}>
              {!fills && (
                <li>
                  {one.missing.count > 0
                    ? t('decisions.editions.missing', { names: names(one.missing, SHOWN) })
                    : t('decisions.editions.nothingMissing')}
                </li>
              )}
              {one.left.count > 0 && (
                <li>{t('decisions.asked.take.left', { names: names(one.left, SHOWN) })}</li>
              )}
              {fills ? (
                <>
                  <li>{t('decisions.asked.take.fills')}</li>
                  <li>{t('decisions.asked.take.otherThere')}</li>
                </>
              ) : (
                <li>
                  {t(
                    one.missing.count > 0 && !available
                      ? 'decisions.asked.take.part'
                      : 'decisions.correct.effect.takeSorted',
                  )}
                </li>
              )}
              {available && !own && (
                <>
                  <li>{t('decisions.correct.effect.takeReplace')}</li>
                  <li>{t('decisions.correct.effect.lost', { servers })}</li>
                </>
              )}
              {searching && <li>{t('decisions.asked.take.endsSearch')}</li>}
            </EffectBox>
          )}
        </Fragment>
      ))}
    </fieldset>
  )
}

/** Every file that goes, by its name: nobody agrees to a number. */
function OldFiles({ old }: { old: SortingReplacement }) {
  const { t } = useTranslation('admin')
  const servers = useServerNames()
  const headingId = useId()
  return (
    <>
      <div className="flex flex-col gap-2">
        <h3 id={headingId} className="text-sm font-semibold break-words text-text">
          {t('decisions.asked.replace.files', { count: old.count, folder: old.folder })}
        </h3>
        <ul
          // Longer than its room: the keyboard has to get into it.
          tabIndex={0}
          aria-labelledby={headingId}
          className="type-data flex max-h-56 flex-col gap-1 overflow-y-auto rounded-control border border-line bg-night-0 p-3 text-xs break-words text-text-2"
        >
          {old.files.map((file) => (
            <li key={file}>{file}</li>
          ))}
        </ul>
      </div>
      <EffectBox title={t('decisions.correct.consequences')}>
        <li>{t('decisions.asked.replace.bin')}</li>
        <li>{t('decisions.asked.replace.whole')}</li>
        <li>{t('decisions.asked.replace.lost', { servers })}</li>
      </EffectBox>
    </>
  )
}

/** What comes of sending the files back, in the order it happens. */
export function useAgainEffects() {
  const { t } = useTranslation('admin')
  return (question: AlbumQuestion, searched: boolean): string[] => [
    t('decisions.correct.effect.question'),
    onlyBack(question)
      ? t('decisions.asked.back.nobody')
      : searched
        ? t(`decisions.correct.effect.${question.available ? 'stillThere' : 'wantedAgain'}`)
        : t(`decisions.asked.again.${question.available ? 'nobodyThere' : 'nobody'}`),
    t('decisions.correct.effect.notAgain'),
  ]
}

/** The files are another album: they go back, and whoever brings albums looks once more. */
function Again({ question, searched, onClose, onAnswered, onBusy }: Form & { searched: boolean }) {
  const { t } = useTranslation(['admin', 'common'])
  const { acquisitionId: id, title, delivery, available } = question
  const sendBack = useSendBack()
  // While it is open the dialog says it itself.
  const { fail } = useActionError()
  const effects = useAgainEffects()(question, searched)
  const word = onlyBack(question) ? 'back' : 'again'
  return (
    <form
      noValidate
      className="flex flex-col gap-5"
      onSubmit={(e) => {
        e.preventDefault()
        if (sendBack.isPending) return
        onBusy(true)
        void sendBack
          .mutateAsync({ id, delivery })
          .then(
            () => {
              toast(
                t(`decisions.correct.${available || !searched ? 'question' : 'wrong'}.done`, {
                  title,
                }),
              )
              onAnswered()
            },
            (e: unknown) => fail(e, title),
          )
          .finally(() => onBusy(false))
      }}
    >
      <DialogHeader>
        <DialogTitle>{t(`decisions.asked.${word}.title`, { title })}</DialogTitle>
        <DialogDescription>{t('decisions.asked.again.text')}</DialogDescription>
      </DialogHeader>
      <DialogBody>
        <EffectBox title={t('decisions.correct.consequences')}>
          {effects.map((effect) => (
            <li key={effect}>{effect}</li>
          ))}
        </EffectBox>
        <Problem error={sendBack.error} />
      </DialogBody>
      <DialogFooter>
        <Button type="button" variant="ghost" disabled={sendBack.isPending} onClick={onClose}>
          {t('common:actions.cancel')}
        </Button>
        <ActionButton type="submit" variant="primary" busy={sendBack.isPending}>
          {t(`decisions.asked.${word}.action`)}
        </ActionButton>
      </DialogFooter>
    </form>
  )
}

interface Own {
  acquisitionId: number
  title: string
  onClose: () => void
}

/** The way for the admin's own files while the sorter asks nothing about the album. */
export function OwnFilesDialog({ open, ...own }: Own & { open: boolean }) {
  return (
    <Dialog open={open} onOpenChange={(next) => !next && own.onClose()}>
      <DialogContent className="max-w-lg">
        <OwnFiles {...own} />
      </DialogContent>
    </Dialog>
  )
}

/** Where the admin's own files go. Nothing is sent: the sorter finds them. */
function OwnFiles({
  acquisitionId,
  title,
  asked,
  onClose,
}: Own & {
  /** The sorter asks about the album; `again`: about files the admin brought. */
  asked?: 'first' | 'again'
}) {
  const { t } = useTranslation(['admin', 'common'])
  const own = asked === 'again'
  const folder = ownFolder(acquisitionId)
  const mark = `touch ${folder}.done`
  const steps: { text: string; code: string; copy: string }[] = [
    {
      text: t(own ? 'decisions.asked.own.change' : 'decisions.asked.own.put'),
      code: folder,
      copy: t('decisions.asked.own.copyFolder'),
    },
    {
      text: t(own ? 'decisions.asked.own.markAgain' : 'decisions.asked.own.mark'),
      code: own ? `rm ${folder}.done; ${mark}` : mark,
      copy: t('decisions.asked.own.copyMark'),
    },
  ]
  return (
    <>
      <DialogHeader>
        <DialogTitle>{t('decisions.asked.own.title', { title })}</DialogTitle>
        <DialogDescription>{t('decisions.asked.own.text')}</DialogDescription>
      </DialogHeader>
      <DialogBody>
        <ol className="flex list-decimal flex-col gap-4 pl-5 text-sm text-text marker:text-text-3">
          {steps.map((step) => (
            <li key={step.code}>
              <p>{step.text}</p>
              <Copyable label={step.copy}>{step.code}</Copyable>
            </li>
          ))}
        </ol>
        <EffectBox title={t('decisions.correct.consequences')}>
          {asked ? (
            <>
              <li>{t(own ? 'decisions.asked.own.stillAsked' : 'decisions.asked.own.found')}</li>
              <li>{t(own ? 'decisions.asked.own.untouched' : 'decisions.asked.own.instead')}</li>
            </>
          ) : (
            <li>{t('decisions.asked.own.finds')}</li>
          )}
          <li>{t('decisions.asked.own.stays')}</li>
        </EffectBox>
        <SorterStopped />
      </DialogBody>
      <DialogFooter>
        <Button type="button" variant="primary" onClick={onClose}>
          {t('common:actions.close')}
        </Button>
      </DialogFooter>
    </>
  )
}

function Copyable({ label, children }: { label: string; children: string }): ReactNode {
  return (
    <span className="mt-1.5 flex flex-wrap items-center gap-2">
      <code className="type-data min-w-0 rounded-control border border-line bg-night-0 px-2.5 py-1.5 text-sm break-all text-text">
        {children}
      </code>
      <CopyButton value={children} label={label} />
    </span>
  )
}

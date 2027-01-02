import { ChevronDownIcon, FolderInputIcon, RotateCwIcon } from 'lucide-react'
import { type ReactNode, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'

import { type AlbumQuestion, useSortAgain } from '@/api/sorting'
import { ActionButton } from '@/components/ActionButton'
import { Button } from '@/components/ui/button'
import { answersTo } from '@/lib/albumQuestion'
import type { Collected, TakenEdition } from '@/lib/inbox'
import { cn } from '@/lib/utils'

import { AnswerDialog } from '../decisions/AnswerDialog'
import { AskedWhy } from '../decisions/AskedAlbum'
import { useServerNames } from '../decisions/servers'
import { useDecisionText, useNames } from '../decisions/text'
import { Actions } from './Actions'
import { AnswerButton, type Word } from './AnswerButton'
import { requestLink } from './items'
import { useActionError } from './useActionError'

/*
 * An album at which the sorter waits, as the Inbox shows it: what is the matter in a line, and its
 * answers. Those that move nothing in the music folder are taken at once and can be undone; where
 * files would go, a dialog names them first.
 */

/** Tracks a line names before "and 3 more". */
const NAMED = 2

/** "4 Title", "1-4 Title": the line is about which ones, not where they stand. */
const trackTitle = (name: string) => name.replace(/^\d+(-\d+)? /, '')

export function useAlbumWords() {
  const { t } = useTranslation(['admin', 'member'])
  const text = useDecisionText()
  const names = useNames()
  return {
    /** What is the matter, and which tracks would be missing. */
    matter: (question: AlbumQuestion, answer?: Collected, edition?: TakenEdition) => {
      const missing = answer === 'take' ? (edition ?? question.answer?.edition)?.missing : undefined
      return [
        question.available && t('inbox.suggestions.otherFiles'),
        text.asked(question.code, question.came === 'own'),
        missing &&
          missing.count > 0 &&
          t('inbox.suggestions.missing', {
            count: missing.count,
            names: names({ ...missing, first: missing.first.map(trackTitle) }, NAMED),
          }),
      ]
        .filter(Boolean)
        .join(' ')
    },
    /** "Take as is", and as which edition where that is not clear. */
    take: ({ answer }: AlbumQuestion, chosen?: TakenEdition) => {
      const edition = chosen ?? answer?.edition
      if (!edition || !answer || (answer.editions < 2 && !chosen)) {
        return t('inbox.suggestions.take')
      }
      const year = edition.date?.slice(0, 4)
      const tracks = t('member:music.tracks', { count: edition.tracks })
      return year
        ? t('inbox.suggestions.takeYear', { year, tracks })
        : t('inbox.suggestions.takeTracks', { tracks })
    },
  }
}

/** It came while the admin was reading. */
export function Fresh() {
  const { t } = useTranslation('admin')
  return (
    <span className="rounded-full border border-line bg-night-2 px-2 text-xs leading-5 font-medium text-text-2">
      {t('inbox.fresh')}
    </span>
  )
}

/** The arrow at the end of a row. */
export function More({
  title,
  open,
  controls,
  onToggle,
  className,
}: {
  title: string
  open: boolean
  controls: string
  onToggle: () => void
  className?: string
}) {
  const { t } = useTranslation('admin')
  return (
    <Button
      size="icon"
      variant="ghost"
      data-open-row
      aria-expanded={open}
      aria-controls={controls}
      aria-label={t('inbox.more', { title })}
      onClick={onToggle}
      className={cn('size-9 shrink-0 max-lg:size-11', className)}
    >
      <ChevronDownIcon
        aria-hidden
        className={cn('transition-transform duration-(--dur-1)', open && 'rotate-180')}
      />
    </Button>
  )
}

/** Who brought the files, why Starr asks, and the ways on. */
export function AlbumDetails({
  question,
  children,
}: {
  question: AlbumQuestion
  children?: ReactNode
}) {
  const { t } = useTranslation('admin')
  const { service, came, requestId } = question
  return (
    <div className="flex flex-col items-start gap-1 text-sm text-text-2">
      <p>
        {service && (came === 'revived' || came === 'brought')
          ? t(`decisions.asked.came.${came === 'revived' ? 'revivedFrom' : 'broughtBy'}`, {
              service,
            })
          : t(`decisions.asked.came.${came}`)}
      </p>
      <AskedWhy question={question} />
      <div className="-ml-3 flex flex-wrap gap-x-1 gap-y-2">
        {children}
        {requestId != null && (
          <Button asChild size="sm" variant="ghost">
            <Link to={requestLink(requestId)}>{t('inbox.albums.open')}</Link>
          </Button>
        )}
      </div>
    </div>
  )
}

/** The way for files of the admin's own, where they help. */
export function OwnFiles({
  question,
  looks,
  main = false,
}: {
  question: AlbumQuestion
  looks: boolean
  main?: boolean
}) {
  const { t } = useTranslation('admin')
  const [open, setOpen] = useState(false)
  if (!answersTo(question, looks).offered.includes('own')) return null
  return (
    <>
      <Button
        size="sm"
        variant={main ? 'secondary' : 'ghost'}
        aria-label={t('decisions.asked.label', {
          answer: t('decisions.asked.own.action'),
          title: question.title,
        })}
        onClick={() => setOpen(true)}
      >
        <FolderInputIcon aria-hidden />
        {t('decisions.asked.own.action')}
      </Button>
      <AnswerDialog
        answer="own"
        question={question}
        searched={looks}
        open={open}
        onClose={() => setOpen(false)}
        onAnswered={() => setOpen(false)}
      />
    </>
  )
}

/** The sorter gave up on the files; the admin has put right what was in its way. */
export function RetrySorting({
  question: { acquisitionId, title },
  main = false,
  onResolved,
}: {
  question: AlbumQuestion
  main?: boolean
  onResolved: () => void
}) {
  const { t } = useTranslation('admin')
  const retry = useSortAgain()
  const { error, clear, fail } = useActionError()
  return (
    <>
      <ActionButton
        size="sm"
        variant={main ? 'secondary' : 'ghost'}
        busy={retry.isPending}
        aria-label={t('inbox.retry.label', { title })}
        onClick={() => {
          clear()
          retry.mutateAsync(acquisitionId).then(
            ({ albums }) => {
              onResolved()
              toast(t(albums > 0 ? 'inbox.retry.one' : 'inbox.retry.nothing', { title }))
            },
            (e: unknown) => fail(e, title),
          )
        }}
        icon={<RotateCwIcon aria-hidden />}
      >
        {t('inbox.retry.action')}
      </ActionButton>
      {error && (
        <p role="alert" className="basis-full text-sm text-bad">
          {t('inbox.rowError', { message: error })}
        </p>
      )}
    </>
  )
}

/** What is asked about one album, for a row of its own, and what its old files mean. */
export function AlbumMatter({ question, looks }: { question: AlbumQuestion; looks: boolean }) {
  const { t } = useTranslation('admin')
  const words = useAlbumWords()
  const servers = useServerNames()
  const { byHand, offered } = answersTo(question, looks)
  const { answer, available, came } = question
  const taking = offered.includes('take')
  return (
    <div className="flex max-w-prose flex-col gap-1 text-sm break-words text-text-2">
      <p>{words.matter(question, taking ? 'take' : undefined)}</p>
      {answer?.oldFiles != null && (
        <p className="text-text">{t('inbox.yours.old', { count: answer.oldFiles, servers })}</p>
      )}
      {answer?.oldFiles == null && taking && available && came !== 'own' && (
        <p className="text-text">{t('inbox.yours.there', { servers })}</p>
      )}
      {byHand && <p className="text-text">{t(`decisions.asked.byHand.${byHand}`)}</p>}
    </div>
  )
}

/** The answers of a row of its own: two at once, the others under the arrow. */
function useRowAnswers(question: AlbumQuestion, looks: boolean) {
  const { offered, suggested } = answersTo(question, looks)
  const words: Word[] = []
  if (offered.includes('take')) words.push('take')
  if (question.answer?.oldFiles != null) words.push('keep_old')
  if (offered.includes('again')) words.push('again')
  const own = suggested === 'own'
  const first = own || question.retry ? 1 : 2
  return { shown: words.slice(0, first), rest: words.slice(first), own }
}

export function AlbumActions({
  question,
  looks,
  onResolved,
}: {
  question: AlbumQuestion
  looks: boolean
  onResolved: () => void
}) {
  const { shown, own } = useRowAnswers(question, looks)
  return (
    <Actions>
      {own && <OwnFiles question={question} looks={looks} main />}
      {question.retry && <RetrySorting question={question} main onResolved={onResolved} />}
      {shown.map((word, index) => (
        <AnswerButton
          key={word}
          word={word}
          question={question}
          looks={looks}
          variant={index === 0 && !own && !question.retry ? 'secondary' : undefined}
          onResolved={onResolved}
        />
      ))}
    </Actions>
  )
}

export function AlbumRest({
  question,
  looks,
  onResolved,
}: {
  question: AlbumQuestion
  looks: boolean
  onResolved: () => void
}) {
  const { rest, own } = useRowAnswers(question, looks)
  return (
    <AlbumDetails question={question}>
      {rest.map((word) => (
        <AnswerButton
          key={word}
          word={word}
          question={question}
          looks={looks}
          onResolved={onResolved}
        />
      ))}
      {!own && <OwnFiles question={question} looks={looks} />}
    </AlbumDetails>
  )
}

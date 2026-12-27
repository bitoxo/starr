import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { type AdminAlbumNote, type NoteAction, useAlbumNoteAction } from '@/api/albumNotes'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { AddReleaseLink, CopyFact } from '@/components/albumNotes/AddToMusicBrainz'
import { AlbumForm } from '@/components/albumNotes/AlbumForm'
import { useNoteDetails, useNoteTitle } from '@/components/albumNotes/facts'
import { ErrorNotice } from '@/components/members'
import { SelectField } from '@/components/MultiSelect'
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
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'

import { AlbumSuggestions, MusicBrainzAlbum } from './AlbumSuggestions'

type Mode = 'view' | 'correct' | 'join' | 'close'
const REASON_MAX = 500

/** One noted album with everything an admin can do about it. */
export function AlbumNoteDialog({
  note,
  others,
  onClose,
}: {
  note: AdminAlbumNote | null
  /** Open notes by the same artist it could be joined with. */
  others: AdminAlbumNote[]
  onClose: () => void
}) {
  return (
    <Dialog open={note !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="max-w-xl">
        {note && <Content key={note.id} note={note} others={others} onClose={onClose} />}
      </DialogContent>
    </Dialog>
  )
}

function Content({
  note,
  others,
  onClose,
}: {
  note: AdminAlbumNote
  others: AdminAlbumNote[]
  onClose: () => void
}) {
  const { t } = useTranslation(['admin', 'common', 'member'])
  const act = useAlbumNoteAction()
  const errorMessage = useApiErrorMessage()
  const titleOf = useNoteTitle()
  const detailsOf = useNoteDetails()
  const [mode, setMode] = useState<Mode>('view')
  const [link, setLink] = useState('')
  const [into, setInto] = useState('')
  const [reason, setReason] = useState('')
  const id = useId()
  const title = titleOf(note)
  const details = detailsOf(note)
  const open = note.state === 'open'
  // Deezer's words never fill a form that Starr would store.
  const typed = note.deezerUrl ? null : note

  const run = (action: NoteAction, done: string, stay = false) =>
    act.mutate(action, {
      onSuccess: () => {
        toast(done)
        if (stay) setMode('view')
        else onClose()
      },
    })
  const go = (next: Mode) => {
    act.reset()
    setMode(next)
  }
  const back = (
    <Button type="button" variant="ghost" onClick={() => go('view')}>
      {t('albumNotes.back')}
    </Button>
  )
  const error = act.isError && <ErrorNotice>{errorMessage(act.error)}</ErrorNotice>

  if (mode === 'correct') {
    return (
      <>
        <DialogHeader>
          <DialogTitle>{t('albumNotes.correctTitle')}</DialogTitle>
          <DialogDescription>
            {t(typed ? 'albumNotes.correctText' : 'albumNotes.correctDeezer')}
          </DialogDescription>
        </DialogHeader>
        <DialogBody>
          {error}
          <AlbumForm
            id={id}
            start={typed && { ...typed, title: typed.title ?? '' }}
            onSubmit={(album) =>
              run({ act: 'correct', id: note.id, album }, t('albumNotes.corrected'), true)
            }
          />
        </DialogBody>
        <DialogFooter>
          {back}
          <ActionButton
            type="submit"
            form={id}
            variant="primary"
            busy={act.isPending}
            doing="saving"
          >
            {t('common:actions.save')}
          </ActionButton>
        </DialogFooter>
      </>
    )
  }

  if (mode === 'join') {
    return (
      <>
        <DialogHeader>
          <DialogTitle>{t('albumNotes.joinTitle', { title })}</DialogTitle>
          <DialogDescription>{t('albumNotes.joinText')}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          {error}
          <SelectField label={t('albumNotes.joinInto')} value={into} onChange={setInto}>
            <option value="">{t('albumNotes.joinChoose')}</option>
            {others.map((n) => (
              <option key={n.id} value={n.id}>
                {[titleOf(n), detailsOf(n)].filter(Boolean).join(' · ')}
              </option>
            ))}
          </SelectField>
        </DialogBody>
        <DialogFooter>
          {back}
          <ActionButton
            variant="primary"
            busy={act.isPending}
            disabled={!into}
            onClick={() =>
              run({ act: 'join', id: note.id, into: Number(into) }, t('albumNotes.joined'))
            }
          >
            {t('albumNotes.join')}
          </ActionButton>
        </DialogFooter>
      </>
    )
  }

  if (mode === 'close') {
    return (
      <>
        <DialogHeader>
          <DialogTitle>{t('albumNotes.closeTitle', { title })}</DialogTitle>
          <DialogDescription>
            {t('albumNotes.closeText', { count: note.members.length })}
          </DialogDescription>
        </DialogHeader>
        <DialogBody>
          {error}
          <div className="flex flex-col gap-1.5">
            <Label htmlFor={id}>{t('albumNotes.reason')}</Label>
            <Input
              id={id}
              value={reason}
              maxLength={REASON_MAX}
              autoComplete="off"
              onChange={(e) => setReason(e.target.value)}
            />
          </div>
        </DialogBody>
        <DialogFooter>
          {back}
          <ActionButton
            className="border-bad/60 text-bad hover:border-bad"
            busy={act.isPending}
            onClick={() =>
              run(
                { act: 'close', id: note.id, reason: reason.trim() || null },
                t('albumNotes.closed'),
              )
            }
          >
            {t('albumNotes.close')}
          </ActionButton>
        </DialogFooter>
      </>
    )
  }

  return (
    <>
      <DialogHeader>
        <DialogTitle>{title}</DialogTitle>
        <DialogDescription>{[note.artist, details].filter(Boolean).join(' · ')}</DialogDescription>
      </DialogHeader>
      <DialogBody>
        {error}
        {note.noTitle && (
          <p role="note" className="text-sm text-warn">
            {t(`albumNotes.noTitle.${note.noTitle}`)}
          </p>
        )}
        <div className="flex flex-wrap items-center gap-x-5 gap-y-1 text-sm">
          {note.title && <CopyFact label={t('member:missing.form.title')} value={note.title} />}
          {note.released && (
            <CopyFact label={t('member:missing.musicbrainz.date')} value={note.released} />
          )}
          {note.barcode && (
            <CopyFact label={t('member:missing.form.barcode')} value={note.barcode} />
          )}
          {note.deezerUrl && (
            <a
              href={note.deezerUrl}
              target="_blank"
              rel="noopener noreferrer"
              className="relative rounded-control text-text underline decoration-text-3 underline-offset-4 after:absolute after:inset-x-0 after:-inset-y-3 transition-colors hover:decoration-text"
            >
              {t('albumNotes.deezer')}
            </a>
          )}
        </div>
        {note.album && (
          <section className="flex flex-col gap-2">
            <h3 className="text-sm font-medium text-text-2">{t('albumNotes.foundAs')}</h3>
            <MusicBrainzAlbum album={note.album} />
          </section>
        )}
        {note.closedReason && (
          <p className="text-sm text-text-2">
            {t('member:missing.state.reason', { reason: note.closedReason })}
          </p>
        )}
        {open && note.suggestions.length > 0 && (
          <section className="flex flex-col gap-2">
            <h3 className="text-sm font-medium text-text-2">{t('albumNotes.mayBe')}</h3>
            <p className="text-sm text-text-3">{t('albumNotes.mayBeText')}</p>
            <AlbumSuggestions note={note} />
          </section>
        )}
        {open && (
          <>
            <form
              noValidate
              className="flex flex-col gap-1.5"
              onSubmit={(e) => {
                e.preventDefault()
                if (link.trim() && !act.isPending)
                  run(
                    { act: 'match', id: note.id, album: link.trim() },
                    t('albumNotes.matched', { title }),
                  )
              }}
            >
              <Label htmlFor={`${id}-link`}>{t('albumNotes.link')}</Label>
              <div className="flex gap-2">
                <Input
                  id={`${id}-link`}
                  value={link}
                  inputMode="url"
                  autoComplete="off"
                  aria-describedby={`${id}-link-hint`}
                  onChange={(e) => setLink(e.target.value)}
                />
                <ActionButton type="submit" busy={act.isPending} disabled={!link.trim()}>
                  {t('albumNotes.use')}
                </ActionButton>
              </div>
              <p id={`${id}-link-hint`} className="text-sm text-text-3">
                {t('albumNotes.linkHint')}
              </p>
            </form>
            <p className="border-t border-line pt-4 text-sm text-text-2">
              {t('member:missing.musicbrainz.text')} <AddReleaseLink artistId={note.artistId} />
            </p>
          </>
        )}
      </DialogBody>
      <DialogFooter className="sm:flex-wrap">
        {open ? (
          <>
            <Button variant="ghost" onClick={() => go('close')}>
              {t('albumNotes.close')}
            </Button>
            {others.length > 0 && (
              <Button variant="ghost" onClick={() => go('join')}>
                {t('albumNotes.join')}
              </Button>
            )}
            <Button onClick={() => go('correct')}>{t('albumNotes.correct')}</Button>
          </>
        ) : (
          <ActionButton
            busy={act.isPending}
            onClick={() => run({ act: 'reopen', id: note.id }, t('albumNotes.reopened'))}
          >
            {t('albumNotes.reopen')}
          </ActionButton>
        )}
      </DialogFooter>
    </>
  )
}

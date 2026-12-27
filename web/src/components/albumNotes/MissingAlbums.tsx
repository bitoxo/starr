import { DiscAlbumIcon, SearchXIcon, Undo2Icon, XIcon } from 'lucide-react'
import { useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import {
  type AlbumNoteArtist,
  type MyAlbumNote,
  useMyAlbumNotes,
  useWithdrawAlbumNote,
} from '@/api/albumNotes'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { StateCell, ThumbSlot } from '@/components/RowCells'
import { StatusChip } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { MY_NOTE } from '@/lib/albumNotes'
import { focusElement, useFocusNextOnRemoval } from '@/lib/returnFocus'
import { useTitleSheet } from '@/lib/useTitleSheet'
import { cn } from '@/lib/utils'

import { useNoteDetails, useNoteTitle } from './facts'
import { MissingAlbumDialog } from './MissingAlbumDialog'

/** "An album is missing": the way into noting one, on an artist's page and under search results. */
export function MissingAlbumButton({ artist }: { artist?: AlbumNoteArtist }) {
  const { t } = useTranslation('member')
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button size="sm" variant="secondary" onClick={() => setOpen(true)}>
        <SearchXIcon aria-hidden />
        {t('missing.button')}
      </Button>
      <MissingAlbumDialog open={open} onOpenChange={setOpen} artist={artist} />
    </>
  )
}

/** On a Deezer album MusicBrainz does not have: note it, or that the member did. */
export function NoteThisAlbum({ deezerId }: { deezerId: number }) {
  const { t } = useTranslation('member')
  const [open, setOpen] = useState(false)
  const root = useRef<HTMLDivElement>(null)
  const notes = useMyAlbumNotes()
  const mine = notes.data?.find((n) => n.deezerId === deezerId && n.state !== 'closed')
  return (
    <div ref={root} className="flex flex-col gap-2 outline-none">
      {mine ? (
        <NoteState note={mine} />
      ) : (
        <>
          <Button variant="primary" className="w-full" onClick={() => setOpen(true)}>
            {t('missing.compare.note')}
          </Button>
          <p className="text-sm text-text-3">{t('missing.noteHint')}</p>
        </>
      )}
      {/* Stays while the page under it already says "noted". */}
      <MissingAlbumDialog
        open={open}
        onOpenChange={setOpen}
        deezerId={deezerId}
        onCloseAutoFocus={(event) => {
          // Noted: the button is gone, and the page heading would lie behind this overlay.
          if (!mine || !root.current) return
          event.preventDefault()
          focusElement(root.current)
        }}
      />
    </div>
  )
}

/** Where a noted album stands, as a chip, and what that means. */
function NoteState({ note }: { note: MyAlbumNote }) {
  const { t } = useTranslation('member')
  const { tone, icon } = MY_NOTE[note.state]
  return (
    <StateCell>
      <StatusChip tone={tone} icon={icon}>
        {t(`missing.state.${note.state}`)}
      </StatusChip>
      <p className="text-sm text-text-3">
        {note.closedReason
          ? t('missing.state.reason', { reason: note.closedReason })
          : t(`missing.state.text_${note.state}`)}
      </p>
    </StateCell>
  )
}

/** One missed album: what it is, where it stands, and taking the note back. */
function MissingRow({ note, withArtist }: { note: MyAlbumNote; withArtist: boolean }) {
  const { t } = useTranslation('member')
  const { open } = useTitleSheet()
  const withdraw = useWithdrawAlbumNote()
  const errorMessage = useApiErrorMessage()
  const { ref, arm, disarm } = useFocusNextOnRemoval<HTMLLIElement>()
  const title = useNoteTitle()(note)
  const details = useNoteDetails()(note)
  const ended = note.state === 'available' || note.state === 'closed'
  const albumId = note.albumId
  const link =
    'relative cursor-pointer rounded-control text-left underline-offset-4 after:absolute after:inset-x-0 after:-inset-y-3 hover:underline'
  return (
    <li
      ref={ref}
      className={cn(
        'grid items-center gap-x-3.5 gap-y-2 border-b border-line py-4 md:gap-x-5',
        // Among the requests: their columns and thumb slot, so all rows line up.
        withArtist
          ? 'grid-cols-[auto_minmax(0,1fr)] md:grid-cols-[auto_minmax(0,1.15fr)_minmax(0,1fr)_19rem]'
          : 'md:grid-cols-[minmax(0,1.15fr)_minmax(0,1fr)_auto]',
      )}
    >
      {withArtist && (
        <ThumbSlot size="row" aria-hidden className="row-span-2 md:row-span-1">
          <span className="grid aspect-square w-full place-items-center rounded-card border border-line bg-night-1 text-text-3">
            <DiscAlbumIcon className="size-5" strokeWidth={1.75} />
          </span>
        </ThumbSlot>
      )}
      <div className="flex min-w-0 flex-col gap-0.5">
        <h3 className="text-base leading-snug font-semibold text-text">
          {albumId ? (
            <button
              type="button"
              className={link}
              onClick={() => open({ kind: 'album', id: albumId })}
            >
              {title}
            </button>
          ) : (
            title
          )}
        </h3>
        {(withArtist || details) && (
          <p className="flex flex-wrap items-center gap-x-1.5 text-sm text-text-3">
            {withArtist && (
              <button
                type="button"
                className={link}
                onClick={() => open({ kind: 'artist', id: note.artistId })}
              >
                {note.artist}
              </button>
            )}
            {withArtist && details && <span aria-hidden>·</span>}
            {details && <span className="type-data">{details}</span>}
          </p>
        )}
      </div>
      <div className={withArtist ? 'col-start-2 md:col-start-auto' : undefined}>
        <NoteState note={note} />
      </div>
      <ActionButton
        size="sm"
        variant="secondary"
        className={cn(
          'justify-self-start md:justify-self-end',
          withArtist && 'col-start-2 md:col-start-auto md:mr-9.5',
        )}
        busy={withdraw.isPending}
        doing="withdrawing"
        aria-label={t(ended ? 'missing.dismissLabel' : 'missing.withdrawLabel', { title })}
        onClick={() => {
          arm()
          withdraw.mutateAsync(note.id).then(
            () => {
              if (!ended) toast(t('missing.withdrawn', { title }))
            },
            (error: unknown) => {
              disarm()
              toast.error(errorMessage(error))
            },
          )
        }}
        icon={ended ? <XIcon aria-hidden /> : <Undo2Icon aria-hidden />}
      >
        {t(ended ? 'missing.dismiss' : 'missing.withdraw')}
      </ActionButton>
    </li>
  )
}

/** The albums the member misses: all of them, or those by one artist. Nothing without any. */
export function MissingAlbums({ artistId, className }: { artistId?: string; className?: string }) {
  const { t } = useTranslation('member')
  const headingId = useId()
  const notes = useMyAlbumNotes()
  const shown = notes.data?.filter((n) => !artistId || n.artistId === artistId) ?? []
  if (shown.length === 0) return null
  return (
    <section aria-labelledby={headingId} className={className}>
      <h2
        id={headingId}
        className="type-display flex items-center gap-2 text-xl font-bold text-text"
      >
        <DiscAlbumIcon aria-hidden className="size-4 text-text-3" strokeWidth={1.75} />
        {t('missing.title')}
      </h2>
      <p className="mt-0.5 text-sm text-text-3">{t('missing.lead')}</p>
      <ul className="mt-3 border-t border-line">
        {shown.map((note) => (
          <MissingRow key={note.id} note={note} withArtist={!artistId} />
        ))}
      </ul>
    </section>
  )
}

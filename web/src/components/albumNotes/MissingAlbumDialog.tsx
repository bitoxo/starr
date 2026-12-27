import { type ReactNode, useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import {
  type AlbumNoteArtist,
  type MyAlbumNote,
  type NoteAlbum,
  type SimilarAlbums,
  type TypedAlbum,
  useNoteAlbum,
  useNoteArtists,
  useSimilarAlbums,
} from '@/api/albumNotes'
import type { TitleCard } from '@/api/discover'
import { useApiErrorMessage } from '@/api/errors'
import { UnderWay } from '@/components/Spinner'
import { ActionButton } from '@/components/ActionButton'
import { FormField } from '@/components/FormField'
import { ErrorNotice } from '@/components/members'
import { PosterThumb } from '@/components/PosterThumb'
import { QueryError } from '@/components/QueryError'
import { StateChip } from '@/components/StateChip'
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
import { formatRegion } from '@/lib/format'
import { cardState } from '@/lib/states'
import { useTitleSheet } from '@/lib/useTitleSheet'

import { AddToMusicBrainz } from './AddToMusicBrainz'
import { AlbumForm } from './AlbumForm'
import { useNoteDetails, useNoteTitle } from './facts'

const ROW =
  'flex min-h-14 w-full items-center gap-3 rounded-card border border-line px-3 py-2 text-left'
const CHOICE = `${ROW} cursor-pointer transition-colors hover:border-text-3`

/**
 * Note an album that cannot be requested yet: whose it is (unless known), what it is (unless a
 * Deezer page says it), then always "Is it one of these?", and only then the note. Closing it
 * forgets what was typed.
 */
export function MissingAlbumDialog({
  open,
  onOpenChange,
  artist,
  deezerId,
  onCloseAutoFocus,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Known on an artist's page; else the member says it. */
  artist?: AlbumNoteArtist
  /** A Deezer album: Starr keeps this number and reads the rest whenever it shows the note. */
  deezerId?: number
  /** Where the focus goes if the button that opened this is gone by then. */
  onCloseAutoFocus?: (event: Event) => void
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-lg" onCloseAutoFocus={onCloseAutoFocus}>
        <Steps artist={artist} deezerId={deezerId} onClose={() => onOpenChange(false)} />
      </DialogContent>
    </Dialog>
  )
}

/** One step of the dialog; its heading takes the focus when it follows another one. */
function Step({
  title,
  description,
  actions,
  children,
}: {
  title: string
  description?: ReactNode
  actions?: ReactNode
  children?: ReactNode
}) {
  return (
    <>
      <DialogHeader>
        <DialogTitle data-step tabIndex={-1} className="outline-none">
          {title}
        </DialogTitle>
        <DialogDescription className={description ? undefined : 'sr-only'}>
          {description ?? title}
        </DialogDescription>
      </DialogHeader>
      {children && <DialogBody>{children}</DialogBody>}
      {actions && <DialogFooter>{actions}</DialogFooter>}
    </>
  )
}

function Steps({
  artist: known,
  deezerId,
  onClose,
}: {
  artist?: AlbumNoteArtist
  deezerId?: number
  onClose: () => void
}) {
  const { t } = useTranslation(['member', 'common'])
  const errorMessage = useApiErrorMessage()
  const [chosen, setChosen] = useState<AlbumNoteArtist | null>(known ?? null)
  const [typed, setTyped] = useState<TypedAlbum | null>(null)
  // In the member's own words instead of Deezer's: from then on Deezer's number is left out.
  const [writing, setWriting] = useState(deezerId === undefined)
  const [noted, setNoted] = useState<MyAlbumNote | null>(null)
  const formId = useId()
  const note = useNoteAlbum()

  const fromDeezer = deezerId !== undefined && !writing && typed === null
  const similar = useSimilarAlbums(
    noted
      ? null
      : fromDeezer
        ? { deezerId, artistId: chosen?.id }
        : chosen && typed && !writing
          ? { artistId: chosen.id, title: typed.title }
          : null,
  )
  const artist = chosen ?? similar.data?.artist ?? null
  const step = noted
    ? 'noted'
    : !artist && (!fromDeezer || similar.data)
      ? 'artist'
      : writing
        ? 'write'
        : similar.data
          ? 'compare'
          : 'look'
  // For the first step the dialog sets the focus itself.
  const shown = useRef(step)
  useEffect(() => {
    if (shown.current === step) return
    shown.current = step
    document.querySelector<HTMLElement>('[role="dialog"] [data-step]')?.focus()
  }, [step])
  const go = (change: () => void) => {
    note.reset()
    change()
  }
  const cancel = (
    <Button variant="ghost" onClick={onClose}>
      {t('common:actions.cancel')}
    </Button>
  )

  if (noted) {
    return (
      <Step
        key="noted"
        title={t('missing.noted.title')}
        description={t('missing.noted.text')}
        actions={<Button onClick={onClose}>{t('common:actions.close')}</Button>}
      >
        <AddToMusicBrainz artistId={noted.artistId} facts={noted} />
      </Step>
    )
  }

  if (step === 'artist') {
    return (
      <ArtistStep
        key="artist"
        deezerId={fromDeezer ? deezerId : undefined}
        cancel={cancel}
        onChoose={(a) => go(() => setChosen(a))}
      />
    )
  }

  if (step === 'write' && artist) {
    return (
      <Step
        key="write"
        title={t('missing.write.title')}
        description={
          deezerId === undefined
            ? t('missing.write.text', { artist: artist.name })
            : t('missing.write.instead', { artist: artist.name })
        }
        actions={
          <>
            {cancel}
            <Button type="submit" form={formId} variant="primary">
              {t('missing.continue')}
            </Button>
          </>
        }
      >
        <AlbumForm
          id={formId}
          start={typed}
          onSubmit={(album) =>
            go(() => {
              setChosen(artist)
              setTyped(album)
              setWriting(false)
            })
          }
        />
      </Step>
    )
  }

  if (!similar.data) {
    return (
      <Step
        key="look"
        title={t('missing.compare.title')}
        description={
          similar.isError ? undefined : <UnderWay>{t('missing.compare.looking')}</UnderWay>
        }
        actions={cancel}
      >
        {similar.isError && (
          <QueryError
            message={errorMessage(similar.error)}
            onRetry={() => void similar.refetch()}
          />
        )}
      </Step>
    )
  }

  const send = (artistId: string, joinNote?: number) => {
    if (note.isPending) return
    const body: NoteAlbum = fromDeezer
      ? { artistId, deezerId, joinNote }
      : { artistId, ...typed, joinNote }
    note.mutate(body, { onSuccess: setNoted })
  }

  return (
    artist && (
      <CompareStep
        key="compare"
        artist={artist}
        similar={similar.data}
        typed={typed}
        busy={note.isPending}
        joining={note.variables?.joinNote}
        error={note.isError ? errorMessage(note.error) : null}
        onClose={onClose}
        onWrite={() =>
          go(() => {
            setChosen(artist)
            setWriting(true)
          })
        }
        onNote={(join) => send(artist.id, join)}
      />
    )
  )
}

/** Whose album it is: the artists a Deezer album may be by, or a search by name. */
function ArtistStep({
  deezerId,
  cancel,
  onChoose,
}: {
  deezerId?: number
  cancel: ReactNode
  onChoose: (artist: AlbumNoteArtist) => void
}) {
  const { t } = useTranslation(['member', 'common'])
  const errorMessage = useApiErrorMessage()
  const [name, setName] = useState('')
  const [asked, setAsked] = useState<string | null>(null)
  const [empty, setEmpty] = useState(false)
  const artists = useNoteArtists(
    asked !== null ? { name: asked } : deezerId !== undefined ? { deezerId } : null,
  )
  const loading = artists.isFetching
  return (
    <Step title={t('missing.artist.title')} description={t('missing.artist.text')} actions={cancel}>
      <form
        noValidate
        role="search"
        className="flex items-end gap-2"
        onSubmit={(e) => {
          e.preventDefault()
          e.stopPropagation()
          setEmpty(!name.trim())
          if (name.trim()) setAsked(name.trim())
        }}
      >
        <div className="min-w-0 flex-1">
          <FormField
            label={t('missing.artist.name')}
            value={name}
            maxLength={200}
            autoComplete="off"
            error={empty ? 'required' : undefined}
            onChange={(e) => {
              setName(e.target.value)
              setEmpty(false)
            }}
          />
        </div>
        <Button type="submit" className={empty ? 'mb-7' : undefined}>
          {t('missing.artist.search')}
        </Button>
      </form>
      <div aria-live="polite" className="flex flex-col gap-3 empty:hidden">
        {loading && <p className="text-sm text-text-3">{t('common:status.loading')}</p>}
        {!loading && artists.isError && <ErrorNotice>{errorMessage(artists.error)}</ErrorNotice>}
        {!loading && artists.data?.length === 0 && (
          <p className="text-sm text-text-2">{t('missing.artist.none')}</p>
        )}
      </div>
      {!loading && artists.data && artists.data.length > 0 && (
        <ul aria-label={t('missing.artist.found')} className="flex flex-col gap-2">
          {artists.data.map((a) => (
            <li key={a.mbid}>
              <button
                type="button"
                className={CHOICE}
                onClick={() => onChoose({ id: a.mbid, name: a.name })}
              >
                <span className="flex min-w-0 flex-col leading-tight">
                  <span className="font-semibold text-text">{a.name}</span>
                  <span className="text-sm text-text-3">
                    {[a.disambiguation, a.country && formatRegion(a.country)]
                      .filter(Boolean)
                      .join(' · ')}
                  </span>
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </Step>
  )
}

/** "Is it one of these?": albums that can be requested, and albums noted before. */
function CompareStep({
  artist,
  similar,
  typed,
  busy,
  joining,
  error,
  onClose,
  onWrite,
  onNote,
}: {
  artist: AlbumNoteArtist
  similar: SimilarAlbums
  typed: TypedAlbum | null
  busy: boolean
  /** The noted album the one being sent is said to be. */
  joining: number | null | undefined
  error: string | null
  onClose: () => void
  onWrite: () => void
  onNote: (joinNote?: number) => void
}) {
  const { t } = useTranslation(['member', 'common'])
  const { open } = useTitleSheet()
  const titleOf = useNoteTitle()
  const detailsOf = useNoteDetails()
  const { albums, notes, checked } = similar
  const facts = typed ?? similar.facts
  const any = albums.length > 0 || notes.length > 0
  const details = facts ? detailsOf(facts) : ''
  return (
    <Step
      title={any ? t('missing.compare.title') : t('missing.compare.none')}
      description={any ? undefined : t('missing.compare.noneText')}
      actions={
        <>
          <Button variant="ghost" disabled={busy} onClick={onWrite}>
            {typed ? t('missing.compare.back') : t('missing.compare.change')}
          </Button>
          <ActionButton
            variant="primary"
            busy={busy && joining == null}
            disabled={busy}
            doing="saving"
            onClick={() => onNote()}
          >
            {any ? t('missing.compare.noteOther') : t('missing.compare.note')}
          </ActionButton>
        </>
      }
    >
      {error && <ErrorNotice>{error}</ErrorNotice>}
      {facts && (
        <div className="flex flex-col leading-tight">
          <p className="font-semibold text-text">{titleOf(facts)}</p>
          <p className="text-sm text-text-2">{artist.name}</p>
          {details && <p className="type-data text-sm text-text-3">{details}</p>}
        </div>
      )}
      {!checked && (
        <p role="note" className="text-sm text-warn">
          {t('missing.compare.unchecked')}
        </p>
      )}
      {albums.length > 0 && (
        <section className="flex flex-col gap-2">
          <h3 className="text-sm font-medium text-text-2">{t('missing.compare.albums')}</h3>
          <ul className="flex flex-col gap-2">
            {albums.map((album) => (
              <li key={album.id}>
                <AlbumChoice
                  album={album}
                  onChoose={() => {
                    onClose()
                    open({ kind: 'album', id: album.id })
                  }}
                />
              </li>
            ))}
          </ul>
        </section>
      )}
      {notes.length > 0 && (
        <section className="flex flex-col gap-2">
          <h3 className="text-sm font-medium text-text-2">{t('missing.compare.notes')}</h3>
          <ul className="flex flex-col gap-2">
            {notes.map((n) => (
              <li key={n.id} className={ROW}>
                <span className="flex min-w-0 flex-1 flex-col leading-tight">
                  <span className="font-semibold text-text">{titleOf(n)}</span>
                  <span className="type-data text-sm text-text-3">{detailsOf(n)}</span>
                </span>
                {n.mine ? (
                  <span className="shrink-0 text-sm text-text-2">{t('missing.compare.mine')}</span>
                ) : (
                  <ActionButton
                    size="sm"
                    busy={busy && joining === n.id}
                    disabled={busy}
                    doing="saving"
                    aria-label={t('missing.compare.sameLabel', { title: titleOf(n) })}
                    onClick={() => onNote(n.id)}
                  >
                    {t('missing.compare.same')}
                  </ActionButton>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}
    </Step>
  )
}

function AlbumChoice({ album, onChoose }: { album: TitleCard; onChoose: () => void }) {
  const { t } = useTranslation('member')
  const state = cardState(album)
  return (
    <button type="button" className={CHOICE} onClick={onChoose}>
      <PosterThumb file={album.poster} title={album.title} category="music" />
      <span className="flex min-w-0 flex-1 flex-col leading-tight">
        <span className="font-semibold text-text">{album.title}</span>
        <span className="type-data text-sm text-text-3">
          {[
            album.releaseType && t(`music.types.${album.releaseType}`),
            ...(album.secondaryTypes ?? []).map((s) => t(`music.secondary.${s}`)),
            album.year,
          ]
            .filter(Boolean)
            .join(' · ')}
        </span>
      </span>
      {state && <StateChip state={state} />}
    </button>
  )
}

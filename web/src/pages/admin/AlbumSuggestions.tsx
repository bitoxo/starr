import { ExternalLinkIcon } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { type AdminAlbumNote, type SuggestedAlbum, useAlbumNoteAction } from '@/api/albumNotes'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { useNoteDetails } from '@/components/albumNotes/facts'
import { albumPage } from '@/lib/albumNotes'

/** An album's name as a link to its page at MusicBrainz, with artist, type and date. */
export function MusicBrainzAlbum({ album }: { album: SuggestedAlbum }) {
  const { t } = useTranslation('admin')
  const details = useNoteDetails()(album)
  return (
    <div className="flex min-w-0 flex-col leading-tight">
      <a
        href={albumPage(album.id)}
        target="_blank"
        rel="noopener noreferrer"
        aria-label={t('wishlist.musicbrainzLabel', { title: album.title })}
        className="relative inline-flex items-center gap-1.5 self-start rounded-control font-semibold text-text underline decoration-text-3 underline-offset-4 after:absolute after:inset-x-0 after:-inset-y-3 transition-colors hover:decoration-text"
      >
        {album.title}
        <ExternalLinkIcon aria-hidden className="size-3.5 shrink-0 text-text-3" />
      </a>
      <span className="text-sm text-text-2">{album.artist}</span>
      <span className="type-data text-sm text-text-3">{details}</span>
    </div>
  )
}

/**
 * Albums of MusicBrainz an open note may be: confirm one, and it is requested for everyone who
 * misses it; refuse one, and it does not come back.
 */
export function AlbumSuggestions({
  note,
  primary = false,
  onSettled,
}: {
  note: Pick<AdminAlbumNote, 'id' | 'suggestions'>
  /** The Inbox's detail panel: the first one's confirmation is its one gold action. */
  primary?: boolean
  /** One was confirmed, or the last one refused: nothing is left to decide. */
  onSettled?: () => void
}) {
  const { t } = useTranslation('admin')
  const act = useAlbumNoteAction()
  const errorMessage = useApiErrorMessage()
  const [error, setError] = useState<string | null>(null)
  // Which of the buttons is at work.
  const { variables: sent } = act
  const isConfirming = (id: string) => act.isPending && sent?.act === 'match' && sent.album === id
  const isRefusing = (id: string) => act.isPending && sent?.act === 'refuse' && sent.albumId === id
  const run = (album: SuggestedAlbum, confirm: boolean) => {
    if (act.isPending) return
    setError(null)
    act
      .mutateAsync(
        confirm
          ? { act: 'match', id: note.id, album: album.id }
          : { act: 'refuse', id: note.id, albumId: album.id },
      )
      .then(
        () => {
          toast(t(confirm ? 'albumNotes.matched' : 'albumNotes.refused', { title: album.title }))
          if (confirm || note.suggestions.length === 1) onSettled?.()
        },
        (e: unknown) => setError(errorMessage(e)),
      )
  }
  return (
    <div className="flex basis-full flex-col gap-2">
      <ul className="flex flex-col gap-2">
        {note.suggestions.map((album, index) => (
          <li
            key={album.id}
            className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 rounded-card border border-line px-3 py-2"
          >
            <MusicBrainzAlbum album={album} />
            <div className="flex flex-wrap items-center gap-2">
              <ActionButton
                size="sm"
                variant={primary && index === 0 ? 'primary' : 'secondary'}
                busy={isConfirming(album.id)}
                blocked={act.isPending}
                aria-label={t('albumNotes.confirmLabel', { title: album.title })}
                onClick={() => run(album, true)}
              >
                {t('albumNotes.confirm')}
              </ActionButton>
              <ActionButton
                size="sm"
                variant="ghost"
                busy={isRefusing(album.id)}
                blocked={act.isPending}
                aria-label={t('albumNotes.refuseLabel', { title: album.title })}
                onClick={() => run(album, false)}
              >
                {t('albumNotes.refuse')}
              </ActionButton>
            </div>
          </li>
        ))}
      </ul>
      {error && (
        <p role="alert" className="text-sm text-bad">
          {error}
        </p>
      )}
    </div>
  )
}

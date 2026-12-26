import { ExternalLinkIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import type { AlbumNoteFacts } from '@/api/albumNotes'
import { useAdminBehind } from '@/auth/session'
import { CopyButton } from '@/components/CopyButton'
import { addReleasePage } from '@/lib/albumNotes'

/** The plain link to MusicBrainz's own form, for the artist: Starr submits nothing there. */
export function AddReleaseLink({ artistId }: { artistId: string }) {
  const { t } = useTranslation('member')
  return (
    <a
      href={addReleasePage(artistId)}
      target="_blank"
      rel="noopener noreferrer"
      className="relative inline-flex items-center gap-1.5 rounded-control text-text underline decoration-text-3 underline-offset-4 after:absolute after:inset-x-0 after:-inset-y-3 transition-colors hover:decoration-text"
    >
      {t('missing.musicbrainz.link')}
      <ExternalLinkIcon aria-hidden className="size-3.5 text-text-3" strokeWidth={1.75} />
    </a>
  )
}

/** A fact to type in elsewhere, with a button that copies it. */
export function CopyFact({ label, value }: { label: string; value: string }) {
  const { t } = useTranslation('member')
  return (
    <span className="flex items-center gap-1 text-sm">
      <span className="text-text-3">{label}</span>
      <span className="text-text">{value}</span>
      <CopyButton value={value} label={t('missing.musicbrainz.copy', { what: label })} />
    </span>
  )
}

/**
 * After noting: anybody can add a published album to MusicBrainz, which is what Starr waits for.
 * An admin in member view also gets title and date to copy, and reads why Starr waits.
 */
export function AddToMusicBrainz({ artistId, facts }: { artistId: string; facts: AlbumNoteFacts }) {
  const { t } = useTranslation('member')
  const admin = useAdminBehind()
  return (
    <div className="flex flex-col gap-3 border-t border-line pt-4 text-sm text-text-2">
      <p>
        {t('missing.musicbrainz.text')} <AddReleaseLink artistId={artistId} />
      </p>
      {admin && (
        <>
          <div className="flex flex-wrap gap-x-5">
            {facts.title && <CopyFact label={t('missing.form.title')} value={facts.title} />}
            {facts.released && (
              <CopyFact label={t('missing.musicbrainz.date')} value={facts.released} />
            )}
          </div>
          <p className="text-text-3">{t('missing.musicbrainz.adminWhy')}</p>
        </>
      )}
    </div>
  )
}

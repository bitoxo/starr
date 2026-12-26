import { useTranslation } from 'react-i18next'

import type { AlbumNoteFacts } from '@/api/albumNotes'
import { formatReleased } from '@/lib/albumNotes'

/** The album's title, or that it cannot be read now. */
export function useNoteTitle() {
  const { t } = useTranslation('member')
  return (facts: AlbumNoteFacts) => facts.title ?? t('missing.noTitle')
}

/** "EP · Nov 20, 2026 · 6 tracks": what is known beside the title; empty when nothing is. */
export function useNoteDetails() {
  const { t } = useTranslation('member')
  return (facts: Pick<AlbumNoteFacts, 'releaseType' | 'released' | 'trackCount'>) =>
    [
      facts.releaseType && t(`music.types.${facts.releaseType}`),
      facts.released && formatReleased(facts.released),
      facts.trackCount != null && t('music.tracks', { count: facts.trackCount }),
    ]
      .filter(Boolean)
      .join(' · ')
}

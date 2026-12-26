import { useTranslation } from 'react-i18next'

import type { MediaKind } from '@/api/discover'

/** "Verity · Movie", "Dark · Season 2", "OK Computer · Radiohead": the card's heading. */
export function useJourneyTitle() {
  const { t } = useTranslation()
  return (title: string, kind: MediaKind, season?: number | null, album?: string | null) =>
    (album != null
      ? [album, title]
      : [title, season != null ? t('journey.season', { number: season }) : t(`journey.${kind}`)]
    ).join(' · ')
}

/** The album of a request of one album: such a request is that album, not its artist. */
export function onlyAlbum<A>(items: { album?: A | null }[]): A | null {
  return items.length === 1 ? (items[0]?.album ?? null) : null
}

/** Album titles by release-group id, for the journey card of a music request. */
export function albumTitles(items: { album?: { id: string; title: string } | null }[]) {
  return Object.fromEntries(items.flatMap((i) => (i.album ? [[i.album.id, i.album.title]] : [])))
}

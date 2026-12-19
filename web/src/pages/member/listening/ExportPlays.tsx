import { DownloadIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { isUnderWay, type MyPlays, type PlayImport } from '@/api/plays'
import { Button } from '@/components/ui/button'

import { usePlaysText } from './parts'

/**
 * The member's whole history as a file. An ordinary link: the browser writes the file to disk as it
 * arrives, however large, and says itself when a download breaks off.
 */
export function ExportPlays({
  plays,
  playImport,
}: {
  plays: MyPlays
  playImport: PlayImport | null
}) {
  const { t } = useTranslation('member')
  const playsText = usePlaysText()
  if (plays.plays === 0) return null
  return (
    <section
      aria-labelledby="export-plays"
      className="flex flex-col gap-4 border-t border-line pt-6 sm:flex-row sm:items-center sm:justify-between sm:gap-8"
    >
      <div className="flex max-w-prose flex-col gap-2 text-base text-text-2">
        <h3 id="export-plays" className="type-display text-xl font-bold text-text">
          {t('listening.export.title')}
        </h3>
        <p>{t('listening.export.text', { plays: playsText(plays.plays) })}</p>
        {isUnderWay(playImport) && <p className="text-sm">{t('listening.export.importing')}</p>}
      </div>
      <Button asChild className="self-start sm:self-center">
        <a href="/api/v1/me/plays/export" download>
          <DownloadIcon aria-hidden />
          {t('listening.export.button')}
        </a>
      </Button>
    </section>
  )
}

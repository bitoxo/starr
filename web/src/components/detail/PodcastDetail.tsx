import { CalendarIcon, ExternalLinkIcon, MicIcon } from 'lucide-react'
import { type CSSProperties, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { itunesImage } from '@/api/categories'
import { type PodcastDetails, usePodcast } from '@/api/discover'
import { CoverFallback } from '@/components/CoverFallback'
import {
  CategoryLine,
  Credit,
  DetailBody,
  DetailHeader,
  DetailTabs,
  DetailTitle,
  FactList,
  Facts,
  RequestCard,
} from '@/components/detail/parts'
import { DetailLoad, MorphTarget } from '@/components/detail/states'
import { StatusChip } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { useDetailDocumentTitle } from '@/lib/detailStage'
import { formatDay, formatNumber } from '@/lib/format'
import { availabilityState } from '@/lib/states'
import { sampleCoverTint } from '@/lib/tint'
import { cn } from '@/lib/utils'

/** A podcast in the detail overlay: square artwork with its flat tint, directory facts (A7). */
export function PodcastDetail({ id }: { id: string }) {
  const podcast = usePodcast(id)
  if (!podcast.data) {
    return (
      <DetailLoad kind="podcast" error={podcast.error} onRetry={() => void podcast.refetch()} />
    )
  }
  return <PodcastView podcast={podcast.data} />
}

function PodcastView({ podcast }: { podcast: PodcastDetails }) {
  const { t } = useTranslation(['member', 'common'])
  const card = useRef<HTMLElement>(null)
  const [tab, setTab] = useState('details')
  // The tint lives in this view only: sampled from the loaded artwork, never stored (A1).
  const [tint, setTint] = useState<string | null>(null)
  const [failed, setFailed] = useState(false)
  useDetailDocumentTitle(podcast.title)

  const state = availabilityState(podcast.inLibrary ? 'available' : 'new')
  const note = podcast.inLibrary
    ? podcast.openIn.length === 0
      ? t('podcast.inLibraryNoLink')
      : null
    : t('podcast.notInLibrary')
  const surface: CSSProperties | undefined = tint
    ? ({ '--tint': tint } as CSSProperties)
    : undefined
  // Apple's page: the gold action unless the library has it.
  const apple = (variant: 'primary' | 'secondary') =>
    podcast.storeUrl && (
      <Button asChild variant={variant} className="w-full">
        <a href={podcast.storeUrl} target="_blank" rel="noopener noreferrer">
          <ExternalLinkIcon aria-hidden />
          {t('podcast.viewInApple')}
        </a>
      </Button>
    )
  const latest = podcast.releaseDate && (
    <span key="v" className="type-data">
      {formatDay(podcast.releaseDate)}
    </span>
  )

  return (
    <article
      style={surface}
      className={cn('min-h-full', tint && 'detail-tint')}
      data-tinted={tint ? '' : undefined}
    >
      <DetailHeader
        backdrop={null}
        square
        cover={
          <MorphTarget>
            {podcast.poster && !failed ? (
              <img
                src={itunesImage(podcast.poster, '500')}
                srcSet={`${itunesImage(podcast.poster, '250')} 250w, ${itunesImage(podcast.poster, '500')} 500w`}
                sizes="(min-width: 640px) 176px, 112px"
                alt=""
                decoding="async"
                onLoad={(event) => setTint(sampleCoverTint(event.currentTarget))}
                onError={() => setFailed(true)}
                className="aspect-square w-full rounded-card bg-night-2 object-cover shadow-[0_12px_28px_rgb(0_0_0/0.45)] ring-1 ring-text/10"
              />
            ) : (
              <CoverFallback
                title={podcast.title}
                category="podcasts"
                className="aspect-square rounded-card"
              />
            )}
          </MorphTarget>
        }
      >
        <CategoryLine category="podcasts" />
        <DetailTitle>{podcast.title}</DetailTitle>
        {podcast.author && <p className="text-lg text-text">{podcast.author}</p>}
        <Facts>
          {podcast.episodeCount != null && (
            <span className="flex items-center gap-1.5">
              <MicIcon aria-hidden className="size-3.5 text-text-3" strokeWidth={1.75} />
              <span className="type-data text-text">
                {t('podcast.episodes', {
                  count: podcast.episodeCount,
                  number: formatNumber(podcast.episodeCount),
                })}
              </span>
            </span>
          )}
          {podcast.releaseDate && (
            <span className="flex items-center gap-1.5">
              <CalendarIcon aria-hidden className="size-3.5 text-text-3" strokeWidth={1.75} />
              <span className="sr-only">{t('podcast.latestEpisode')}</span>
              <span className="type-data text-text">{formatDay(podcast.releaseDate)}</span>
            </span>
          )}
          {podcast.genres[0] && <span>{podcast.genres[0]}</span>}
          {podcast.explicit && <StatusChip tone="neutral">{t('podcast.explicit')}</StatusChip>}
        </Facts>
      </DetailHeader>

      <DetailBody
        aside={
          <RequestCard
            cardRef={card}
            heading={t('podcast.availability')}
            state={state}
            note={note}
            journeyTitle={podcast.title}
            journeys={[]}
            openIn={podcast.openIn}
            openInPrimary
            action={podcast.openIn.length === 0 && apple('primary')}
          >
            {podcast.openIn.length > 0 && apple('secondary')}
          </RequestCard>
        }
      >
        <DetailTabs
          value={tab}
          onValueChange={setTab}
          tabs={[
            {
              value: 'details',
              label: t('detail.tabs.details'),
              content: (
                <div className="flex flex-col gap-6">
                  <FactList
                    rows={[
                      [t('podcast.author'), podcast.author],
                      [
                        t('detail.facts.genres'),
                        podcast.genres.length > 0 && podcast.genres.join(', '),
                      ],
                      [
                        t('podcast.episodesLabel'),
                        podcast.episodeCount != null && (
                          <span key="v" className="type-data">
                            {t('podcast.episodes', {
                              count: podcast.episodeCount,
                              number: formatNumber(podcast.episodeCount),
                            })}
                          </span>
                        ),
                      ],
                      [t('podcast.latestEpisode'), latest],
                    ]}
                  />
                  <Credit attributions={podcast.attributions} data="podcast_directory">
                    {(credit) => t('podcast.credit', { source: credit.source })}
                  </Credit>
                </div>
              ),
            },
          ]}
        />
      </DetailBody>
    </article>
  )
}

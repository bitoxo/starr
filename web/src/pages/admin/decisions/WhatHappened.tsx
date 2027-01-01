import { useTranslation } from 'react-i18next'

import type { AcquisitionService } from '@/api/acquisitionServices'
import type { WishlistReport } from '@/api/requests'
import type { AlbumQuestion } from '@/api/sorting'
import { TechnicalDetails } from '@/components/TechnicalDetails'
import type { AlbumStory } from '@/lib/albumStory'

import { AskedText } from './AskedAlbum'
import { DecisionReasons } from './DecisionReasons'
import { useDecisionText } from './text'
import { Why } from './Why'

/**
 * What the sorter decided about an album, or an admin after it, in one sentence, with the reasons
 * behind "Why?". An album about which nothing was decided says nothing.
 */
export function WhatHappened({
  title,
  story,
  report,
  asked,
  sorter,
  searched,
}: {
  title: string
  story: AlbumStory
  /** What the sorter said last. */
  report?: WishlistReport
  /** What it asks, if the admin can answer here. */
  asked?: AlbumQuestion
  sorter?: AcquisitionService
  /** The album is wanted, and nobody has files of it. */
  searched: boolean
}) {
  const { t } = useTranslation('admin')
  const text = useDecisionText()
  const { headline, refused, deliveries } = story
  // Its own words are English: for those who look for them.
  const message = headline?.type === 'question' ? report?.message : null
  if (!headline && !refused) return null
  const stopped =
    headline?.type === 'pending' && (sorter?.state === 'paused' || sorter?.state === 'silent')
      ? sorter.state
      : null
  return (
    <div className="flex flex-col items-start gap-1">
      <div className="flex flex-col gap-1.5 text-sm">
        {asked && headline?.type === 'question' ? (
          <AskedText question={asked} />
        ) : (
          headline && (
            <p className={headline.type === 'question' ? 'text-warn' : 'text-text'}>
              {text.headline(headline, searched)}
            </p>
          )
        )}
        {stopped && <p className="text-warn">{t(`decisions.pending.${stopped}`)}</p>}
        {refused && (
          <p className="text-warn">
            {text.said(refused)} {text.refused(refused)}
          </p>
        )}
      </div>
      {(deliveries.length > 0 || message) && (
        <Why title={title}>
          {deliveries.length > 0 && <DecisionReasons story={story} />}
          {message && <TechnicalDetails text={message} />}
        </Why>
      )}
    </div>
  )
}

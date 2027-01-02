import { useTranslation } from 'react-i18next'

import type { AcquisitionService } from '@/api/acquisitionServices'
import type { WishlistReport } from '@/api/requests'
import { TechnicalDetails } from '@/components/TechnicalDetails'
import type { AlbumStory } from '@/lib/albumStory'

import { Section } from '../requests/cells'
import { DecisionReasons } from './DecisionReasons'
import { useDecisionText } from './text'

/**
 * What the sorter decided about an album, or an admin after it, in one sentence. An album about
 * which nothing was decided says nothing; what the sorter asks is the state, and said there.
 */
export function WhatHappened({
  story: { headline, refused },
  sorter,
  searched,
}: {
  story: AlbumStory
  sorter?: AcquisitionService
  /** The album is wanted, and nobody has files of it. */
  searched: boolean
}) {
  const { t } = useTranslation('admin')
  const text = useDecisionText()
  const decided = headline?.type === 'question' ? null : headline
  if (!decided && !refused) return null
  const stopped =
    decided?.type === 'pending' && (sorter?.state === 'paused' || sorter?.state === 'silent')
      ? sorter.state
      : null
  return (
    <div className="flex max-w-prose flex-col gap-1.5 text-sm break-words">
      {decided && <p className="text-text">{text.headline(decided, searched)}</p>}
      {stopped && <p className="text-warn">{t(`decisions.pending.${stopped}`)}</p>}
      {refused && (
        <p className="text-warn">
          {text.said(refused)} {text.refused(refused)}
        </p>
      )}
    </div>
  )
}

/** Why: what every decision about the album rests on, and the words of the sorter itself. */
export function AlbumReasons({ story, report }: { story: AlbumStory; report?: WishlistReport }) {
  const { t } = useTranslation('admin')
  const { headline, refused, deliveries } = story
  // Its own words are English: for those who look for them.
  const message = headline?.type === 'question' ? report?.message : null
  // A delivery about which nothing was decided is in the history.
  if ((!headline && !refused) || (deliveries.length === 0 && !message)) return null
  return (
    <Section title={t('decisions.why.open')}>
      {deliveries.length > 0 && <DecisionReasons story={story} />}
      {message && <TechnicalDetails text={message} />}
    </Section>
  )
}

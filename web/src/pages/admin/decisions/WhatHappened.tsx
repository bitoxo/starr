import { ChevronDownIcon } from 'lucide-react'
import { type ReactNode, useId, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { AcquisitionService } from '@/api/acquisitionServices'
import type { WishlistAlbum } from '@/api/requests'
import { Disclosure } from '@/components/Disclosure'
import { TechnicalDetails } from '@/components/TechnicalDetails'
import { Button } from '@/components/ui/button'
import type { AlbumStory } from '@/lib/albumStory'
import { cn } from '@/lib/utils'

import { DecisionReasons } from './DecisionReasons'
import { useDecisionText } from './text'

/**
 * What the sorter decided about an album, or an admin after it, in one sentence, with the reasons
 * behind "Why?". An album about which nothing was decided says nothing.
 */
export function WhatHappened({
  title,
  story,
  report,
  sorter,
  searched,
}: {
  title: string
  story: AlbumStory
  /** What the sorter said last, while the album is on the list. */
  report?: WishlistAlbum['report']
  sorter?: AcquisitionService
  /** The album is wanted and not there. */
  searched: boolean
}) {
  const { t } = useTranslation('admin')
  const text = useDecisionText()
  const [open, setOpen] = useState(false)
  const reasonsId = useId()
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
        {headline && (
          <p className={headline.type === 'question' ? 'text-warn' : 'text-text'}>
            {text.headline(headline, searched)}
          </p>
        )}
        {stopped && <p className="text-warn">{t(`decisions.pending.${stopped}`)}</p>}
        {refused && (
          <p className="text-warn">
            {text.said(refused)} {text.refused(refused)}
          </p>
        )}
      </div>
      {(deliveries.length > 0 || message) && (
        <>
          <Button
            size="sm"
            variant="ghost"
            aria-expanded={open}
            aria-controls={reasonsId}
            aria-label={t('decisions.why.label', { title })}
            onClick={() => setOpen(!open)}
            className="-ml-3"
          >
            {t('decisions.why.open')}
            <ChevronDownIcon
              aria-hidden
              className={cn('transition-transform duration-(--dur-1)', open && 'rotate-180')}
            />
          </Button>
          <div id={reasonsId} className="w-full empty:hidden">
            <Disclosure open={open}>
              <Reasons>
                {deliveries.length > 0 && <DecisionReasons story={story} />}
                {message && <TechnicalDetails text={message} />}
              </Reasons>
            </Disclosure>
          </div>
        </>
      )}
    </div>
  )
}

/** The room to the sentence belongs to what opens. */
const Reasons = ({ children }: { children: ReactNode }) => (
  <div className="flex flex-col gap-2 pt-1 pb-2">{children}</div>
)

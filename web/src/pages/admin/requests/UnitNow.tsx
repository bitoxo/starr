import { useTranslation } from 'react-i18next'

import type { AdminRequestItem } from '@/api/requests'
import { JourneyNow } from '@/components/StatusJourney'
import { journeyState, requestState, stateLabel, type StateView } from '@/lib/states'

import { useFailureText } from '../failureText'
import { StateLead } from './StateLead'

/** The state of one requested thing, as the list shows it. */
export const unitState = (item: AdminRequestItem): StateView =>
  journeyState(item.journey, { admin: true }) ??
  requestState(item.state, item.stage, item.arrivingIn)

/** One movie, season, podcast or album: where it stands, in one sentence. */
export function UnitNow({
  item,
  listen = false,
}: {
  item: AdminRequestItem
  /** Listened to, not watched. */
  listen?: boolean
}) {
  const { t } = useTranslation()
  const failureText = useFailureText([item])
  const { journey } = item
  const state = unitState(item)
  const failure = item.state === 'failed' ? failureText(item, journey.source) : ''
  return (
    <StateLead state={state}>
      {failure ? (
        <>
          <p>
            {t('journey.adminExplain.failed', {
              context: journey.wishlist ? 'wishlist' : undefined,
              source: journey.source ?? t('downloadStage.someSource'),
            })}
          </p>
          <p className="border-l-2 border-bad pl-2.5 text-sm">{failure}</p>
        </>
      ) : journey.steps.length > 0 && item.decision !== 'pending_approval' ? (
        <JourneyNow journey={journey} music={listen || item.album != null} admin lead />
      ) : (
        <p>{stateLabel(state)}</p>
      )}
    </StateLead>
  )
}

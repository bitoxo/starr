import { useTranslation } from 'react-i18next'

import type { AdminRequestItem } from '@/api/requests'
import { JourneyNow } from '@/components/StatusJourney'
import { requestState, stateLabel, type StateView, unitState } from '@/lib/states'

import { useFailureText } from '../failureText'
import { StateLead } from './StateLead'

/** The state of one requested thing, as the list shows it. */
export const itemState = (item: AdminRequestItem): StateView =>
  unitState(item, { admin: true }) ?? requestState(item.state, item.stage, item.arrivingIn)

/** What it waits for the admin for, where its journey goes on as if nothing were the matter. */
function neededBeside({ needs, sourceMessage }: AdminRequestItem) {
  switch (needs) {
    case 'answer':
    case 'add_edition':
    case 'check_music_file':
    case 'rename_file':
    case 'check_folder':
    case 'confirm_match':
    case 'check_server':
    case 'resume_sorter':
      return needs
    // A private one while it is locked: the message is left out.
    case 'check_source':
      return sourceMessage ? null : needs
    default:
      return null
  }
}

/** One movie, season, podcast or album: where it stands, in one sentence. */
export function UnitNow({
  item,
  listen = false,
}: {
  item: AdminRequestItem
  /** Listened to, not watched. */
  listen?: boolean
}) {
  const { t } = useTranslation(['common', 'admin'])
  const failureText = useFailureText([item])
  const { journey } = item
  const state = itemState(item)
  const needed = neededBeside(item)
  const failure = item.state === 'failed' ? failureText(item, journey.source) : ''
  return (
    <StateLead state={state}>
      {needed ? (
        <p>{t(`admin:requests.needs.${needed}`)}</p>
      ) : item.answered ? (
        <p>{t(`journey.answered.${item.answered}`)}</p>
      ) : failure ? (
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
        <JourneyNow journey={journey} music={listen || item.album != null} lead />
      ) : (
        <p>{stateLabel(state)}</p>
      )}
    </StateLead>
  )
}

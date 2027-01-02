import i18n from 'i18next'
import { describe, expect, it } from 'vitest'

import {
  acquisitionState,
  cardState,
  journeyState,
  memberRequestState,
  notificationState,
  requestState,
  type Journey,
  type JourneyStep,
  STATES,
  stateLabel,
  stateWord,
  unitState,
  unitsState,
} from '@/lib/states'

function journey(steps: Partial<JourneyStep>[], names: Partial<Journey> = {}): Journey {
  return {
    ...names,
    steps: steps.map((s) => ({ step: 'requested', status: 'done', ...s }) as JourneyStep),
  }
}

const downloading = journey([
  { step: 'requested', status: 'done' },
  { step: 'approved', status: 'done' },
  { step: 'downloading', status: 'current', progress: 0.35 },
  { step: 'ready', status: 'upcoming' },
])

const ADMIN = { admin: true }

describe('admins read the current step of a journey', () => {
  it('downloading carries its percentage', () => {
    const view = journeyState(downloading, ADMIN)
    expect(view).toEqual({ key: 'downloading', percent: 0.35 })
    expect(stateLabel(view!)).toBe('Downloading 35%')
  })

  it('a warning at import is "Stuck at import", never "Downloading 100%"', () => {
    const stuck = journey([
      { step: 'downloading', status: 'done', progress: 1 },
      { step: 'importing', status: 'warning' },
    ])
    expect(stateLabel(journeyState(stuck, ADMIN)!)).toBe('Stuck at import')
    expect(STATES.stuckAtImport.tone).toBe('warn')
  })

  it('another warning needs attention', () => {
    const warn = journey([{ step: 'downloading', status: 'warning', progress: 0.4 }])
    expect(stateLabel(journeyState(warn, ADMIN)!)).toBe('Needs attention')
  })

  it('arriving names the media server', () => {
    const arriving = journey([{ step: 'arriving', status: 'current' }], { library: 'Jellyfin' })
    expect(stateLabel(journeyState(arriving, ADMIN)!)).toBe('Arriving in Jellyfin')
  })

  it('held is "Held – <source> paused"', () => {
    const held = journey([{ step: 'held', status: 'current' }], { source: 'Radarr' })
    expect(stateLabel(journeyState(held, ADMIN)!)).toBe('Held – Radarr paused')
  })

  it('declined, withdrawn and revoked use one word each', () => {
    const end = (step: JourneyStep['step'], status: JourneyStep['status']) =>
      stateLabel(journeyState(journey([{ step, status }]), ADMIN)!)
    expect(end('declined', 'failed')).toBe('Declined')
    expect(end('withdrawn', 'ended')).toBe('Withdrawn')
    expect(end('cancelled', 'ended')).toBe('Withdrawn')
    expect(end('revoked', 'failed')).toBe('Revoked')
    expect(end('removed', 'ended')).toBe('No longer in the library')
    expect(end('searching', 'failed')).toBe('Failed')
  })

  it('ready is available, partly ready is partly available', () => {
    expect(journeyState(journey([{ step: 'ready', status: 'done' }]), ADMIN)?.key).toBe('available')
    expect(journeyState(journey([{ step: 'ready', status: 'current' }]), ADMIN)?.key).toBe(
      'partlyAvailable',
    )
  })

  it('a journey without steps has no state', () => {
    expect(journeyState({ steps: [] })).toBeNull()
  })
})

describe('several units aggregate to one state for admins', () => {
  const unit = (j: Journey, season: number) => ({ season, journey: j })
  const ready = journey([{ step: 'ready', status: 'done' }])
  const waiting = journey([{ step: 'awaiting_approval', status: 'current' }])
  const declined = journey([{ step: 'declined', status: 'failed' }])

  it('something going on wins over what is done', () => {
    expect(unitsState([unit(ready, 1), unit(downloading, 2)], ADMIN)?.key).toBe('downloading')
  })

  it('the earliest step in progress wins', () => {
    expect(unitsState([unit(downloading, 1), unit(waiting, 2)], ADMIN)?.key).toBe(
      'awaitingApproval',
    )
  })

  it('all ready is available; some ready is partly available, counted', () => {
    expect(unitsState([unit(ready, 1), unit(ready, 2)], ADMIN)?.key).toBe('available')
    const partly = unitsState([unit(ready, 1), unit(declined, 2)], ADMIN)
    expect(stateLabel(partly!)).toBe('1 of 2 seasons')
    const albums = unitsState(
      [
        { album: 'a', journey: ready },
        { album: 'b', journey: ready },
        { album: 'c', journey: declined },
      ],
      ADMIN,
    )
    expect(stateLabel(albums!)).toBe('2 of 3 albums')
  })

  it('a single album partly there counts its tracks', () => {
    const partly = (tracks?: { have: number; total: number }) => ({
      album: 'a',
      journey: journey([{ step: 'ready', status: 'current', note: 'partly_ready', tracks }]),
    })
    const counted = partly({ have: 11, total: 12 })
    expect(stateLabel(unitsState([counted], ADMIN)!)).toBe('11 of 12 tracks')
    expect(stateLabel(unitsState([partly()], ADMIN)!)).toBe('Partly available')
    expect(stateLabel(unitsState([counted, { album: 'b', journey: ready }], ADMIN)!)).toBe(
      '1 of 2 albums',
    )
  })

  it('withdrawn wins over declined, revoked over both', () => {
    const withdrawn = journey([{ step: 'cancelled', status: 'ended' }])
    const revoked = journey([{ step: 'revoked', status: 'failed' }])
    expect(unitsState([unit(declined, 1), unit(withdrawn, 2)], ADMIN)?.key).toBe('withdrawn')
    expect(unitsState([unit(declined, 1), unit(declined, 2)], ADMIN)?.key).toBe('declined')
    const removed = journey([{ step: 'removed', status: 'ended' }])
    const three = [unit(removed, 1), unit(declined, 2), unit(withdrawn, 3)]
    expect(unitsState(three, ADMIN)?.key).toBe('withdrawn')
    expect(unitsState([unit(withdrawn, 1), unit(revoked, 2)], ADMIN)?.key).toBe('revoked')
  })

  it('asks for the admin before all else, and only admins', () => {
    const stuck = { ...unit(downloading, 1), needs: 'check_server' as const }
    expect(unitsState([stuck, unit(waiting, 2)], { admin: true })?.key).toBe('needsYou')
    expect(unitsState([stuck])?.key).toBe('coming')
    const approval = { ...unit(downloading, 1), needs: 'approval' as const }
    expect(unitsState([approval], { admin: true })?.key).toBe('awaitingApproval')
  })

  it('nothing is null', () => {
    expect(unitsState([], ADMIN)).toBeNull()
  })
})

describe('members read three words, in every category', () => {
  const key = (steps: Partial<JourneyStep>[]) => journeyState(journey(steps))?.key
  const coming = journey([
    { step: 'requested' },
    { step: 'coming', status: 'current', progress: 0.35 },
    { step: 'ready', status: 'upcoming' },
  ])
  const there = journey([{ step: 'coming' }, { step: 'ready' }])
  const waiting = journey([{ step: 'awaiting_approval', status: 'current' }])

  it('Requested, Coming, There', () => {
    expect(stateLabel(journeyState(waiting)!)).toBe('Requested')
    expect(stateLabel(journeyState(coming)!)).toBe('Coming')
    expect(stateLabel(journeyState(there)!)).toBe('There')
  })

  it('a part is there too, and says so only where no line stands beside it', () => {
    const partly = journeyState(journey([{ step: 'ready', status: 'current' }]))!
    expect(stateLabel(partly)).toBe('There, in part')
    expect(stateWord(partly)).toBe('There')
    expect(STATES.partlyThere.outline).toBe(true)
  })

  it('what ended says how', () => {
    expect(key([{ step: 'coming', status: 'failed' }])).toBe('failed')
    expect(key([{ step: 'declined', status: 'failed' }])).toBe('declined')
    expect(key([{ step: 'revoked', status: 'failed' }])).toBe('revoked')
    expect(key([{ step: 'cancelled', status: 'ended' }])).toBe('withdrawn')
    expect(key([{ step: 'removed', status: 'ended' }])).toBe('removed')
  })

  it('a whole request is there as soon as a part of it is, else it says what is behind', () => {
    const failed = journey([{ step: 'coming', status: 'failed' }])
    const declined = journey([{ step: 'declined', status: 'failed' }])
    const units = (...journeys: Journey[]) =>
      unitsState(journeys.map((j, i) => ({ season: i + 1, journey: j })))?.key
    expect(units(there, there)).toBe('there')
    expect(units(there, coming)).toBe('partlyThere')
    expect(units(there, declined)).toBe('partlyThere')
    expect(units(coming, waiting)).toBe('requested')
    expect(units(coming, failed)).toBe('failed')
    expect(units(coming, declined)).toBe('coming')
    expect(units(declined, declined)).toBe('declined')
  })

  it('a request without journeys reads the same', () => {
    const words = (
      ['pending_approval', 'approved', 'submitted', 'in_progress', 'available'] as const
    ).map((state) => stateLabel(memberRequestState(state)))
    expect(words).toEqual(['Requested', 'Coming', 'Coming', 'Coming', 'There'])
    expect(memberRequestState('rejected').key).toBe('declined')
  })
})

describe('cards', () => {
  it('a request by someone else is not the member’s own', () => {
    const view = cardState({ status: 'requested', requestedByMe: false, journeys: [] })
    expect(stateLabel(view!)).toBe('Requested by someone')
    expect(STATES.requestedByOthers.tone).toBe('neutral')
  })

  it('the member’s own request shows where it is, not "Requested"', () => {
    const view = cardState({
      status: 'requested',
      requestedByMe: true,
      journeys: [{ journey: journey([{ step: 'coming', status: 'current' }]) }],
    })
    expect(stateLabel(view!)).toBe('Coming')
  })

  it('new titles have no chip', () => {
    expect(cardState({ status: 'new', requestedByMe: false, journeys: [] })).toBeNull()
  })

  it('a finished journey does not hide partial availability', () => {
    const view = cardState({
      status: 'partially_available',
      requestedByMe: true,
      journeys: [{ journey: journey([{ step: 'ready', status: 'done' }]) }],
    })
    expect(view?.key).toBe('partlyThere')
  })

  it('partly available can count its units', () => {
    expect(stateLabel({ key: 'partlyAvailable', have: 1, total: 2, unit: 'seasons' })).toBe(
      '1 of 2 seasons',
    )
    expect(stateLabel({ key: 'partlyAvailable', have: 8, total: 12, unit: 'tracks' })).toBe(
      '8 of 12 tracks',
    )
    expect(STATES.partlyAvailable.outline).toBe(true)
  })
})

describe('an album only the admin brings', () => {
  const listed = journey(
    [
      { step: 'requested' },
      { step: 'approved' },
      { step: 'listed', status: 'current' },
      { step: 'ready', status: 'upcoming' },
    ],
    { wishlist: true },
  )

  it('waits for files and is not searched for', () => {
    expect(stateLabel(journeyState(listed, ADMIN)!)).toBe('Waiting for files')
    expect(unitsState([{ journey: listed, album: 'a' }], ADMIN)).toEqual({ key: 'waitingForFiles' })
  })
})

describe('request and acquisition states map onto the same table', () => {
  it('requests', () => {
    expect(stateLabel(requestState('pending_approval'))).toBe('Waiting for approval')
    expect(stateLabel(requestState('rejected'))).toBe('Declined')
    expect(stateLabel(requestState('cancelled'))).toBe('Withdrawn')
    expect(stateLabel(requestState('submitted'))).toBe('Searching')
    expect(stateLabel(requestState('submitted', null, null, { byHand: true }))).toBe(
      'Waiting for files',
    )
    expect(stateLabel(requestState('in_progress', 'importing'))).toBe('Importing')
    expect(stateLabel(requestState('in_progress', 'arriving', 'Plex'))).toBe('Arriving in Plex')
    expect(STATES[requestState('rejected').key].tone).toBe('bad')
  })

  it('acquisitions', () => {
    expect(stateLabel(acquisitionState('pending', { held: true, source: 'Sonarr' }))).toBe(
      'Held – Sonarr paused',
    )
    expect(stateLabel(acquisitionState('submitted'))).toBe('Searching')
    expect(stateLabel(acquisitionState('failed'))).toBe('Failed')
    expect(stateLabel(acquisitionState('cancelled'))).toBe('Withdrawn')
    // Not sent to the source yet: admins see it waiting, not "Approved".
    expect(stateLabel(acquisitionState('pending'))).toBe('Queued')
    expect(STATES[acquisitionState('pending').key].tone).toBe('info')
  })

  it('notifications take their tone from the table', () => {
    expect(notificationState('request_rejected')).toBe('declined')
    expect(notificationState('request_available')).toBe('available')
    expect(notificationState('account_locked')).toBeNull()
  })

  it('every state has a label, a tone and an icon', () => {
    for (const [key, entry] of Object.entries(STATES)) {
      expect(i18n.exists(`common:state.${key}`), key).toBe(true)
      expect(entry.icon).toBeTruthy()
    }
  })
})

it('leaves an album there while what came for it goes back', () => {
  const at = (step: 'ready' | 'arriving', status: 'done' | 'current') =>
    unitState(
      { answered: 'again', journey: journey([{ step, status }], { library: 'Navidrome' }) },
      { admin: true },
    )?.key
  expect(at('ready', 'done')).toBe('available')
  expect(at('arriving', 'current')).toBe('searching')
})

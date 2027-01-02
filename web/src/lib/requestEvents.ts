import type { RequestEvent } from '@/api/requests'

/*
 * What Starr itself wrote into the history of requests is stored in English, for old and new rows
 * alike. Here each of those lines is told apart, so that the page can say it in the admin's
 * language, or leave out what says nothing. The lines are written in `crates/starr-db`:
 * `requests.rs`, and below `requests/` in `by_hand.rs`, `moves.rs` and `album_matches.rs`; and in
 * `crates/starr-worker/src/requests.rs`. A line that changes there changes here.
 */

export type StarrsLine =
  | 'approvalUndone'
  | 'arrived'
  | 'artistOff'
  | 'attached'
  | 'albumAgain'
  | 'albumKept'
  | 'albumRefused'
  | 'foundAlbum'
  | 'foundLabel'
  | 'foundNote'
  | 'foundScene'
  | 'foundSeason'
  | 'keptOld'
  | 'monitored'
  | 'moved'
  | 'movedMany'
  | 'moveStopped'
  | 'notInLibrary'
  | 'notInSource'
  | 'notMonitored'
  | 'putBack'
  | 'recognised'
  | 'restarted'
  | 'retried'
  | 'sourceRemoved'
  | 'wantedAgain'
  | 'wrongAlbum'

/** Rows of development builds before 0.17.0 call Starr as a source of music "the wishlist". */
export const sourceName = (name: string | undefined) => (name === 'the wishlist' ? 'Starr' : name)

/** What the history calls a source that was removed from Starr before its albums moved. */
export const REMOVED_SOURCE = 'a removed source'

const LINES: [RegExp, StarrsLine | null][] = [
  // How many seasons or albums it was: the request lists them.
  [/^\d+ item\(s\)(?: cancelled)?$/, null],
  [/^(?<count>\d+) attached to running acquisitions$/, 'attached'],
  [/^new season of a followed series$/, 'foundSeason'],
  [/^new album of a followed artist$/, 'foundAlbum'],
  [/^new album on a followed label$/, 'foundLabel'],
  [/^new scene of a followed performer or studio$/, 'foundScene'],
  [/^an album they had noted as missing$/, 'foundNote'],
  [/^no longer in the library$/, 'notInLibrary'],
  [/^the title is no longer in (?<source>.+)$/, 'notInSource'],
  [/^(?<source>.+) monitors .+, but not its artist, so it does not search for it: /, 'artistOff'],
  [/^(?<source>.+) does not show .+ as monitored after the write$/, 'notMonitored'],
  [/^the source (?<source>.+) was removed from Starr$/, 'sourceRemoved'],
  [/^approval undone$/, 'approvalUndone'],
  [/^acquisition retried$/, 'retried'],
  [/^acquisition restarted by a new approval$/, 'restarted'],
  [/^monitoring switched on again$/, 'monitored'],
  [/^the move to (?:Starr|the wishlist) was called off$/, 'moveStopped'],
  [/^“(?<title>.+)” moved from (?<from>.+) to (?<to>.+)$/, 'moved'],
  [/^(?<count>\d+) albums moved from (?<from>.+) to (?<to>.+)$/, 'movedMany'],
  [/^“(?<title>.+)” marked as arrived by hand$/, 'arrived'],
  [/^“(?<title>.+)” (?:is wanted again|put back on the wishlist)$/, 'wantedAgain'],
  [/^“(?<title>.+)” is the wrong album, wanted again$/, 'wrongAlbum'],
  [/^“(?<title>.+)” is there with the files an admin put back$/, 'putBack'],
  [/^“(?<title>.+)” is there with the old files an admin kept$/, 'keptOld'],
  [/^“(?<title>.+)” recognised on (?<server>.+) without a MusicBrainz ID \(.*\)$/, 'recognised'],
  [
    /^“(?<title>.+)” is not the album on (?<server>.+) \(“(?<found>.+?)”(?: by |, |\)).*$/,
    'albumRefused',
  ],
  [/^“(?<title>.+)” is asked about again$/, 'albumAgain'],
  [/^“(?<title>.+)” is still there, says an admin$/, 'albumKept'],
]

export type EventPart = { line: StarrsLine; values: Record<string, string> } | { text: string }

/** What the detail of an event says; nothing of it is left where Starr only counted. */
export function eventDetail({ detail, trigger, toState }: RequestEvent): EventPart[] {
  if (!detail) return []
  // An admin's reason, word for word, even if it reads like one of Starr's.
  if (trigger === 'admin' && toState === 'rejected') return [{ text: detail }]
  const whole = known(detail)
  if (whole !== undefined) return whole
  const parts = detail.split('; ').map(known)
  // Several of Starr's lines in one; anything else stays as it is.
  return parts.every((part) => part !== undefined) ? parts.flat() : [{ text: detail }]
}

/** The line of Starr's that `text` is, if it is one. */
export function starrsLine(text: string | null | undefined): EventPart | undefined {
  return text ? known(text)?.[0] : undefined
}

function known(detail: string): EventPart[] | undefined {
  for (const [pattern, line] of LINES) {
    const match = pattern.exec(detail)
    if (match) return line ? [{ line, values: { ...match.groups } }] : []
  }
  return undefined
}

const AT_A_SERVICE: StarrsLine[] = ['artistOff', 'notInSource', 'notMonitored', 'sourceRemoved']

/**
 * Whether only the admin brought the albums, `before` and `after` each event; `now`: they do so
 * now. Before albums came to Starr, their former source searched for them.
 */
export function wereByHand(
  events: (RequestEvent | undefined)[],
  now: boolean,
): { before: boolean; after: boolean }[] {
  let after = now
  return events
    .toReversed()
    .map((event) => {
      const here = { before: after, after }
      for (const part of event ? eventDetail(event) : []) {
        if (!('line' in part)) continue
        const { line, values } = part
        if (line === 'moved' || line === 'movedMany')
          here.before = now && sourceName(values.from) === 'Starr'
        // Only a service it stood with leaves these behind.
        else if (AT_A_SERVICE.includes(line) && sourceName(values.source) !== 'Starr')
          here.before = false
      }
      after = here.before
      return here
    })
    .toReversed()
}

/**
 * Who did it, where that is somebody: for Starr's own steps, the server names the job, and for a
 * service that was removed, the page it was done on.
 */
export function eventActor({ trigger, actor, detail }: RequestEvent): string | null {
  if (trigger === 'system' || !actor) return null
  return actor === 'services' && /^the source .+ was removed from Starr$/.test(detail ?? '')
    ? null
    : actor
}

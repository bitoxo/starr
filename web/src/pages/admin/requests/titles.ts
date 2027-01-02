import {
  type AdminRequest,
  type AdminRequestItem,
  type RequestTitle,
  seasonLabel,
} from '@/api/requests'

import { fullTitle } from './cells'

/** "Night Bus – Some Artist", "Severance – S01, S02": what the controls of a row are called by. */
export function titleName({ album, requests }: RequestTitle): string {
  const request = requests[0]?.request
  if (!request) return ''
  if (album) return fullTitle(album.title, request.title)
  const seasons = new Set(requests.flatMap((r) => r.request.items.map((i) => i.season)))
  return fullTitle(request.title, seasonLabel([...seasons]))
}

export const pending = (r: Pick<AdminRequest, 'items'>) =>
  r.items.some((i) => i.decision === 'pending_approval')

export const canDecide = (r: AdminRequest) => !r.redacted && (pending(r) || r.canRevoke)

/** What a request still asks for, or has got; not what was declined, withdrawn or revoked. */
export const isOpen = (i: Pick<AdminRequestItem, 'decision'>) =>
  i.decision === 'pending_approval' || i.decision === 'approved'

/** Which album or season it is, the same for every member. */
const unitOf = (i: Pick<AdminRequestItem, 'album' | 'season'>) =>
  i.album?.id ?? String(i.season ?? '')

/** "Night Bus" or "S02"; a movie and a podcast are one thing. */
const unitName = (i: { album?: { title: string } | null; season?: number | null }) =>
  i.album?.title ?? seasonLabel([i.season])

/**
 * A request an admin decides about from a title: with the items they look at, what these are called
 * if there can be several (`units`), and what the decision is about besides.
 */
export type Deciding = AdminRequest & { name: string; units: string | null; besides: string[] }

/** An approval is about what waits, a revocation about all there is. */
type Decision = 'pending' | 'revoke'

/** The requests of the chosen titles; one for several albums can be in several of them. */
export function toDecide(titles: RequestTitle[], decision: Decision): Deciding[] {
  const which = decision === 'pending' ? pending : (r: AdminRequest) => r.canRevoke
  const found = new Map<number, { request: AdminRequest; others: string[] }>()
  for (const { requests } of titles) {
    for (const { request, otherItems } of requests) {
      if (request.redacted || !which(request)) continue
      const items = [...(found.get(request.id)?.request.items ?? []), ...request.items]
      const others = otherItems
        .filter((o) => decision === 'revoke' || o.pending)
        .flatMap(({ album, season }) => album ?? seasonLabel([season]) ?? [])
      found.set(request.id, { request: { ...request, items }, others })
    }
  }
  return [...found.values()].map(({ request, others }) => {
    // Another row of the same request may be chosen too.
    const chosen = new Set(request.items.map(unitName))
    return named(
      request,
      others.filter((one) => !chosen.has(one)),
      decision,
    )
  })
}

/** `all` of a request, of which the admin looks at `items`. */
export function deciding(all: AdminRequest, items: AdminRequestItem[], decision: Decision) {
  const others = all.items
    .filter((i) => is(i, decision) && !items.some((mine) => mine.id === i.id))
    .flatMap((i) => unitName(i) ?? [])
  return named({ ...all, items }, others, decision)
}

const is = (i: AdminRequestItem, decision: Decision) =>
  decision === 'pending' ? i.decision === 'pending_approval' : isOpen(i)

function named(request: AdminRequest, besides: string[], decision: Decision): Deciding {
  const items = request.items.filter((i) => is(i, decision))
  const albums = items.flatMap((i) => i.album?.title ?? [])
  const seasons = seasonLabel(items.map((i) => i.season))
  const units = albums.length > 0 ? albums.join(', ') : seasons
  return {
    ...request,
    items,
    name:
      albums.length > 0 ? fullTitle(units ?? '', request.title) : fullTitle(request.title, seasons),
    units,
    besides,
  }
}

/** Who else wants what is open in `request`, of all who asked for the title: all of it, or some. */
export function stillWanted(
  request: AdminRequest,
  all: AdminRequest[],
): { wanted: 'all' | 'some' | 'none'; names: string[] } {
  const mine = new Set(request.items.filter(isOpen).map(unitOf))
  const names = new Set<string>()
  const units = new Set<string>()
  for (const other of all) {
    if (other.member.id === request.member.id) continue
    for (const unit of other.items.filter(isOpen).map(unitOf)) {
      if (!mine.has(unit)) continue
      units.add(unit)
      names.add(other.member.displayName)
    }
  }
  return {
    wanted: units.size === 0 ? 'none' : units.size < mine.size ? 'some' : 'all',
    names: [...names],
  }
}

/** A fault says more than an approval, and that one over a quota waits more than that it waits. */
const urgency = (i: AdminRequestItem) =>
  i.needs && i.needs !== 'approval' ? 2 : i.overQuota ? 1 : 0

/** Of items several members asked for, each thing once: the one that needs the admin most. */
export function sameForAll(items: AdminRequestItem[]): AdminRequestItem[] {
  const all = new Map<string, AdminRequestItem>()
  for (const item of items) {
    const key = unitOf(item)
    const before = all.get(key)
    if (!before || urgency(item) > urgency(before)) all.set(key, item)
  }
  return [...all.values()]
}

/**
 * What an opened request shows of a title that `others` asked for too, each thing once: how it goes
 * with the request itself, and of the others what it does not ask for (any more).
 */
export function unitsOfOpened(request: AdminRequest, others: AdminRequest[]): AdminRequestItem[] {
  const theirs = others.flatMap((r) => r.items)
  const all = new Map<string, AdminRequestItem>()
  for (const item of [
    ...request.items.filter(isOpen),
    ...theirs.filter((i) => i.decision === 'approved'),
    ...theirs.filter((i) => i.decision === 'pending_approval'),
    ...request.items,
  ]) {
    if (!all.has(unitOf(item))) all.set(unitOf(item), item)
  }
  return [...all.values()].sort((a, b) => (a.season ?? 0) - (b.season ?? 0))
}

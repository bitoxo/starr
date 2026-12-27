import type { AccountCell, AccountInventory, AccountMatrix } from '@/api/accounts'
import type { CategoryName, CategorySettings } from '@/api/categories'
import type { Entitlement, Member } from '@/api/members'
import type { Service } from '@/api/services'

/*
 * What a change in Starr will do to accounts on media servers, said before the admin makes it. The
 * same rules as the server's planner (`starr-core`: `libraries::desired`, `provisioning::plan`),
 * applied to what the admin pages already read: a member's account gets the libraries of the
 * categories they have, is disabled when none is left, and stays as it is while one of them has no
 * libraries chosen. The plan has the last word; this only says what to expect. The pages don't know
 * whether an account is disabled already, so such an account can be counted once too often.
 */

/**
 * What account writes do on a server now: only `live` changes accounts. `unknown` while the services
 * are not loaded, or cannot be: then they may be live.
 */
export type WritesNow = 'live' | 'paused' | 'planOnly' | 'tooOld' | 'unknown'

const mayBeLive = (now: WritesNow) => now === 'live' || now === 'unknown'

/** The server does no more changes than this to accounts in an hour without asking (its cap). */
export const CHANGES_WITHOUT_ASKING = 5

/** How long the last scan of a server no category uses is believed. */
const SCAN_HOLDS_MS = 60 * 60 * 1000

export function writesNow(service: Pick<Service, 'writes' | 'lastError'>): WritesNow {
  const state = service.writes.state ?? 'planOnly'
  return state === 'live' && service.lastError === 'version_unsupported' ? 'tooOld' : state
}

type ChangingMember = Pick<Member, 'id' | 'status' | 'entitlements'>

/** What the admin pages read; each part is absent until it is loaded, and when that fails. */
export interface AccountWorld {
  services: Service[] | undefined
  categories: CategorySettings[] | undefined
  matrix: AccountMatrix | undefined
  members: ChangingMember[] | undefined
}

export interface ServerChange {
  /** `null`: no server by name, because the services are not known. */
  serviceId: number | null
  name: string
  now: WritesNow
  /** Accounts disabled, and accounts left with fewer libraries; `null`: not known right now. */
  counts: { disabled: number; narrowed: number } | null
  /** Disabling sets a random password: the server has no off switch (Navidrome). */
  scrambles: boolean
  /** No category uses the server any more: Starr leaves its accounts as they are. */
  released: boolean
  /** No category used the server so far: Starr starts to act on its accounts again. */
  resumes?: boolean
}

type MappedLibrary = CategorySettings['consumers'][number]['libraries'][number]

/** What a member gets on one server: libraries, and categories that have none chosen yet. */
interface Grant {
  libraries: MappedLibrary[]
  waitsFor: CategoryName[]
}

function rolesOn(categories: CategorySettings[], serviceId: number) {
  return categories.flatMap((c) =>
    c.consumers
      .filter((role) => role.serviceId === serviceId)
      .map((role) => ({ category: c.category, enabled: c.enabled, libraries: role.libraries })),
  )
}

function grantOn(
  categories: CategorySettings[],
  entitlements: Entitlement[],
  serviceId: number,
): Grant {
  const roles = rolesOn(categories, serviceId).filter(
    (role) => role.enabled && entitlements.some((e) => e.category === role.category && e.enabled),
  )
  return {
    libraries: roles.flatMap((role) => role.libraries),
    waitsFor: roles.filter((role) => role.libraries.length === 0).map((role) => role.category),
  }
}

function effect(before: Grant, after: Grant): 'disabled' | 'narrowed' | null {
  if (after.waitsFor.length > 0) return null
  const waited = before.waitsFor.length > 0
  if (after.libraries.length === 0) {
    return waited || before.libraries.length > 0 ? 'disabled' : null
  }
  // Starr left a waiting account alone: from now on it sees only what its categories give.
  if (waited) return 'narrowed'
  const kept = new Set(after.libraries.map((l) => l.id))
  return before.libraries.every((l) => kept.has(l.id)) ? null : 'narrowed'
}

/** An account Starr would change: owned, and neither ignored, an admin's nor gone. */
function changeable(cell: AccountCell | undefined): cell is AccountCell {
  return (
    cell?.account != null &&
    cell.state !== 'ignored' &&
    cell.state !== 'privileged' &&
    cell.state !== 'missing'
  )
}

function scramblesOn(world: AccountWorld, serviceId: number): boolean {
  const known = world.matrix?.services.find((s) => s.id === serviceId)
  if (known) return known.disablesByPassword
  return world.services?.find((s) => s.id === serviceId)?.adapterType === 'navidrome'
}

/** Whether the change takes anything from anybody: a category, a server or a library. */
function takesAway(
  { categories, members }: AccountWorld,
  after: CategorySettings[] | undefined,
  entitlementsAfter: (member: ChangingMember) => Entitlement[],
): boolean {
  const has = (list: Entitlement[], category: CategoryName) =>
    list.some((e) => e.category === category && e.enabled)
  if (
    members?.some((m) =>
      m.entitlements.some((e) => e.enabled && !has(entitlementsAfter(m), e.category)),
    )
  ) {
    return true
  }
  return (categories ?? []).some((before) => {
    if (!before.enabled) return false
    const now = after?.find((c) => c.category === before.category)
    if (!now?.enabled) return before.consumers.length > 0
    return before.consumers.some((role) => {
      const left = now.consumers.find((r) => r.id === role.id)?.libraries
      if (!left) return true
      // The first libraries end the wait of accounts Starr left alone.
      if (role.libraries.length === 0) return left.length > 0
      return left.length > 0 && !role.libraries.every((l) => left.some((k) => k.id === l.id))
    })
  })
}

/**
 * What happens to accounts, per media server, if the categories become `after` or members'
 * entitlements what `entitlementsAfter` says. Servers without a change are left out. Without the
 * services or the categories it only says that accounts may change, if anything is taken away.
 */
export function accountChanges(
  world: AccountWorld,
  after: CategorySettings[] | undefined,
  entitlementsAfter: (member: ChangingMember) => Entitlement[] = (m) => m.entitlements,
): ServerChange[] {
  const { services, categories: before, members } = world
  if (!services) {
    if (!takesAway(world, after, entitlementsAfter)) return []
    const unknown = { serviceId: null, name: '', now: 'unknown' as const, counts: null }
    return [{ ...unknown, scrambles: false, released: false }]
  }
  const servers = services.filter((service) => service.writes.kind === 'accounts')
  if (!before || !after) {
    if (!takesAway(world, after, entitlementsAfter)) return []
    return servers.map((service) => ({
      serviceId: service.id,
      name: service.name,
      now: writesNow(service),
      counts: null,
      scrambles: scramblesOn(world, service.id),
      released: false,
    }))
  }
  return servers.flatMap((service): ServerChange[] => {
    const { id } = service
    if (rolesOn(before, id).length === 0) return []
    const base = {
      serviceId: id,
      name: service.name,
      now: writesNow(service),
      scrambles: scramblesOn(world, service.id),
    }
    // Read before a category used the server: it knows nothing about it yet.
    const matrix = world.matrix?.services.some((s) => s.id === id) ? world.matrix : undefined
    const cellOf = (memberId: number) =>
      matrix?.members.find((m) => m.id === memberId)?.cells.find((c) => c.serviceId === id)

    if (rolesOn(after, id).length === 0) {
      const none = matrix && !matrix.members.some((m) => changeable(cellOf(m.id)))
      return none ? [] : [{ ...base, released: true, counts: { disabled: 0, narrowed: 0 } }]
    }
    if (!members) {
      const same = JSON.stringify(rolesOn(before, id)) === JSON.stringify(rolesOn(after, id))
      return same ? [] : [{ ...base, released: false, counts: null }]
    }
    const counts = { disabled: 0, narrowed: 0 }
    for (const member of members) {
      const status = matrix?.members.find((m) => m.id === member.id)?.status ?? member.status
      const cell = cellOf(member.id)
      if (status !== 'active' || (matrix && !changeable(cell))) continue
      const what = effect(
        grantOn(before, member.entitlements, id),
        grantOn(after, entitlementsAfter(member), id),
      )
      // Locked with a random password already: there is nothing left to disable.
      if (what && !(what === 'disabled' && cell?.lockedByStarr)) counts[what] += 1
    }
    if (counts.disabled + counts.narrowed === 0) return []
    return [{ ...base, released: false, counts: matrix ? counts : null }]
  })
}

/**
 * What happens to accounts on a server no category uses, once members open `category` there. Starr
 * left them alone and plans every linked one again: it is disabled unless its active member has the
 * category, whose accounts wait for libraries (`accountChanges` says what choosing them does). The
 * matrix leaves such a server out, so this goes by its own `inventory`. Nobody scans it either: an
 * account that was off a while ago may be on again, so then there are no numbers. Not said: Starr
 * deletes accounts it created whose member's deletion is due, which this list does not tell.
 */
export function changesOnceUsed(
  world: AccountWorld,
  service: Service,
  category: CategoryName,
  inventory: AccountInventory | undefined,
): ServerChange[] {
  const { categories, members } = world
  if (service.writes.kind !== 'accounts' || !categories) return []
  if (rolesOn(categories, service.id).length > 0) return []
  const scrambles = scramblesOn(world, service.id)
  const base = {
    serviceId: service.id,
    name: service.name,
    now: writesNow(service),
    scrambles,
    released: false,
    resumes: true,
  }
  if (!inventory || !members) return [{ ...base, counts: null }]
  const offered = categories.some((c) => c.category === category && c.enabled)
  const waits = (memberId: number) =>
    offered &&
    members.some(
      (m) =>
        m.id === memberId &&
        m.status === 'active' &&
        m.entitlements.some((e) => e.category === category && e.enabled),
    )
  const unwanted = inventory.accounts.filter(
    (a) =>
      a.linkedMember != null &&
      !a.privileged &&
      a.ignoredAt == null &&
      a.goneSince == null &&
      !waits(a.linkedMember.id),
  )
  // Without an off switch it is Starr's own record, which does not age.
  const disabled = unwanted.filter((a) => (scrambles ? !a.lockedByStarr : a.enabled)).length
  const scanned = inventory.scannedAt ? Date.parse(inventory.scannedAt) : 0
  if (!scrambles && disabled < unwanted.length && Date.now() - scanned > SCAN_HOLDS_MS) {
    return [{ ...base, counts: null }]
  }
  return disabled === 0 ? [] : [{ ...base, counts: { disabled, narrowed: 0 } }]
}

/** Whether Starr changes accounts by itself once the admin goes on. */
export function changesAccountsNow(changes: ServerChange[]): boolean {
  return changes.some((c) => mayBeLive(c.now) && !c.released)
}

/** The categories once `category` is switched off. */
export function withoutCategory(
  categories: CategorySettings[],
  category: CategoryName,
): CategorySettings[] {
  return categories.map((c) => (c.category === category ? { ...c, enabled: false } : c))
}

/** The categories once a server is removed from "Open in". */
export function withoutRole(categories: CategorySettings[], roleId: number): CategorySettings[] {
  return categories.map((c) => ({ ...c, consumers: c.consumers.filter((r) => r.id !== roleId) }))
}

/** The categories once other libraries are chosen on a server. */
export function withLibraries(
  categories: CategorySettings[],
  roleId: number,
  libraries: MappedLibrary[],
): CategorySettings[] {
  return categories.map((c) => ({
    ...c,
    consumers: c.consumers.map((r) => (r.id === roleId ? { ...r, libraries } : r)),
  }))
}

export interface LinkEffect {
  serviceId: number
  name: string
  now: WritesNow
  kind: 'sees' | 'disabledNoCategory' | 'disabledNotActive' | 'waits' | 'unknown'
  libraries: MappedLibrary[]
  waitsFor: CategoryName[]
  scrambles: boolean
}

/** What happens to an existing account on a server once it belongs to `member`. */
export function linkEffect(
  world: AccountWorld,
  serviceId: number,
  member: Pick<Member, 'status' | 'entitlements'> | undefined,
): LinkEffect | null {
  const service = world.services?.find((s) => s.id === serviceId)
  const known = service ?? world.matrix?.services.find((s) => s.id === serviceId)
  if (!known || (world.services && !service)) return null
  const grant = grantOn(world.categories ?? [], member?.entitlements ?? [], serviceId)
  const kind =
    !member || !world.categories
      ? 'unknown'
      : member.status !== 'active'
        ? 'disabledNotActive'
        : grant.waitsFor.length > 0
          ? 'waits'
          : grant.libraries.length === 0
            ? 'disabledNoCategory'
            : 'sees'
  return {
    serviceId,
    name: known.name,
    now: service ? writesNow(service) : 'unknown',
    kind,
    ...grant,
    scrambles: scramblesOn(world, serviceId),
  }
}

/** Whether linking changes the account by itself within minutes, or may. */
export function linkChangesNow(effect: LinkEffect | null): boolean {
  return effect !== null && mayBeLive(effect.now) && effect.kind !== 'waits'
}

/** Whether linking disables the account with a random password, or may: its old one is gone. */
export function linkLosesPassword(effect: LinkEffect | null): boolean {
  return effect !== null && linkChangesNow(effect) && effect.scrambles && effect.kind !== 'sees'
}

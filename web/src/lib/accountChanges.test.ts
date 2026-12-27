import { describe, expect, it } from 'vitest'

import {
  type AccountWorld,
  accountChanges,
  changesAccountsNow,
  changesOnceUsed,
  linkChangesNow,
  linkEffect,
  withLibraries,
  withoutCategory,
  withoutRole,
  writesNow,
} from '@/lib/accountChanges'
import {
  ALEX,
  JELLYFIN,
  MATRIX,
  NAVIDROME,
  SAM,
  WATCHED,
  entitlements,
  foreign,
  jellyfin,
  linked,
  matrixOf,
  navidrome,
  undecided,
} from '@/test/accountWrites'

const world = (over: object = {}) =>
  ({
    services: [jellyfin(), navidrome()],
    categories: WATCHED,
    matrix: MATRIX,
    members: [ALEX, SAM],
    ...over,
  }) as unknown as AccountWorld

const categories = () => world().categories ?? []

describe('what account writes do on a server now', () => {
  it('is live only while they are on and the server is new enough', () => {
    const now = (service: object) => writesNow(service as Parameters<typeof writesNow>[0])
    expect(now(jellyfin())).toBe('live')
    expect(now(jellyfin('paused'))).toBe('paused')
    expect(now(jellyfin('planOnly'))).toBe('planOnly')
    expect(now(jellyfin('live', 'version_unsupported'))).toBe('tooOld')
    expect(now(jellyfin('planOnly', 'version_unsupported'))).toBe('planOnly')
    // Not reachable right now: the change follows once it is.
    expect(now(jellyfin('live', 'transient'))).toBe('live')
  })
})

describe('what a change of categories does to accounts', () => {
  it('counts who loses libraries and who is disabled when a category goes', () => {
    const [change, ...rest] = accountChanges(world(), withoutCategory(categories(), 'movies'))
    expect(rest).toEqual([])
    // Alex keeps series there, Sam has nothing left.
    expect(change).toMatchObject({
      serviceId: JELLYFIN,
      now: 'live',
      counts: { disabled: 1, narrowed: 1 },
      scrambles: false,
      released: false,
    })
  })

  it('knows a server without an off switch', () => {
    expect(accountChanges(world(), withoutCategory(categories(), 'music'))).toMatchObject([
      { serviceId: NAVIDROME, counts: { disabled: 1, narrowed: 0 }, scrambles: true },
    ])
  })

  it('says nothing where no account changes', () => {
    // Nobody watches podcasts in a server; only Alex has series, without an account.
    expect(accountChanges(world(), withoutCategory(categories(), 'podcasts'))).toEqual([])
    const matrix = matrixOf([ALEX, [undecided(JELLYFIN), undecided(NAVIDROME)]])
    expect(accountChanges(world({ matrix }), withoutCategory(categories(), 'series'))).toEqual([])
  })

  it('leaves out accounts Starr keeps its hands off, and members who are not active', () => {
    for (const state of ['ignored', 'privileged', 'missing']) {
      const matrix = matrixOf([SAM, [linked(JELLYFIN, 'sam', { state })]])
      expect(accountChanges(world({ matrix }), withoutCategory(categories(), 'movies'))).toEqual([])
    }
    const suspended = matrixOf([{ ...SAM, status: 'suspended' }, [linked(JELLYFIN, 'sam')]])
    expect(
      accountChanges(world({ matrix: suspended }), withoutCategory(categories(), 'movies')),
    ).toEqual([])
    // Already locked with a random password: nothing left to disable.
    const locked = matrixOf([
      ALEX,
      [undecided(JELLYFIN), linked(NAVIDROME, 'alex', { lockedByStarr: true })],
    ])
    expect(
      accountChanges(world({ matrix: locked }), withoutCategory(categories(), 'music')),
    ).toEqual([])
  })

  it('leaves accounts as they are on a server no category uses any more', () => {
    expect(accountChanges(world(), withoutRole(categories(), 13))).toMatchObject([
      { serviceId: NAVIDROME, released: true, counts: { disabled: 0, narrowed: 0 } },
    ])
    // Series still uses Jellyfin.
    expect(accountChanges(world(), withoutRole(categories(), 11))).toMatchObject([
      { serviceId: JELLYFIN, released: false, counts: { disabled: 1, narrowed: 1 } },
    ])
  })

  it('counts accounts when a library goes, not when one is added or none is left', () => {
    const chosen = (...ids: string[]) =>
      accountChanges(
        world(),
        withLibraries(
          categories(),
          11,
          ids.map((id) => ({ id })),
        ),
      )
    expect(chosen('lib-Films')).toMatchObject([{ counts: { disabled: 0, narrowed: 2 } }])
    expect(chosen('lib-Films', 'lib-Kids', 'lib-New')).toEqual([])
    // Without a chosen library Starr waits and changes no account.
    expect(chosen()).toEqual([])
  })

  it('starts to act on accounts that waited for a category without libraries', () => {
    const waiting = withLibraries(categories(), 13, [])
    expect(
      accountChanges(world({ categories: waiting }), withoutCategory(waiting, 'music')),
    ).toMatchObject([{ serviceId: NAVIDROME, counts: { disabled: 1, narrowed: 0 } }])
  })

  it('compares one member before and after a change of entitlements', () => {
    const after = (id: number, ...on: string[]) =>
      accountChanges(world(), categories(), (m) =>
        m.id === id ? entitlements(...on) : m.entitlements,
      )
    expect(after(ALEX.id, 'movies', 'music')).toMatchObject([
      { serviceId: JELLYFIN, counts: { disabled: 0, narrowed: 1 } },
    ])
    expect(after(ALEX.id)).toMatchObject([
      { serviceId: JELLYFIN, counts: { disabled: 1, narrowed: 0 } },
      { serviceId: NAVIDROME, counts: { disabled: 1, narrowed: 0 }, scrambles: true },
    ])
    expect(after(SAM.id, 'movies', 'series', 'podcasts')).toEqual([])
  })

  it('names the servers without numbers while the accounts are not known', () => {
    for (const missing of [{ matrix: undefined }, { members: undefined }]) {
      expect(accountChanges(world(missing), withoutCategory(categories(), 'music'))).toMatchObject([
        { serviceId: NAVIDROME, counts: null, scrambles: true },
      ])
    }
    expect(
      accountChanges(world({ matrix: undefined }), withoutCategory(categories(), 'podcasts')),
    ).toEqual([])
  })

  it('warns without knowing the services or categories, but only if something goes', () => {
    const music = withoutCategory(categories(), 'music')
    const noServices = world({ services: undefined })
    expect(accountChanges(noServices, music)).toMatchObject([{ serviceId: null, now: 'unknown' }])
    expect(changesAccountsNow(accountChanges(noServices, music))).toBe(true)
    expect(accountChanges(noServices, withoutRole(categories(), 11))).toHaveLength(1)
    expect(
      accountChanges(noServices, withLibraries(categories(), 11, [{ id: 'lib-Films' }])),
    ).toHaveLength(1)
    // Nothing goes: podcasts have no server, a library is added, or none is left (Starr waits).
    for (const after of [
      categories(),
      withoutCategory(categories(), 'podcasts'),
      withLibraries(categories(), 12, [{ id: 'lib-Shows' }, { id: 'lib-New' }]),
      withLibraries(categories(), 12, []),
    ]) {
      expect(accountChanges(noServices, after)).toEqual([])
    }
    const one = (over: object, ...on: string[]) =>
      accountChanges(
        world({ members: [ALEX], ...over }),
        'categories' in over ? undefined : categories(),
        () => entitlements(...on),
      )
    expect(one({ services: undefined }, 'movies', 'series')).toHaveLength(1)
    expect(one({ categories: undefined }, 'movies', 'series')).toMatchObject([
      { serviceId: JELLYFIN, now: 'live', counts: null },
      { serviceId: NAVIDROME, now: 'live', counts: null, scrambles: true },
    ])
    for (const over of [{ services: undefined }, { categories: undefined }]) {
      expect(one(over, 'movies', 'series', 'music', 'podcasts')).toEqual([])
    }
  })

  it('changes accounts now only on a live server', () => {
    const off = (service: object) =>
      accountChanges(
        world({ services: [jellyfin(), service] }),
        withoutCategory(categories(), 'music'),
      )
    expect(changesAccountsNow(off(navidrome()))).toBe(true)
    expect(changesAccountsNow(off(navidrome('paused')))).toBe(false)
    expect(changesAccountsNow(off(navidrome('planOnly')))).toBe(false)
    expect(changesAccountsNow(off(navidrome('live', 'version_unsupported')))).toBe(false)
    expect(changesAccountsNow(accountChanges(world(), withoutRole(categories(), 13)))).toBe(false)
    expect(changesAccountsNow([])).toBe(false)
  })
})

describe('what happens on a server no category uses once one opens in it', () => {
  // Music was taken off Navidrome: its accounts are left alone.
  const unused = withoutRole(categories(), 13)
  type Args = Parameters<typeof changesOnceUsed>
  const minutesAgo = (n: number) => new Date(Date.now() - n * 60_000).toISOString()
  const added = (
    accounts: object[] | undefined,
    over: object = {},
    server: object = navidrome(),
    scannedAt = minutesAgo(10),
  ) =>
    changesOnceUsed(
      world({ categories: unused, ...over }),
      server as Args[1],
      'music',
      (accounts && { accounts, scannedAt }) as Args[3],
    )

  it('counts the accounts whose members do not have the category', () => {
    // Alex has music: that account waits for libraries.
    expect(added([foreign(ALEX), foreign(SAM)])).toMatchObject([
      {
        serviceId: NAVIDROME,
        now: 'live',
        counts: { disabled: 1, narrowed: 0 },
        scrambles: true,
        resumes: true,
      },
    ])
    expect(added([foreign(ALEX)])).toEqual([])
  })

  it('counts everybody while the category is switched off, and who is not active', () => {
    const off = withoutCategory(unused, 'music')
    expect(added([foreign(ALEX), foreign(SAM)], { categories: off })).toMatchObject([
      { counts: { disabled: 2 } },
    ])
    const members = [{ ...ALEX, status: 'suspended' }, SAM]
    expect(added([foreign(ALEX)], { members })).toMatchObject([{ counts: { disabled: 1 } }])
  })

  it('leaves out accounts that are off already, unlinked, or that Starr does not touch', () => {
    const off = { enabled: false }
    expect(added([foreign(SAM, { lockedByStarr: true })])).toEqual([])
    // Navidrome reports every account as enabled; elsewhere the switch counts.
    expect(added([foreign(SAM, off)])).toHaveLength(1)
    const noJellyfin = { categories: withoutRole(withoutRole(categories(), 11), 12) }
    expect(added([foreign(SAM)], noJellyfin, jellyfin())).toHaveLength(1)
    expect(added([foreign(SAM, off)], noJellyfin, jellyfin())).toEqual([])
    for (const more of [
      { linkedMember: null },
      { privileged: true },
      { ignoredAt: '2026-11-01T12:00:00Z' },
      { goneSince: '2026-11-01T12:00:00Z' },
    ]) {
      expect(added([foreign(SAM, more)])).toEqual([])
    }
  })

  it('gives no numbers when an account that was off may be on again since the last scan', () => {
    const noJellyfin = { categories: withoutRole(withoutRole(categories(), 11), 12) }
    const off = [foreign(SAM, { enabled: false })]
    expect(added(off, noJellyfin, jellyfin(), minutesAgo(90))).toMatchObject([{ counts: null }])
    // What Starr locked itself it knows for good.
    const locked = [foreign(SAM, { lockedByStarr: true })]
    expect(added(locked, {}, navidrome(), minutesAgo(90))).toEqual([])
  })

  it('says nothing where a category uses the server already, or it has no accounts', () => {
    expect(added([foreign(SAM)], { categories: categories() })).toEqual([])
    expect(added([foreign(SAM)], {}, { ...navidrome(), writes: { kind: 'none' } })).toEqual([])
  })

  it('gives no numbers while the accounts are not known', () => {
    expect(added(undefined)).toMatchObject([{ counts: null, resumes: true }])
    expect(added([foreign(SAM)], { members: undefined })).toMatchObject([{ counts: null }])
  })

  it('gives no numbers for the first libraries while the matrix does not know the server', () => {
    const waiting = withLibraries(categories(), 13, [])
    const matrix = { ...MATRIX, services: MATRIX.services.filter((s) => s.id !== NAVIDROME) }
    expect(
      accountChanges(
        world({ categories: waiting, matrix }),
        withLibraries(waiting, 13, [{ id: 'lib-Songs' }]),
      ),
    ).toMatchObject([{ serviceId: NAVIDROME, counts: null }])
  })
})

describe('what linking does to an account', () => {
  const effect = (serviceId: number, member: object | undefined, over: object = {}) =>
    linkEffect(world(over), serviceId, member as Parameters<typeof linkEffect>[2])

  it('gives exactly the libraries of the categories', () => {
    expect(effect(JELLYFIN, ALEX)).toMatchObject({
      now: 'live',
      kind: 'sees',
      libraries: [{ name: 'Films' }, { name: 'Kids' }, { name: 'Shows' }],
    })
  })

  it('disables the account of a member without a category there or not active', () => {
    expect(effect(NAVIDROME, SAM)).toMatchObject({ kind: 'disabledNoCategory', scrambles: true })
    expect(effect(JELLYFIN, { ...ALEX, status: 'suspended' })).toMatchObject({
      kind: 'disabledNotActive',
      scrambles: false,
    })
  })

  it('waits while a category has no libraries, and says when it does not know the member', () => {
    const waiting = withLibraries(categories(), 12, [])
    expect(effect(JELLYFIN, ALEX, { categories: waiting })).toMatchObject({
      kind: 'waits',
      waitsFor: ['series'],
    })
    expect(effect(JELLYFIN, undefined)).toMatchObject({ kind: 'unknown' })
  })

  it('never says “no category” while it does not know the categories or the server', () => {
    expect(effect(JELLYFIN, ALEX, { categories: undefined })).toMatchObject({ kind: 'unknown' })
    const unchecked = effect(NAVIDROME, SAM, { services: undefined })
    expect(unchecked).toMatchObject({ name: 'Navidrome', now: 'unknown', scrambles: true })
    expect(linkChangesNow(unchecked)).toBe(true)
  })

  it('is nothing for a server Starr does not know', () => {
    expect(effect(99, ALEX)).toBeNull()
  })
})

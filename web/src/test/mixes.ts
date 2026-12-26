/** Answers of `/api/v1/me/mixes` for tests, with placeholder names. */

const zone = () => {
  const name = Intl.DateTimeFormat().resolvedOptions().timeZone
  return name && name !== 'Etc/Unknown' ? name : 'UTC'
}

const FAMILIES = [
  ['onRepeat', null],
  ['backThen', null],
  ['yourDay', null],
  ...[1, 2, 3, 4, 5].map((slot) => ['yourMixes', slot] as const),
  ['neverHeard', null],
  ['aroundArtist', null],
  ['windDown', null],
  ['party', null],
  ['sport', null],
] as const

export const aMix = (family: string, overrides: object = {}) => ({
  family,
  slot: null as number | null,
  enabled: true,
  state: 'waiting',
  about: null,
  title: null,
  builtAt: null,
  renewedAt: null,
  tracks: null,
  shortage: null,
  coverVersion: null,
  delayed: false,
  kept: null as object | null,
  ...overrides,
})

/** Mixes that are on: those given, the others on their way. */
export const mixesOn = (changed: ReturnType<typeof aMix>[] = [], overrides: object = {}) => ({
  availability: 'available',
  on: true,
  since: '2026-12-01T08:00:00Z' as string | null,
  timeZone: zone() as string | null,
  mixes: FAMILIES.map(
    ([family, slot]) =>
      changed.find((one) => one.family === family && one.slot === slot) ?? aMix(family, { slot }),
  ),
  ...overrides,
})

export const MIXES_OFF = {
  ...mixesOn(),
  on: false,
  since: null,
  timeZone: null,
  mixes: FAMILIES.map(([family, slot]) => aMix(family, { slot, state: 'off' })),
}

/** "Around an artist", in the app since this moment. */
export const aroundNova = (overrides: object = {}) =>
  aMix('aroundArtist', {
    state: 'inApp',
    title: 'Around Nova',
    about: { kind: 'aroundArtist', artist: 'Nova', plays: 186, beside: 12 },
    builtAt: new Date().toISOString(),
    renewedAt: new Date(Date.now() + 3 * 86_400_000).toISOString(),
    tracks: 40,
    coverVersion: '9-en',
    ...overrides,
  })

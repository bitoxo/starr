import type { TFunction } from 'i18next'

import type { ReleaseType } from '@/api/discover'

/** Release types in the order a sentence names them. */
const ORDER: readonly ReleaseType[] = ['album', 'ep', 'single', 'broadcast', 'other']

/**
 * What following an artist brings, from the release types the admin offers for music: "New albums
 * and EPs", "New albums, EPs and singles", "Every new release" when every type counts; `null`
 * without any (music not browsable). Before following (`lookback`) it adds that a new follow also
 * asks for the last 30 days: "New albums and EPs, including the last 30 days".
 */
export function followBrings(
  types: readonly ReleaseType[],
  t: TFunction<'member'>,
  lookback = false,
): string | null {
  const offered = ORDER.filter((type) => types.includes(type))
  if (offered.length === 0) return null
  let brings: string
  if (offered.length === ORDER.length) brings = t('follows.brings.every')
  else {
    const names = offered.map((type) => t(`follows.brings.types.${type}`))
    const last = names.pop() ?? ''
    const list =
      names.length === 0 ? last : t('follows.brings.and', { rest: names.join(', '), last })
    brings = t('follows.brings.line', { types: list })
  }
  return lookback ? t('follows.brings.lookback', { brings }) : brings
}

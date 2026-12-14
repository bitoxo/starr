import type { TFunction } from 'i18next'

import type { ReleaseType } from '@/api/discover'

/** Release types in the order a sentence names them. */
const ORDER: readonly ReleaseType[] = ['album', 'ep', 'single', 'broadcast', 'other']

/**
 * What following an artist brings, from the release types the admin offers for music: "New albums
 * and EPs, including the last 30 days" (a new follow also asks for those), "Every new
 * release, …" when every type counts; `null`
 * without any (music not browsable).
 */
export function followBrings(types: readonly ReleaseType[], t: TFunction<'member'>): string | null {
  const offered = ORDER.filter((type) => types.includes(type))
  if (offered.length === 0) return null
  if (offered.length === ORDER.length) return t('follows.brings.every')
  const names = offered.map((type) => t(`follows.brings.types.${type}`))
  const last = names.pop() ?? ''
  const list = names.length === 0 ? last : t('follows.brings.and', { rest: names.join(', '), last })
  return t('follows.brings.line', { types: list })
}

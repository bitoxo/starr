import type { MixFamily, MyMix } from '@/api/mixes'

/** The kinds in the order the page lists them: those of today first. */
export const DAILY: MixFamily[] = ['yourDay', 'yourMixes']
export const WEEKLY: MixFamily[] = [
  'onRepeat',
  'aroundArtist',
  'neverHeard',
  'backThen',
  'windDown',
  'party',
  'sport',
]

/** The ones for an occasion, picked by how songs sound. */
export type OccasionFamily = Extract<MixFamily, 'windDown' | 'party' | 'sport'>
export const isOccasion = (family: MixFamily): family is OccasionFamily =>
  family === 'windDown' || family === 'party' || family === 'sport'

/** Where a mix has its page. */
export const mixPath = ({ family, slot }: Pick<MyMix, 'family' | 'slot'>) =>
  `/for-you/mixes/${family}${slot ? `/${slot}` : ''}`

/**
 * What the page shows of a kind: its mixes that are or were a playlist, or else at most one that
 * stands for all of them. That a kind with several has fewer than it could is not worth a word.
 */
export function shownOf(mixes: MyMix[], family: MixFamily): MyMix[] {
  const own = mixes.filter((mix) => mix.family === family && mix.state !== 'off')
  const listed = own.filter(({ state, builtAt }) =>
    state === 'waiting' ? builtAt != null : state !== 'tooLittle',
  )
  if (listed.length > 0) return listed
  const rest = own.find(({ state }) => state === 'waiting') ?? own[0]
  // It speaks for the kind, not for its slot.
  return rest ? [{ ...rest, slot: null }] : []
}

/** Calendar days from an instant to now, on the browser's clock. */
export function daysAgo(iso: string, now: Date = new Date()): number {
  const day = (date: Date) => Date.UTC(date.getFullYear(), date.getMonth(), date.getDate())
  return Math.round((day(now) - day(new Date(iso))) / 86_400_000)
}

/** Which third of its month an instant is in: "late November" says more than the day. */
export function thirdOfMonth(iso: string): 'early' | 'middle' | 'late' {
  const day = new Date(iso).getDate()
  return day <= 10 ? 'early' : day <= 20 ? 'middle' : 'late'
}

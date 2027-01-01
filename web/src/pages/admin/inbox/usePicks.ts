import { useState } from 'react'

import type { AttentionItem } from '@/api/attention'
import { askedKey, type Line, lineOf, type Changed, requestKey } from '@/lib/inbox'

const keyOf = (item: AttentionItem, looks: boolean) =>
  item.albumQuestion ? askedKey(item.albumQuestion, looks) : requestKey(item)

/**
 * What the admin may say yes to all at once: what was there when they came, as it was then. What
 * comes in while they read waits for a tick of its own. Nothing is forgotten while the page is
 * open, so after an undo everything is as it was.
 */
export function usePicks(items: AttentionItem[] | undefined, looks: boolean) {
  const [known, setKnown] = useState<ReadonlySet<string> | null>(null)
  const [picks, setPicks] = useState<Readonly<Record<string, Changed>>>({})
  if (!known && items) setKnown(new Set(items.map((item) => keyOf(item, looks))))
  const seen = known ?? new Set<string>()
  return {
    isFresh: (item: AttentionItem) => known !== null && !seen.has(keyOf(item, looks)),
    line: (item: AttentionItem): Line | null => lineOf(item, looks, seen, picks),
    pick: (key: string, change: Changed) =>
      setPicks((all) => ({ ...all, [key]: { ...all[key], ...change } })),
    pickAll: (keys: string[], on: boolean) =>
      setPicks((all) => ({
        ...all,
        ...Object.fromEntries(keys.map((key) => [key, { ...all[key], on }])),
      })),
  }
}

export type Picks = ReturnType<typeof usePicks>

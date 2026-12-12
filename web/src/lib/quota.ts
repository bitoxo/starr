import type { Quota, QuotaMode } from '@/api/members'
import type { AdminRequestItem, OverQuota } from '@/api/requests'

/** Windows offered as presets; any other number of days is "custom". */
export const PRESETS = [7, 30] as const

/** A quota being edited: the inputs as typed, so a half-typed number is not lost. */
export interface QuotaDraft {
  mode: QuotaMode
  limit: string
  days: string
  /** The days input is shown instead of a preset. */
  custom: boolean
}

/** The draft for a stored setting; a new quota starts at 5 per 7 days. */
export function quotaDraft(mode: QuotaMode, quota: Quota | null | undefined): QuotaDraft {
  const days = quota?.days ?? 7
  return {
    mode,
    limit: String(quota?.limit ?? 5),
    days: String(days),
    custom: !PRESETS.some((p) => p === days),
  }
}

export const within = (text: string, max: number) => {
  const n = Number(text)
  return text.trim() !== '' && Number.isInteger(n) && n >= 1 && n <= max
}

/** What to save, or null while the numbers are out of range (1–999 per 1–365 days). */
export function draftSetting(draft: QuotaDraft): { mode: QuotaMode; quota: Quota | null } | null {
  if (draft.mode !== 'limited') return { mode: draft.mode, quota: null }
  if (!within(draft.limit, 999) || !within(draft.days, 365)) return null
  return { mode: 'limited', quota: { limit: Number(draft.limit), days: Number(draft.days) } }
}

/** Whether the draft saves the same setting as `mode`/`quota`. */
export function sameSetting(draft: QuotaDraft, mode: QuotaMode, quota: Quota | null | undefined) {
  const setting = draftSetting(draft)
  return (
    setting !== null &&
    setting.mode === mode &&
    setting.quota?.limit === quota?.limit &&
    setting.quota?.days === quota?.days
  )
}

/**
 * Why a request waits, when the member's quota alone held it: the marker of its waiting items, the
 * least used one ("5 of 5" rather than "6 of 5" for the second season of the same request). Null
 * once decided, or when any waiting item waits for another reason (the detail tells them apart).
 */
export function overQuotaOf(
  items: readonly Pick<AdminRequestItem, 'decision' | 'overQuota'>[],
): OverQuota | null {
  let first: OverQuota | null = null
  for (const item of items) {
    if (item.decision !== 'pending_approval') continue
    const marker = item.overQuota
    if (!marker) return null
    if (!first || marker.used < first.used) first = marker
  }
  return first
}

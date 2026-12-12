import type { Quota, QuotaMode } from '@/api/members'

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

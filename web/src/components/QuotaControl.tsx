import { useId } from 'react'
import { useTranslation } from 'react-i18next'

import type { QuotaMode } from '@/api/members'
import { SelectField } from '@/components/MultiSelect'
import { Input } from '@/components/ui/input'
import { PRESETS, type QuotaDraft, draftSetting, within } from '@/lib/quota'

/**
 * A request quota: unlimited or N requests per 7 days, 30 days or a custom number of days. With
 * `inheritLabel` it also offers the category's default (a member's own setting).
 */
export function QuotaControl({
  value,
  onChange,
  label,
  inheritLabel,
  disabled,
}: {
  value: QuotaDraft
  onChange: (next: QuotaDraft) => void
  /** What the control sets, for the mode select and screen readers. */
  label: string
  inheritLabel?: string
  disabled?: boolean
}) {
  const { t } = useTranslation('admin')
  const errorId = useId()
  const invalid = draftSetting(value) === null
  const period = value.custom ? 'custom' : value.days

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <div className="w-full sm:w-64">
          <SelectField
            label={label}
            hideLabel
            value={value.mode}
            disabled={disabled}
            onChange={(mode) => onChange({ ...value, mode: mode as QuotaMode })}
          >
            {inheritLabel && <option value="inherit">{inheritLabel}</option>}
            <option value="unlimited">{t('quota.unlimited')}</option>
            <option value="limited">{t('quota.limited')}</option>
          </SelectField>
        </div>
        {value.mode === 'limited' && (
          <>
            <Input
              type="number"
              inputMode="numeric"
              min={1}
              max={999}
              step={1}
              value={value.limit}
              disabled={disabled}
              aria-label={t('quota.limitLabel', { what: label })}
              aria-invalid={!within(value.limit, 999) || undefined}
              aria-describedby={invalid ? errorId : undefined}
              onChange={(e) => onChange({ ...value, limit: e.target.value })}
              className="type-data w-20"
            />
            <div className="min-w-36">
              <SelectField
                label={t('quota.periodLabel', { what: label })}
                hideLabel
                value={String(period)}
                disabled={disabled}
                onChange={(next) =>
                  onChange(
                    next === 'custom'
                      ? { ...value, custom: true }
                      : { ...value, custom: false, days: next },
                  )
                }
              >
                {PRESETS.map((days) => (
                  <option key={days} value={String(days)}>
                    {t('quota.perDays', { count: days })}
                  </option>
                ))}
                <option value="custom">{t('quota.custom')}</option>
              </SelectField>
            </div>
            {value.custom && (
              <span className="flex items-center gap-2 text-sm text-text-2">
                <Input
                  type="number"
                  inputMode="numeric"
                  min={1}
                  max={365}
                  step={1}
                  value={value.days}
                  disabled={disabled}
                  aria-label={t('quota.daysLabel', { what: label })}
                  aria-invalid={!within(value.days, 365) || undefined}
                  aria-describedby={invalid ? errorId : undefined}
                  onChange={(e) => onChange({ ...value, days: e.target.value })}
                  className="type-data w-20"
                />
                <span aria-hidden>{t('quota.days')}</span>
              </span>
            )}
          </>
        )}
      </div>
      {invalid && (
        <p id={errorId} role="alert" className="text-sm text-bad">
          {t('quota.range')}
        </p>
      )}
    </div>
  )
}

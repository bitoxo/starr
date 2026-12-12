import { useId } from 'react'
import { useTranslation } from 'react-i18next'

import { type MatrixService, useAccountMatrix, useAccounts } from '@/api/accounts'
import { NativeSelect } from '@/components/ui/native-select'

/** Chosen accounts: service id → remote id. */
export type PresetChoice = Record<number, string>

/**
 * The friend's existing accounts an invitation names: one optional pick per media server. Accepting
 * links them, password deferred.
 */
export function PresetAccountsPicker({
  value,
  onChange,
}: {
  value: PresetChoice
  onChange: (next: PresetChoice) => void
}) {
  const { t } = useTranslation('admin')
  const matrix = useAccountMatrix()
  const services = matrix.data?.services ?? []
  if (services.length === 0) return null
  return (
    <fieldset className="flex flex-col gap-3">
      <legend className="mb-1.5 text-sm font-medium text-text-2">
        {t('invitations.dialog.accounts')}
      </legend>
      <p className="-mt-1 text-sm text-text-3">{t('invitations.dialog.accountsHint')}</p>
      {services.map((s) => (
        <ServicePick
          key={s.id}
          service={s}
          value={value[s.id] ?? ''}
          onChange={(remoteId) => {
            const next = { ...value }
            if (remoteId) next[s.id] = remoteId
            else delete next[s.id]
            onChange(next)
          }}
        />
      ))}
    </fieldset>
  )
}

function ServicePick({
  service,
  value,
  onChange,
}: {
  service: MatrixService
  value: string
  onChange: (remoteId: string) => void
}) {
  const { t } = useTranslation('admin')
  const id = useId()
  const accounts = useAccounts(service.id)
  const linkable = (accounts.data?.accounts ?? []).filter(
    (a) => !a.privileged && a.ignoredAt == null && a.goneSince == null && a.linkedMember == null,
  )
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={id} className="text-sm text-text">
        {service.name}
      </label>
      <NativeSelect id={id} value={value} onChange={(e) => onChange(e.target.value)}>
        <option value="">{t('invitations.dialog.accountNone')}</option>
        {linkable.map((a) => (
          <option key={a.remoteId} value={a.remoteId}>
            {a.username}
          </option>
        ))}
      </NativeSelect>
    </div>
  )
}

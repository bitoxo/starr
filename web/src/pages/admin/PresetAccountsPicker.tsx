import { useId } from 'react'
import { useTranslation } from 'react-i18next'

import { type MatrixService, useAccounts } from '@/api/accounts'
import type { Entitlement } from '@/api/members'
import { NativeSelect } from '@/components/ui/native-select'
import { type LinkEffect, linkEffect } from '@/lib/accountChanges'

import { LinkEffects, useAccountServers } from './AccountChanges'

/** Chosen accounts: service id → remote id. */
export type PresetChoice = Record<number, string>

/**
 * The friend's existing accounts an invitation names: one optional pick per media server. Accepting
 * links them, password deferred; under a pick stands what that does to the account.
 */
export function PresetAccountsPicker({
  value,
  onChange,
  entitlements,
}: {
  value: PresetChoice
  onChange: (next: PresetChoice) => void
  /** What the invitation grants: it decides which libraries the account keeps. */
  entitlements: Entitlement[]
}) {
  const { t } = useTranslation('admin')
  const servers = useAccountServers()
  const services = servers.matrix?.services ?? []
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
          effect={linkEffect({ ...servers, members: undefined }, s.id, {
            status: 'active',
            entitlements,
          })}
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
  effect,
  onChange,
}: {
  service: MatrixService
  value: string
  effect: LinkEffect | null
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
      {value && effect && <LinkEffects effects={[effect]} invited />}
    </div>
  )
}

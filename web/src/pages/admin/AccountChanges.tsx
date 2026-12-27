import { TriangleAlertIcon } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { useAccountMatrix, useAccounts } from '@/api/accounts'
import { type CategoryName, type CategorySettings, useCategories } from '@/api/categories'
import { useMembers } from '@/api/members'
import { type Service, useServices } from '@/api/services'
import {
  type AccountWorld,
  CHANGES_WITHOUT_ASKING,
  type LinkEffect,
  type ServerChange,
  accountChanges,
  changesAccountsNow,
  changesOnceUsed,
  linkChangesNow,
  linkEffect,
  linkLosesPassword,
} from '@/lib/accountChanges'
import { cn } from '@/lib/utils'

import { AdminDocsLink } from './AdminDocsLink'

/** Servers, categories and accounts, as far as they are loaded; the caller knows the member. */
export function useAccountServers(): Omit<AccountWorld, 'members'> {
  const services = useServices().data
  const categories = useCategories().data
  const matrix = useAccountMatrix().data
  return { services, categories, matrix }
}

/** The same with every member. */
export function useAccountWorld(): AccountWorld {
  return { ...useAccountServers(), members: useMembers({}).data }
}

const LIST = 'flex list-disc flex-col gap-2 pl-5 text-text-2 marker:text-text-3'

/**
 * Said before an admin's change reaches accounts on media servers: per server, how many are disabled
 * or lose libraries (or, for one member, what happens to theirs), that nothing happens now where
 * account writes are off, and how to look at the plan first. Renders nothing without a change.
 */
export function AccountChanges({
  changes,
  member,
  chosen = false,
  className,
}: {
  changes: ServerChange[]
  /** The changes are about this one member's accounts. */
  member?: string
  /** Libraries were chosen anew, no category goes. */
  chosen?: boolean
  className?: string
}) {
  const { t } = useTranslation('admin')
  if (changes.length === 0) return null
  return (
    <section
      aria-label={t('accountChanges.title')}
      className={cn('flex flex-col gap-2 text-sm', className)}
    >
      <h3 className="flex items-center gap-2 font-semibold text-text">
        {changesAccountsNow(changes) && (
          <TriangleAlertIcon aria-hidden className="size-4 shrink-0 text-warn" />
        )}
        {t('accountChanges.title')}
      </h3>
      <ul className={LIST}>
        {changes.flatMap((change) =>
          lines(change).map((line) => <li key={`${change.serviceId}-${line}`}>{line}</li>),
        )}
      </ul>
      {changesAccountsNow(changes) && (changes.some((c) => c.resumes) ? <NoPlanYet /> : <WayOut />)}
    </section>
  )

  function lines(change: ServerChange): string[] {
    const { name: service, now, counts, scrambles, released, resumes } = change
    if (released) return [t('accountChanges.released', { service })]
    if (now === 'unknown') return [t('accountChanges.unchecked')]
    if (now !== 'live') return [t(`accountChanges.notNow.${now}`, { service })]
    const out: string[] = []
    if (!counts) out.push(t('accountChanges.unknown', { service }))
    if (counts?.disabled) {
      out.push(
        member
          ? t('accountChanges.disabledMember', { service, name: member })
          : t(resumes ? 'accountChanges.disabledAgain' : 'accountChanges.disabled', {
              service,
              count: counts.disabled,
            }),
      )
    }
    if (counts?.narrowed) {
      out.push(
        member
          ? t('accountChanges.narrowedMember', { service, name: member })
          : t(chosen ? 'accountChanges.chosen' : 'accountChanges.narrowed', {
              service,
              count: counts.narrowed,
            }),
      )
    }
    if (scrambles && (!counts || counts.disabled > 0)) {
      out.push(
        `${t('accountChanges.scramble', { service })} ${t(resumes ? 'accountChanges.scrambleBackAgain' : 'accountChanges.scrambleBack')}`,
      )
    }
    if (counts && counts.disabled + counts.narrowed > CHANGES_WITHOUT_ASKING) {
      out.push(t('accountChanges.held', { service, count: CHANGES_WITHOUT_ASKING }))
    }
    return out
  }
}

function WayOut() {
  const { t } = useTranslation('admin')
  return (
    <div className="flex flex-col gap-1">
      <p className="text-text-3">{t('accountChanges.wayOut')}</p>
      <AdminDocsLink topic="lookFirst" />
    </div>
  )
}

/** Instead of `WayOut` on a server no category uses: it has no plan to read and no “Pause writes”. */
function NoPlanYet() {
  const { t } = useTranslation('admin')
  return (
    <div className="flex flex-col gap-1">
      <p className="text-text-3">{t('accountChanges.noPlanYet')}</p>
      <AdminDocsLink topic="planWaits" />
    </div>
  )
}

/** `AccountChanges` for a dialog about categories: what they are once the admin goes on. */
export function CategoryAccountChanges({
  after,
  chosen,
  className,
}: {
  after: (categories: CategorySettings[]) => CategorySettings[]
  chosen?: boolean
  className?: string
}) {
  const world = useAccountWorld()
  return (
    <AccountChanges
      changes={accountChanges(world, world.categories && after(world.categories))}
      chosen={chosen}
      className={className}
    />
  )
}

/** `AccountChanges` before `service` is added to “Open in” of `category`. */
export function AddedServerChanges({
  service,
  category,
}: {
  service: Service
  category: CategoryName
}) {
  const servers = useAccountServers()
  const members = useMembers({})
  const accounts = useAccounts(service.writes.kind === 'accounts' ? service.id : null)
  // Nothing is said before it is known; what cannot be read is said without numbers.
  if (accounts.isPending || members.isPending) return null
  const world = { ...servers, members: members.data }
  return (
    <AccountChanges
      changes={changesOnceUsed(world, service, category, accounts.data)}
      className="mt-3"
    />
  )
}

/** What linking an existing account does to it on its server, now or not. */
export function LinkEffects({
  effects,
  member,
  invited = false,
}: {
  effects: LinkEffect[]
  /** Absent for somebody invited. */
  member?: string
  invited?: boolean
}) {
  const { t } = useTranslation(['admin', 'common'])
  if (effects.length === 0) return null
  const now = effects.some(linkChangesNow)
  const line = (effect: LinkEffect) => {
    const service = effect.name
    if (effect.now === 'unknown') return t('accountChanges.link.unchecked', { service })
    if (effect.now !== 'live') return t(`accountChanges.notNow.${effect.now}`, { service })
    switch (effect.kind) {
      case 'sees': {
        const libraries = effect.libraries
          .map((l) => l.name ?? t('categories.libraries.gone'))
          .join(', ')
        return t(invited ? 'accountChanges.link.seesInvited' : 'accountChanges.link.sees', {
          service,
          libraries,
        })
      }
      case 'disabledNoCategory':
        return invited
          ? t('accountChanges.link.disabledInvited', { service })
          : t('accountChanges.link.disabledNoCategory', { service, member })
      case 'disabledNotActive':
        return t('accountChanges.link.disabledNotActive', { service, member })
      case 'waits':
        return t('accountChanges.link.waits', {
          service,
          categories: effect.waitsFor.map((c) => t(`common:categories.${c}`)).join(', '),
        })
      case 'unknown':
        return t('accountChanges.link.unknown', { service })
    }
  }
  return (
    <div
      // An invitation's note comes with the pick: say it.
      role={invited ? 'status' : 'note'}
      className={cn(
        'flex items-start gap-2.5 text-sm text-text-2',
        now && 'rounded-card border border-line bg-night-1 px-3 py-2.5',
      )}
    >
      {now && <TriangleAlertIcon aria-hidden className="mt-0.5 size-4 shrink-0 text-warn" />}
      <div className="flex min-w-0 flex-col gap-2">
        {effects.map((effect) => (
          <div key={effect.serviceId} className="flex flex-col gap-2">
            <p>{line(effect)}</p>
            {effect.now === 'live' && effect.kind === 'sees' && !effect.scrambles && (
              <p>{t('accountChanges.link.enables')}</p>
            )}
            {linkLosesPassword(effect) && (
              <p>
                {t('accountChanges.scramble', { service: effect.name })}
                {/* Somebody suspended needs more than a category. */}
                {effect.kind !== 'disabledNotActive' && ` ${t('accountChanges.scrambleBack')}`}
              </p>
            )}
          </div>
        ))}
        {now && <WayOut />}
      </div>
    </div>
  )
}

/** `LinkEffects` for a member known by id. */
export function MemberLinkEffects({
  serviceId,
  memberId,
  username,
}: {
  serviceId: number
  memberId: number
  username: string
}) {
  const world = useAccountWorld()
  const effect = linkEffect(
    world,
    serviceId,
    world.members?.find((m) => m.id === memberId),
  )
  return effect && <LinkEffects effects={[effect]} member={username} />
}

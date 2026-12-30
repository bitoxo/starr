import { useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { errorCode, useApiErrorMessage } from '@/api/errors'
import { type Member, useMembers } from '@/api/members'
import {
  useFollowWatchedArtists,
  type WatchedArtist,
  type WatchedArtistObstacle,
  type WatchedArtistResult,
} from '@/api/watchedArtists'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { ErrorNotice } from '@/components/members'
import { Button } from '@/components/ui/button'
import { NativeSelect } from '@/components/ui/native-select'
import { formatNumber } from '@/lib/format'
import { focusElement } from '@/lib/returnFocus'

/** What came of it, with the names the artists had then. */
export interface Followed {
  member: string
  results: WatchedArtistResult[]
  names: ReadonlyMap<string, string>
}

const musicOf = (member: Member) =>
  member.entitlements.find((e) => e.category === 'music' && e.enabled)

/** For whom the chosen artists are followed, and what that does. */
export function FollowForMember({
  serviceId,
  open,
  artists,
  onClose,
  onFollowed,
}: {
  serviceId: number
  open: boolean
  artists: WatchedArtist[]
  onClose: () => void
  onFollowed: (result: Followed) => void
}) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const id = useId()
  const members = useMembers({ status: 'active' })
  const follow = useFollowWatchedArtists(serviceId)
  const [picked, setPicked] = useState('')
  const able = members.data?.filter((m) => m.status === 'active' && musicOf(m))
  // Nothing to choose with only one.
  const member = able?.length === 1 ? able[0] : able?.find((m) => String(m.id) === picked)
  const count = { count: artists.length, number: formatNumber(artists.length) }

  const messageOf = (error: unknown) => {
    const code = errorCode(error)
    if (code === 'member.not_active') return t('leaving.artists.follow.notActive')
    if (code === 'requests.not_entitled') return t('leaving.artists.follow.notEntitled')
    return errorMessage(error)
  }
  const close = () => {
    follow.reset()
    onClose()
  }
  const run = async () => {
    if (!member) return
    const names = new Map(artists.flatMap(({ mbid, name }) => (mbid ? [[mbid, name]] : [])))
    try {
      const { results } = await follow.mutateAsync({
        memberId: member.id,
        mbids: [...names.keys()],
      })
      onFollowed({ member: member.displayName, results, names })
      close()
    } catch {
      // Said in the dialog, where another member can be chosen.
    }
  }

  return (
    <ConfirmDialog
      open={open}
      onOpenChange={(next) => !next && close()}
      title={t('leaving.artists.follow.title', count)}
      confirmLabel={t('leaving.artists.follow.confirm')}
      tone="primary"
      ready={member !== undefined}
      pending={follow.isPending}
      held={follow.isPending}
      onConfirm={() => void run()}
    >
      {follow.error && <ErrorNotice>{messageOf(follow.error)}</ErrorNotice>}
      {members.error && !members.data && <ErrorNotice>{errorMessage(members.error)}</ErrorNotice>}
      {able?.length === 0 ? (
        <div className="flex flex-col items-start gap-3">
          <p className="text-base text-text-2">{t('leaving.artists.follow.noMembers')}</p>
          <Button asChild size="sm">
            <Link to="/admin/people/members">{t('leaving.artists.follow.toMembers')}</Link>
          </Button>
        </div>
      ) : (
        <>
          <div className="flex flex-col gap-1.5">
            <label htmlFor={id} className="text-sm font-medium text-text-2">
              {t('leaving.artists.follow.member')}
            </label>
            <NativeSelect
              id={id}
              value={member ? String(member.id) : ''}
              disabled={!able}
              onChange={(e) => {
                follow.reset()
                setPicked(e.target.value)
              }}
            >
              <option value="" disabled>
                {t('leaving.artists.follow.choose')}
              </option>
              {able?.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.displayName}
                </option>
              ))}
            </NativeSelect>
          </div>
          <p role="status" className="text-base text-text-2">
            {member
              ? t('leaving.artists.follow.text', { name: member.displayName })
              : t('leaving.artists.follow.textNobody')}{' '}
            {member &&
              t(
                musicOf(member)?.requestMode === 'auto'
                  ? 'leaving.artists.follow.auto'
                  : 'leaving.artists.follow.approval',
              )}
          </p>
        </>
      )}
    </ConfirmDialog>
  )
}

/** How many the member follows now, and which failed and why. */
export function FollowResult({ followed }: { followed: Followed }) {
  const { t } = useTranslation('admin')
  const { member: name, results, names } = followed
  const heading = useRef<HTMLHeadingElement>(null)
  useEffect(() => {
    if (heading.current) focusElement(heading.current)
  }, [followed])
  const count = (outcome: WatchedArtistResult['outcome']) => {
    const n = results.filter((r) => r.outcome === outcome).length
    return { count: n, number: formatNumber(n) }
  }
  const done = count('followed')
  const already = count('alreadyFollowing')
  const failed = count('notPossible')
  const reasons = new Map<WatchedArtistObstacle, string[]>()
  for (const { mbid, obstacle } of results) {
    if (!obstacle) continue
    reasons.set(obstacle, [...(reasons.get(obstacle) ?? []), names.get(mbid) ?? mbid])
  }
  return (
    <section className="flex flex-col gap-2 rounded-card border border-line bg-night-1 px-4 py-3 text-sm text-text-2">
      <h3 ref={heading} tabIndex={-1} className="text-base font-medium text-text outline-none">
        {done.count > 0
          ? t('leaving.artists.result.done', { name, ...done })
          : t('leaving.artists.result.nobody', { name })}
      </h3>
      {already.count > 0 && <p>{t('leaving.artists.result.already', { name, ...already })}</p>}
      {failed.count > 0 && (
        <>
          <p className="text-warn">{t('leaving.artists.result.failed', failed)}</p>
          <ul className="flex max-h-40 flex-col gap-1.5 overflow-y-auto">
            {[...reasons].map(([obstacle, artists]) => (
              <li key={obstacle}>
                <p className="text-text">{artists.join(', ')}</p>
                <p>{t(`leaving.artists.obstacles.${obstacle}`)}</p>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  )
}

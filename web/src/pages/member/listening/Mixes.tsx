import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useApiErrorMessage } from '@/api/errors'
import {
  hasMixes,
  type MyMix,
  type MyMixes,
  useMyMixes,
  useSetMix,
  useTimeZoneForMixes,
  useTurnMixesOff,
  useTurnMixesOn,
} from '@/api/mixes'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { StatusChip, type StatusTone } from '@/components/StatusChip'
import { Switch } from '@/components/ui/switch'
import { formatLongDate, formatNumber } from '@/lib/format'

/**
 * The member's mixes: playlists Starr makes from their history and keeps in their music app. Not
 * there at all for members Starr can't keep any for.
 */
export function Mixes({ hasPlays }: { hasPlays: boolean }) {
  const { data } = useMyMixes()
  useTimeZoneForMixes(data)
  const left = data?.on || data?.mixes.some(({ state }) => state === 'removing')
  if (!data || !hasMixes(data) || !(hasPlays || left)) return null
  return <MixesSection mixes={data} />
}

function MixesSection({ mixes }: { mixes: MyMixes }) {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const turnOn = useTurnMixesOn()
  const turnOff = useTurnMixesOff()
  const [turningOff, setTurningOff] = useState(false)
  const failed = (error: unknown) => void toast.error(errorMessage(error))
  const removing = mixes.mixes.filter(({ state }) => state === 'removing')
  // Too little heard is the same for every mix, so it is said once.
  const heard = mixes.mixes.find(({ shortage }) => shortage?.plays)?.shortage

  return (
    <section aria-labelledby="mixes" className="flex flex-col gap-6">
      <div className="flex flex-col gap-2">
        <h2 id="mixes" className="type-display text-2xl font-bold text-text">
          {t('listening.mixes.title')}
        </h2>
        <p className="max-w-prose text-base text-text-2">{t('listening.mixes.text')}</p>
      </div>
      <div className="rounded-panel border border-line bg-night-1">
        <div className="flex min-h-11 items-center justify-between gap-6 p-5">
          <div className="flex min-w-0 flex-col gap-1">
            <label htmlFor="mixes-on" className="type-display text-xl font-bold text-text">
              {t('listening.mixes.switch')}
            </label>
            {!mixes.on && removing.length > 0 && (
              <p role="status" className="max-w-prose text-base text-text-2">
                {t('listening.mixes.removingAll')}
                {removing.some(({ delayed }) => delayed) && ` ${t('listening.mixes.delayed')}`}
              </p>
            )}
            {mixes.on && mixes.availability !== 'available' && (
              <p role="status" className="max-w-prose text-base text-text">
                {t(`listening.mixes.unavailable.${mixes.availability}`)}
              </p>
            )}
            {mixes.on && heard?.plays && heard.artists && (
              <p role="status" className="max-w-prose text-base text-text">
                {t('listening.mixes.tooLittleHeard', {
                  plays: formatNumber(heard.plays.found),
                  playsNeeded: formatNumber(heard.plays.needed),
                  artists: formatNumber(heard.artists.found),
                  artistsNeeded: formatNumber(heard.artists.needed),
                })}
              </p>
            )}
          </div>
          <Switch
            id="mixes-on"
            checked={mixes.on}
            disabled={turnOn.isPending || (!mixes.on && mixes.availability !== 'available')}
            onCheckedChange={(on) =>
              on ? turnOn.mutate(undefined, { onError: failed }) : setTurningOff(true)
            }
          />
        </div>
        {mixes.on && (
          <ul
            aria-label={t('listening.mixes.title')}
            className="divide-y divide-line border-t border-line"
          >
            {mixes.mixes.map((mix) => (
              <Mix
                key={mix.family}
                mix={mix}
                available={mixes.availability === 'available'}
                onError={failed}
              />
            ))}
          </ul>
        )}
      </div>
      <p className="max-w-prose text-sm text-text-2">{t('listening.mixes.privacy')}</p>
      <ConfirmDialog
        open={turningOff}
        onOpenChange={setTurningOff}
        title={t('listening.mixes.off.title')}
        description={t('listening.mixes.off.text')}
        confirmLabel={t('listening.mixes.off.confirm')}
        pending={turnOff.isPending}
        onConfirm={() =>
          turnOff.mutate(undefined, { onSuccess: () => setTurningOff(false), onError: failed })
        }
      />
    </section>
  )
}

const CHIP: Record<Exclude<MyMix['state'], 'off'>, StatusTone> = {
  waiting: 'info',
  inApp: 'ok',
  tooLittle: 'neutral',
  letGo: 'neutral',
  deleted: 'neutral',
  removing: 'info',
}

function Mix({
  mix,
  available,
  onError,
}: {
  mix: MyMix
  available: boolean
  onError: (error: unknown) => void
}) {
  const { t } = useTranslation('member')
  const set = useSetMix()
  const id = `mix-${mix.family}`
  // Nothing is on its way to an account that isn't there.
  const state = mix.state === 'waiting' && !available ? 'off' : mix.state
  return (
    <li className="flex items-start justify-between gap-6 p-5">
      <div className="flex min-w-0 flex-col gap-1.5">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
          <label htmlFor={id} className="text-lg font-semibold text-text">
            {t(`listening.mixes.family.${mix.family}.name`)}
          </label>
          {state !== 'off' && (
            <StatusChip tone={mix.delayed ? 'warn' : CHIP[state]}>
              {t(`listening.mixes.state.${state}`)}
            </StatusChip>
          )}
        </div>
        <p id={`${id}-text`} className="max-w-prose text-base text-text-2">
          {t(`listening.mixes.family.${mix.family}.text`)}
        </p>
        {state !== 'off' && <MixDetail mix={mix} />}
      </div>
      <Switch
        id={id}
        aria-describedby={`${id}-text`}
        className="mt-1"
        checked={mix.enabled}
        disabled={set.isPending}
        onCheckedChange={(enabled) => set.mutate({ family: mix.family, enabled }, { onError })}
      />
    </li>
  )
}

/** Where it stands, in a sentence. */
function MixDetail({ mix }: { mix: MyMix }) {
  const { t } = useTranslation('member')
  const { state, title, shortage } = mix
  const lines: string[] = []
  if (state === 'inApp' && title) {
    const count = mix.tracks ?? 0
    const tracks = t('listening.mixes.tracks', { count, number: formatNumber(count) })
    lines.push(
      mix.builtAt
        ? t('listening.mixes.built', { title, tracks, when: formatLongDate(mix.builtAt) })
        : t('listening.mixes.there', { title, tracks }),
    )
  }
  if (state === 'waiting' && !mix.delayed) lines.push(t('listening.mixes.waiting'))
  if (state === 'letGo' && title) lines.push(t('listening.mixes.letGo', { title }))
  if (state === 'deleted' && title) lines.push(t('listening.mixes.deleted', { title }))
  if (state === 'removing' && title) lines.push(t('listening.mixes.removing', { title }))
  if (state === 'tooLittle' && shortage?.tracks) {
    lines.push(
      t('listening.mixes.tooFewTracks', {
        found: formatNumber(shortage.tracks.found),
        needed: formatNumber(shortage.tracks.needed),
      }),
    )
  }
  if (mix.delayed) lines.push(t('listening.mixes.delayed'))
  if (lines.length === 0) return null
  return (
    <p role="status" className="max-w-prose text-base text-text">
      {lines.join(' ')}
    </p>
  )
}

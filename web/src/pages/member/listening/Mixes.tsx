import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useApiErrorMessage } from '@/api/errors'
import {
  hasMixes,
  mixCover,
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
import { Button } from '@/components/ui/button'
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
  const available = mixes.availability === 'available'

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
            {byFamily(mixes.mixes).map((kind) =>
              kind.length === 1 && kind[0].slot == null ? (
                <Mix key={kind[0].family} mix={kind[0]} available={available} onError={failed} />
              ) : (
                <MixKind key={kind[0].family} mixes={kind} available={available} onError={failed} />
              ),
            )}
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

/** The mixes of each kind, in the order the answer has them: one, or several with a slot each. */
function byFamily(mixes: MyMix[]): MyMix[][] {
  const kinds = new Map<MyMix['family'], MyMix[]>()
  for (const mix of mixes) kinds.set(mix.family, [...(kinds.get(mix.family) ?? []), mix])
  return [...kinds.values()]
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
    <li className="flex items-start gap-4 p-5 sm:gap-5">
      {state === 'inApp' && mix.coverVersion && (
        <Cover key={mix.coverVersion} src={mixCover(mix.family, mix.coverVersion)} />
      )}
      {state === 'waiting' && <Cover />}
      <div className="flex min-w-0 flex-1 flex-col gap-1.5">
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

/** States of a kind's mix that have a playlist to speak of, now or until a moment ago. */
const LISTED: MyMix['state'][] = ['inApp', 'removing', 'letGo', 'deleted']

/**
 * A kind with several mixes ("Your mixes"): one switch for all of them, and each playlist on its
 * own line. Slots without a corner are not listed; that there are none yet is said once.
 */
function MixKind({
  mixes,
  available,
  onError,
}: {
  mixes: MyMix[]
  available: boolean
  onError: (error: unknown) => void
}) {
  const { t } = useTranslation('member')
  const set = useSetMix()
  const { family } = mixes[0]
  const id = `mix-${family}`
  const enabled = mixes.some((mix) => mix.enabled)
  const listed = mixes.filter(({ state }) => LISTED.includes(state))
  const waiting = available && mixes.some(({ state }) => state === 'waiting')
  const lines: string[] = []
  if (listed.length === 0 && waiting && !mixes.some(({ delayed }) => delayed)) {
    lines.push(t('listening.mixes.waiting'))
  }
  if (listed.length === 0 && !waiting && mixes.some(({ state }) => state === 'tooLittle')) {
    lines.push(t('listening.mixes.family.yourMixes.tooLittle'))
  }
  if (mixes.some(({ delayed }) => delayed)) lines.push(t('listening.mixes.delayed'))
  return (
    <li className="flex flex-col gap-4 p-5">
      <div className="flex items-start gap-4 sm:gap-5">
        <div className="flex min-w-0 flex-1 flex-col gap-1.5">
          <label htmlFor={id} className="text-lg font-semibold text-text">
            {t(`listening.mixes.family.${family}.name`)}
          </label>
          <p id={`${id}-text`} className="max-w-prose text-base text-text-2">
            {t(`listening.mixes.family.${family}.text`)}
          </p>
          {lines.length > 0 && (
            <p role="status" className="max-w-prose text-base text-text">
              {lines.join(' ')}
            </p>
          )}
        </div>
        <Switch
          id={id}
          aria-describedby={`${id}-text`}
          className="mt-1"
          checked={enabled}
          disabled={set.isPending}
          onCheckedChange={(on) => set.mutate({ family, enabled: on }, { onError })}
        />
      </div>
      {listed.length > 0 && (
        <ul aria-label={t(`listening.mixes.family.${family}.name`)} className="flex flex-col gap-4">
          {listed.map((mix) => (
            <li key={mix.slot} className="flex items-start gap-4 sm:gap-5">
              {mix.state === 'inApp' && mix.coverVersion ? (
                <Cover
                  key={mix.coverVersion}
                  src={mixCover(mix.family, mix.coverVersion, mix.slot)}
                />
              ) : (
                mix.state === 'inApp' && <Cover />
              )}
              <div className="flex min-w-0 flex-1 flex-col gap-1.5">
                {mix.state !== 'inApp' && mix.state !== 'off' && (
                  <StatusChip tone={mix.delayed ? 'warn' : CHIP[mix.state]}>
                    {t(`listening.mixes.state.${mix.state}`)}
                  </StatusChip>
                )}
                {(mix.state === 'letGo' || mix.state === 'deleted') && mix.title ? (
                  <>
                    <p className="max-w-prose text-base text-text">
                      {t(`listening.mixes.family.yourMixes.${mix.state}`, { title: mix.title })}
                    </p>
                    <Button
                      className="self-start"
                      disabled={set.isPending}
                      onClick={() => set.mutate({ family, enabled: true }, { onError })}
                    >
                      {t('listening.mixes.family.yourMixes.again')}
                    </Button>
                  </>
                ) : (
                  <MixDetail mix={{ ...mix, delayed: false }} />
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
    </li>
  )
}

/**
 * Decorative: what it says is in the title beside it. The tile alone stands for one that is still on
 * its way, so that nothing moves when it comes, or doesn't load.
 */
function Cover({ src }: { src?: string }) {
  const [broken, setBroken] = useState(false)
  return (
    <span
      data-mix-cover
      className="mt-1 size-14 shrink-0 overflow-hidden rounded-[6px] bg-night-2 sm:size-20"
    >
      {src && !broken && (
        <img
          src={src}
          alt=""
          width={80}
          height={80}
          onError={() => setBroken(true)}
          className="size-full object-cover"
        />
      )}
    </span>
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

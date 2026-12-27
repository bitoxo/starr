import { type ReactNode, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, Navigate, useLocation, useNavigate } from 'react-router'

import { useApiErrorMessage } from '@/api/errors'
import {
  hasMixes,
  isThere,
  type MixFamily,
  type MyMix,
  type MyMixes,
  useMyMixes,
  useTimeZoneForMixes,
  useTurnMixesOff,
  useTurnMixesOn,
} from '@/api/mixes'
import { useHasListening } from '@/api/plays'
import around from '@/assets/mixes/around.webp'
import loop from '@/assets/mixes/loop.webp'
import mix2 from '@/assets/mixes/mix-2.webp'
import mix3 from '@/assets/mixes/mix-3.webp'
import mix5 from '@/assets/mixes/mix-5.webp'
import year from '@/assets/mixes/year.webp'
import { ActionButton } from '@/components/ActionButton'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { DocsLink } from '@/components/DocsLink'
import { QueryError } from '@/components/QueryError'
import { Skeleton } from '@/components/Skeleton'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { formatAndList } from '@/lib/format'
import { DAILY, mixPath, shownOf, WEEKLY } from '@/lib/mixes'

import { AgainButton, focusHeading, KindSwitch, MixCover, useFailed } from './parts'
import { Statements } from './statements'
import { useMixWords } from './words'

const GRID = 'grid grid-cols-[repeat(auto-fill,minmax(9.375rem,1fr))] gap-x-5 gap-y-7'

/**
 * The member's mixes: playlists Starr makes from their history and keeps in their music app. Whoever
 * can't have any goes on to their listening profile.
 */
export default function MixesPage() {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const { data, error, refetch } = useMyMixes()
  useTimeZoneForMixes(data)
  useFocusOnReturn(data !== undefined)
  const hasListening = useHasListening()
  if (data) {
    if (!hasMixes(data)) {
      // The last of them just went, and there is no listening profile to go on to.
      return hasListening === false ? (
        <Notice>{t(`forYou.unavailable.${data.availability as 'noMusic'}`)}</Notice>
      ) : (
        <Navigate to="/for-you/listening" replace />
      )
    }
    return data.on ? (
      <Mixes mixes={data} />
    ) : (
      <>
        <Intro mixes={data} />
        <Statements />
      </>
    )
  }
  if (error) {
    return <QueryError message={errorMessage(error)} onRetry={() => void refetch()} />
  }
  return (
    <div aria-busy className="flex flex-col gap-5">
      <span className="sr-only">{t('forYou.loading')}</span>
      <Skeleton className="h-8 w-40" />
      <div className={GRID}>
        {Array.from({ length: 6 }, (_, n) => (
          <Skeleton key={n} className="aspect-square rounded-card" />
        ))}
      </div>
    </div>
  )
}

/** Whoever comes back from a mix finds the focus on it, or on the heading if it is gone. */
function useFocusOnReturn(ready: boolean) {
  const location = useLocation()
  const navigate = useNavigate()
  const from = (location.state as { mix?: string } | null)?.mix
  useEffect(() => {
    if (!ready || !from) return
    const link = document.querySelector<HTMLElement>(`h3 a[href="${from}"]`)
    if (link) link.focus({ preventScroll: true })
    else focusHeading()
    // Once: not again after a reload.
    void navigate('.', { replace: true, state: null })
  }, [ready, from, navigate])
}

/** Before they are turned on: what they are, who can see them, and the one thing to do. */
function Intro({ mixes }: { mixes: MyMixes }) {
  const { t } = useTranslation('member')
  const turnOn = useTurnMixesOn()
  const failed = useFailed()
  const removing = mixes.mixes.filter(({ state }) => state === 'removing')
  return (
    <section
      aria-labelledby="mixes-intro"
      className="flex flex-col gap-5 rounded-panel border border-line bg-night-1 p-5 sm:p-7"
    >
      <div aria-hidden className="grid grid-cols-3 gap-3 sm:grid-cols-6">
        {[mix2, around, year, mix3, loop, mix5].map((src) => (
          <img
            key={src}
            src={src}
            alt=""
            width={320}
            height={320}
            className="aspect-square w-full rounded-card"
          />
        ))}
      </div>
      <h2 id="mixes-intro" className="type-display text-2xl font-bold text-text">
        {t('forYou.intro.title')}
      </h2>
      <p className="max-w-prose text-base text-text-2">{t('forYou.intro.text')}</p>
      {removing.length > 0 && (
        <p role="status" className="max-w-prose text-base text-text">
          {t('forYou.state.removingAll')}
          {removing.some(({ delayed }) => delayed) && ` ${t('forYou.state.delayed')}`}
        </p>
      )}
      {mixes.availability === 'available' && (
        <ActionButton
          variant="primary"
          className="self-start"
          busy={turnOn.isPending}
          onClick={() =>
            turnOn.mutate(undefined, {
              // The button that had the focus is gone.
              onSuccess: focusHeading,
              onError: failed,
            })
          }
        >
          {t('forYou.intro.button')}
        </ActionButton>
      )}
      <p className="max-w-prose text-sm text-text-2">{t('forYou.settings.privacy')}</p>
      <DocsLink topic="mixes" className="-mt-3" />
    </section>
  )
}

function Mixes({ mixes }: { mixes: MyMixes }) {
  const { t } = useTranslation('member')
  const words = useMixWords()
  const hasListening = useHasListening()
  const available = mixes.availability === 'available'
  // Too little heard is the same for every mix, so it is said once.
  const short = mixes.mixes.find(({ shortage }) => shortage?.plays)
  // So is that too few songs are measured for those for an occasion.
  const unmeasured = mixes.mixes.filter(({ shortage }) => shortage?.measured)
  const shown = (families: MixFamily[]) =>
    families
      .flatMap((family) => shownOf(mixes.mixes, family))
      // Nothing is on its way to an account that isn't there.
      .filter(
        (mix) =>
          (mix.state !== 'waiting' || available) && !mix.shortage?.plays && !mix.shortage?.measured,
      )
  const newer = mixes.mixes.some(({ state, delayed }) => state === 'inApp' && delayed)
  // So is that the music server cannot be reached. Trouble with a single playlist stays in its row.
  const held = shown([...DAILY, ...WEEKLY]).filter((mix) => mix.delayed)
  const told = newer || held.length > 1
  return (
    <>
      {(!available || told || short) && (
        <div className="flex flex-col gap-4">
          {!available && (
            <Notice>{t(`forYou.unavailable.${mixes.availability as 'noMusic'}`)}</Notice>
          )}
          {told && (
            <Notice>{t(newer ? 'forYou.state.newerDelayed' : 'forYou.state.delayed')}</Notice>
          )}
          {short && (
            <Notice title={t('forYou.shortage.heardTitle')}>
              {words.heard(short)}
              {hasListening && (
                <Button asChild className="mt-3 self-start">
                  <Link to="/for-you/listening">{t('forYou.toListening')}</Link>
                </Button>
              )}
            </Notice>
          )}
        </div>
      )}
      <Group id="today" mixes={shown(DAILY)} told={told} />
      <Group id="week" mixes={shown(WEEKLY)} told={told} />
      {available && unmeasured[0]?.shortage?.measured && (
        <Notice
          title={formatAndList(unmeasured.map(({ family }) => t(`forYou.family.${family}.name`)))}
        >
          {words.measured(unmeasured[0].shortage.measured, unmeasured.length)}
        </Notice>
      )}
      <Statements />
      <Settings mixes={mixes} />
    </>
  )
}

function Notice({ title, children }: { title?: string; children: ReactNode }) {
  return (
    <div
      role="status"
      className="flex flex-col gap-1 rounded-panel border border-line bg-night-1 p-5 text-base text-text-2"
    >
      {title && <h2 className="text-lg font-semibold text-text">{title}</h2>}
      {children}
    </div>
  )
}

/**
 * The mixes of one rhythm: those in the app as covers, the others below with where they stand.
 * `told`: the page says above them that the music server cannot be reached.
 */
function Group({ id, mixes, told }: { id: 'today' | 'week'; mixes: MyMix[]; told: boolean }) {
  const { t } = useTranslation('member')
  if (mixes.length === 0) return null
  const covers = mixes.filter(({ state }) => state === 'inApp')
  const others = mixes.filter(({ state }) => state !== 'inApp')
  return (
    <section aria-labelledby={`mixes-${id}`} className="flex flex-col gap-4.5">
      <div className="flex flex-wrap items-baseline gap-x-3.5 gap-y-1">
        <h2 id={`mixes-${id}`} className="type-display text-2xl font-bold text-text">
          {t(`forYou.${id}.title`)}
        </h2>
        <p className="text-base text-text-2">{t(`forYou.${id}.text`)}</p>
      </div>
      {covers.length > 0 && (
        <ul className={GRID}>
          {covers.map((mix) => (
            <Tile key={mixPath(mix)} mix={mix} />
          ))}
        </ul>
      )}
      {others.length > 0 && (
        <ul className="flex flex-col gap-3">
          {others.map((mix) => (
            <Row key={mixPath(mix)} mix={mix} told={told} />
          ))}
        </ul>
      )}
    </section>
  )
}

/** The link to a mix's page, over the whole tile. */
function MixLink({ mix, children }: { mix: MyMix; children: string }) {
  return (
    <Link
      to={mixPath(mix)}
      className="after:absolute after:inset-0 after:rounded-card focus-visible:outline-none"
    >
      {children}
    </Link>
  )
}

function Tile({ mix }: { mix: MyMix }) {
  const { t } = useTranslation('member')
  const words = useMixWords()
  const title = mix.title ?? t(`forYou.family.${mix.family}.name`)
  return (
    <li className="group relative flex min-w-0 flex-col-reverse justify-end gap-2.5">
      <div className="flex min-w-0 flex-col gap-0.5">
        <h3 className="text-base leading-snug font-semibold break-words text-text">
          {isThere(mix) ? <MixLink mix={mix}>{title}</MixLink> : title}
        </h3>
        <p className="text-sm text-text-2">{words.short(mix)}</p>
      </div>
      <MixCover
        mix={mix}
        className="ring-polaris ring-offset-2 ring-offset-night-0 motion-safe:transition-transform motion-safe:duration-(--dur-2) group-hover:ring-2 group-has-focus-visible:ring-2 motion-safe:group-hover:-translate-y-[3px] motion-safe:group-hover:scale-[1.03] motion-safe:group-has-focus-visible:-translate-y-[3px] motion-safe:group-has-focus-visible:scale-[1.03]"
      />
    </li>
  )
}

function Row({ mix, told }: { mix: MyMix; told: boolean }) {
  const { t } = useTranslation('member')
  const words = useMixWords()
  const title = mix.title ?? t(`forYou.family.${mix.family}.name`)
  const again = mix.state === 'letGo' || mix.state === 'deleted'
  return (
    <li className="relative flex items-center gap-4.5 rounded-panel border border-line bg-night-1 px-5 py-4.5 ring-polaris has-[a:focus-visible]:ring-2 max-sm:flex-wrap">
      <MixCover mix={mix} className="size-14 shrink-0 rounded-control sm:size-20" />
      <div className="flex min-w-0 flex-1 flex-col gap-1 max-sm:basis-48">
        <h3 className="text-lg font-semibold break-words text-text">
          {isThere(mix) ? <MixLink mix={mix}>{title}</MixLink> : title}
        </h3>
        <p role="status" className="max-w-prose text-base text-text-2">
          {words.state(mix, told)}
        </p>
      </div>
      {again && <AgainButton mix={mix} title={title} />}
    </li>
  )
}

/** Mixes as a whole and each kind of them, on or off. */
function Settings({ mixes }: { mixes: MyMixes }) {
  const { t } = useTranslation('member')
  const turnOff = useTurnMixesOff()
  const failed = useFailed()
  const [turningOff, setTurningOff] = useState(false)
  return (
    <section
      aria-labelledby="mixes-settings"
      className="flex flex-col gap-3.5 rounded-panel border border-line bg-night-1 p-5 sm:px-6"
    >
      <div className="flex items-center justify-between gap-4">
        <div className="flex min-w-0 flex-col gap-1">
          <h2 id="mixes-settings" className="type-display text-xl font-bold text-text">
            <label htmlFor="mixes-on">{t('forYou.settings.title')}</label>
          </h2>
          <p id="mixes-on-text" className="max-w-prose text-base text-text-2">
            {t('forYou.settings.text')}
          </p>
        </div>
        <Switch
          id="mixes-on"
          aria-describedby="mixes-on-text"
          checked
          onCheckedChange={() => setTurningOff(true)}
        />
      </div>
      <ul
        aria-label={t('forYou.settings.kinds')}
        className="grid gap-x-10 md:grid-cols-2 xl:grid-cols-3"
      >
        {[...DAILY, ...WEEKLY].map((family) => {
          const own = mixes.mixes.filter((mix) => mix.family === family)
          return (
            own.length > 0 && (
              <li key={family} className="flex border-t border-line py-2.5">
                <KindSwitch
                  mixes={own}
                  text={t(`forYou.family.${family}.text`)}
                  className="min-h-11 flex-1"
                />
              </li>
            )
          )
        })}
      </ul>
      <p className="text-sm text-text-2">{t('forYou.settings.privacy')}</p>
      <DocsLink topic="mixes" className="-mt-1.5" />
      <ConfirmDialog
        open={turningOff}
        onOpenChange={setTurningOff}
        title={t('forYou.off.title')}
        description={t('forYou.off.text')}
        confirmLabel={t('forYou.off.confirm')}
        pending={turnOff.isPending}
        onConfirm={() =>
          turnOff.mutate(undefined, { onSuccess: () => setTurningOff(false), onError: failed })
        }
      />
    </section>
  )
}

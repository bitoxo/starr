import { CheckIcon, FileUpIcon } from 'lucide-react'
import { type DragEvent, useId, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { ApiError, useApiErrorMessage } from '@/api/errors'
import {
  BROKE_OFF,
  type HistoryUpload,
  isUnderWay,
  type MyPlays,
  type PlayImport,
  useConfirmImport,
  useEndImport,
  useWaitForSpotify,
} from '@/api/plays'
import { UnderWay } from '@/components/Spinner'
import { ErrorNotice } from '@/components/members'
import { Wizard, type WizardStep } from '@/components/Wizard'
import { formatLongDate } from '@/lib/format'
import { cn } from '@/lib/utils'

import { type Figure, Figures, Progress, usePlaysText } from './parts'

/** Opened by the member themselves; Starr never calls it. */
const SPOTIFY_PRIVACY = 'https://www.spotify.com/account/privacy/'

export type SpotifyStep = 'request' | 'confirm' | 'wait' | 'upload'

/** The step that what the server knows leads to: a checked file, else what is awaited. */
export function spotifyStep(plays: MyPlays, playImport: PlayImport | null): SpotifyStep {
  if (playImport?.source === 'spotify' && playImport.state === 'checked') return 'upload'
  return plays.spotifyRequestedAt ? 'wait' : 'request'
}

/**
 * Getting the history from Spotify: request it there, confirm the email, wait, upload the file.
 * Waiting and the checked file are known to the server, so any device can go on.
 */
export function SpotifyImport({
  step,
  onStep,
  plays,
  playImport,
  upload,
}: {
  /** `null`: closed. */
  step: SpotifyStep | null
  onStep: (step: SpotifyStep | null) => void
  plays: MyPlays
  playImport: PlayImport | null
  upload: HistoryUpload
}) {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const wait = useWaitForSpotify()
  const confirm = useConfirmImport()
  const end = useEndImport()
  const playsText = usePlaysText()

  // The last step shown stays while the dialog fades out.
  const [shown, setShown] = useState<SpotifyStep>('request')
  /** The file was the wrong package, so the next request is a new one. */
  const [again, setAgain] = useState(false)
  if (step && step !== shown) setShown(step)

  const go = (next: SpotifyStep | null) => {
    for (const call of [wait, confirm, end]) call.reset()
    if (next !== 'upload') upload.reset()
    onStep(next)
  }
  const wrongPackage =
    upload.upload.phase === 'refused' && upload.upload.code === 'plays.import_wrong_package'
  const checked =
    playImport?.source === 'spotify' && playImport.state === 'checked' ? playImport : null

  // Whoever comes with a file has skipped these steps, not done them.
  const waiting = plays.spotifyRequestedAt != null
  const waitError = wait.isError && <ErrorNotice>{errorMessage(wait.error)}</ErrorNotice>
  const steps: WizardStep[] = [
    {
      id: 'request',
      done: waiting,
      label: t('listening.spotify.steps.request'),
      heading: t('listening.spotify.request.heading'),
      content: (
        <>
          {waitError}
          {plays.spotifyUntil && (
            <p className="text-base text-text">
              {t('listening.spotify.request.until', { date: formatLongDate(plays.spotifyUntil) })}
            </p>
          )}
          <p className="text-base text-text-2">{t('listening.spotify.request.text')}</p>
          <Packages />
          <p className="text-sm text-text-2">{t('listening.spotify.request.names')}</p>
        </>
      ),
      link: { href: SPOTIFY_PRIVACY, label: t('listening.spotify.request.open') },
      next: t('listening.spotify.request.next'),
      other: { label: t('listening.spotify.request.haveFile'), onClick: () => go('upload') },
    },
    {
      id: 'confirm',
      done: waiting,
      label: t('listening.spotify.steps.confirm'),
      heading: t('listening.spotify.confirm.heading'),
      content: (
        <>
          <p className="text-base text-text-2">{t('listening.spotify.confirm.text')}</p>
          <p className="text-base text-text-2">{t('listening.spotify.confirm.missing')}</p>
        </>
      ),
      next: t('listening.spotify.confirm.next'),
    },
    {
      id: 'wait',
      done: waiting,
      label: t('listening.spotify.steps.wait'),
      heading: t('listening.spotify.wait.heading'),
      content: (
        <>
          {waitError}
          {plays.spotifyRequestedAt && (
            <p className="text-base text-text">
              {t('listening.spotify.requestedOn', {
                date: formatLongDate(plays.spotifyRequestedAt),
              })}
            </p>
          )}
          <p className="text-base text-text-2">{t('listening.spotify.wait.text')}</p>
          <p className="text-base text-text-2">{t('listening.spotify.wait.soon')}</p>
        </>
      ),
      close: t('listening.close'),
      next: t('listening.spotify.wait.next'),
      other: plays.spotifyRequestedAt
        ? {
            label: t('listening.spotify.wait.stop'),
            onClick: () => wait.mutate(false, { onSuccess: () => go(null) }),
          }
        : undefined,
    },
    {
      id: 'upload',
      label: t('listening.spotify.steps.upload'),
      ...uploadStep(),
    },
  ]

  function uploadStep(): Omit<WizardStep, 'id' | 'label'> {
    const { phase } = upload.upload
    if (phase === 'sending') {
      return {
        heading: t('listening.spotify.upload.sending'),
        content: (
          <>
            <Progress value={upload.upload.sent} label={t('listening.spotify.upload.sending')} />
            <p className="text-base text-text-2">{t('listening.spotify.upload.keepOpen')}</p>
          </>
        ),
        close: t('listening.close'),
        other: { label: t('listening.spotify.upload.stop'), onClick: upload.cancel },
      }
    }
    if (phase === 'checking') {
      return {
        heading: t('listening.spotify.upload.checking'),
        content: (
          <p className="text-base text-text-2">{t('listening.spotify.upload.checkingText')}</p>
        ),
        close: t('listening.close'),
      }
    }
    if (checked && phase === 'idle') {
      return {
        heading: t('listening.spotify.found.heading', { plays: playsText(checked.plays) }),
        content: (
          <>
            {confirm.isError && <ErrorNotice>{errorMessage(confirm.error)}</ErrorNotice>}
            {end.isError && <ErrorNotice>{errorMessage(end.error)}</ErrorNotice>}
            <Found checked={checked} />
          </>
        ),
        next: t('listening.spotify.found.import'),
        other: {
          label: t('listening.spotify.found.otherFile'),
          onClick: () => end.mutate(checked),
        },
      }
    }
    if (wrongPackage) {
      return {
        heading: t('listening.spotify.wrong.heading'),
        content: (
          <>
            <p className="text-base text-text-2">{t('listening.spotify.wrong.text')}</p>
            <p className="text-base text-text-2">{t('listening.spotify.wrong.again')}</p>
          </>
        ),
        next: t('listening.spotify.wrong.request'),
        other: { label: t('listening.spotify.found.otherFile'), onClick: upload.reset },
      }
    }
    const busy = isUnderWay(playImport)
    return {
      heading: t('listening.spotify.upload.heading'),
      content: (
        <>
          {upload.upload.phase === 'refused' && (
            <ErrorNotice>
              {upload.upload.code === BROKE_OFF
                ? t('listening.spotify.upload.brokeOff')
                : errorMessage(new ApiError(upload.upload.code, 0))}
            </ErrorNotice>
          )}
          {confirm.isError && <ErrorNotice>{errorMessage(confirm.error)}</ErrorNotice>}
          <p className="text-base text-text-2">{t('listening.spotify.upload.text')}</p>
          {busy ? (
            <p className="rounded-card bg-night-1 px-4 py-3 text-base text-text">
              <UnderWay>{t('listening.spotify.upload.busy')}</UnderWay>
            </p>
          ) : (
            <DropZone
              onFiles={(files) => {
                confirm.reset()
                upload.start(files)
              }}
            />
          )}
        </>
      ),
    }
  }

  const next = () => {
    if (shown === 'request') {
      // Going back to read again is no new request: its date stays.
      if (plays.spotifyRequestedAt && !again) go('confirm')
      else {
        wait.mutate(true, {
          onSuccess: () => {
            setAgain(false)
            go('confirm')
          },
        })
      }
    } else if (shown === 'confirm') go('wait')
    else if (shown === 'wait') go('upload')
    else if (checked && upload.upload.phase === 'idle') {
      confirm.mutate(checked.id, { onSuccess: () => go(null) })
    } else {
      setAgain(true)
      go('request')
    }
  }
  const back = {
    request: undefined,
    confirm: () => go('request'),
    wait: () => go('confirm'),
    // The wrong package leads back by its own button.
    upload:
      upload.upload.phase === 'sending' || upload.upload.phase === 'checking' || wrongPackage
        ? undefined
        : () => go(plays.spotifyRequestedAt ? 'wait' : 'request'),
  }[shown]

  return (
    <Wizard
      open={step !== null}
      title={t('listening.spotify.title')}
      steps={steps}
      current={shown}
      onNext={next}
      onBack={back}
      onClose={() => go(null)}
      pending={wait.isPending || confirm.isPending || end.isPending}
    />
  )
}

/** Which of Spotify's packages to ask for: names and ticks, nothing to click here. */
function Packages() {
  const { t } = useTranslation('member')
  return (
    <ul className="divide-y divide-line rounded-card bg-night-1 px-4">
      {(['extended', 'account', 'technical'] as const).map((name) => {
        const wanted = name === 'extended'
        return (
          <li key={name} className="flex gap-3.5 py-3.5">
            <span
              aria-hidden
              className={cn(
                'mt-0.5 grid size-5 shrink-0 place-items-center rounded-control',
                wanted ? 'bg-text text-night-0' : 'border-2 border-text-3',
              )}
            >
              {wanted && <CheckIcon className="size-3.5" strokeWidth={3} />}
            </span>
            <span className={cn('min-w-0 text-base', wanted ? 'text-text' : 'text-text-2')}>
              <span className="block font-semibold">
                {t(`listening.spotify.packages.${name}.name`)}
              </span>
              {t(`listening.spotify.packages.${name}.text`)}
            </span>
          </li>
        )
      })}
    </ul>
  )
}

/** What the check found, before anything is imported. */
function Found({ checked }: { checked: PlayImport }) {
  const { t } = useTranslation('member')
  const { leftOut } = checked
  const figures: Figure[] = [
    { name: t('listening.spotify.found.long'), value: checked.plays - checked.shortPlays },
    { name: t('listening.spotify.found.short'), value: checked.shortPlays },
    { name: t('listening.spotify.found.notMusic'), value: leftOut.notMusic },
    { name: t('listening.spotify.found.privateSession'), value: leftOut.privateSession },
    { name: t('listening.spotify.found.notHeard'), value: leftOut.notHeard },
    { name: t('listening.spotify.found.incomplete'), value: leftOut.incomplete },
  ].filter((figure) => figure.value > 0)
  return (
    <>
      <p className="text-base text-text-2">
        {checked.firstPlayedAt &&
          checked.lastPlayedAt &&
          t('listening.spotify.found.period', {
            from: formatLongDate(checked.firstPlayedAt),
            to: formatLongDate(checked.lastPlayedAt),
          })}{' '}
        {t('listening.spotify.found.notYet')}
      </p>
      <Figures figures={figures} />
      <p className="text-sm text-text-2">{t('listening.spotify.found.dropped')}</p>
    </>
  )
}

/** Pick files or drop them; a real file field, so the keyboard and screen readers reach it. */
function DropZone({ onFiles }: { onFiles: (files: File[]) => void }) {
  const { t } = useTranslation('member')
  const id = useId()
  const [over, setOver] = useState(false)
  const hold = (event: DragEvent, inside: boolean) => {
    event.preventDefault()
    setOver(inside)
  }
  return (
    <label
      htmlFor={id}
      onDragOver={(event) => hold(event, true)}
      onDragLeave={(event) => hold(event, false)}
      onDrop={(event) => {
        hold(event, false)
        onFiles(Array.from(event.dataTransfer.files))
      }}
      className={cn(
        'flex min-h-44 cursor-pointer flex-col items-center justify-center gap-3 rounded-card border-2 border-dashed bg-night-1 px-4 text-center transition-colors',
        'has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-polaris',
        over ? 'border-text' : 'border-text-3 hover:border-text-2',
      )}
    >
      <FileUpIcon aria-hidden className="size-6 text-text-2" strokeWidth={1.75} />
      <span className="text-lg font-semibold text-text">{t('listening.spotify.upload.pick')}</span>
      <span className="text-sm text-text-2">{t('listening.spotify.upload.types')}</span>
      <input
        id={id}
        type="file"
        multiple
        accept=".zip,.json,application/zip,application/json"
        className="sr-only"
        onChange={(event) => {
          onFiles(Array.from(event.target.files ?? []))
          // The same file may be picked again after an error.
          event.target.value = ''
        }}
      />
    </label>
  )
}

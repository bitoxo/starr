import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'

import { useApiErrorMessage } from '@/api/errors'
import { isUnderWay, type PlayImport, type PlayServer, useImportFromServer } from '@/api/plays'
import { FormField } from '@/components/FormField'
import { ErrorNotice } from '@/components/members'
import { Wizard, type WizardStep } from '@/components/Wizard'

import { Figures, ImportProgress, usePlaysText, useResultFigures } from './parts'

type ServerStep = 'server' | 'login' | 'result'

/** What to do about a failed import: the password again, another account, or nothing for now. */
const AGAIN: Record<NonNullable<PlayImport['failure']>, 'retry' | 'later' | 'account'> = {
  wrongLogin: 'retry',
  interrupted: 'retry',
  loginLocked: 'later',
  unreachable: 'later',
  unexpectedAnswer: 'later',
  tooOld: 'later',
  noPlays: 'account',
}

/**
 * Getting the plays a music server recorded: choose the server (if there is a choice), sign in
 * there once, watch the result. The password lives in this form until it is sent, and nowhere else.
 */
export function ServerImport({
  open,
  onClose,
  servers,
  playImport,
  canFollow,
}: {
  open: boolean
  onClose: () => void
  servers: PlayServer[]
  playImport: PlayImport | null
  /** Offer to follow the artists once the plays are in. */
  canFollow: boolean
}) {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const navigate = useNavigate()
  const start = useImportFromServer()
  const playsText = usePlaysText()
  const resultFigures = useResultFigures()

  const usable = servers.filter((s) => !s.tooOld)
  const choice = servers.length > 1
  const first: ServerStep = choice ? 'server' : 'login'
  const [step, setStep] = useState<ServerStep>(first)
  const [serverId, setServerId] = useState<number | null>(null)
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  /** The user name that was sent: keeping it for another try is no unsaved input. */
  const [sent, setSent] = useState('')
  const [missing, setMissing] = useState(false)
  const usernameField = useRef<HTMLInputElement>(null)
  const passwordField = useRef<HTMLInputElement>(null)
  const [refused, setRefused] = useState<Error | null>(null)

  const server = servers.find((s) => s.id === serverId) ?? usable[0] ?? servers[0]
  const name = server?.name ?? ''

  // Every opening begins at the first step.
  const [wasOpen, setWasOpen] = useState(open)
  if (open !== wasOpen) {
    setWasOpen(open)
    if (open) {
      setStep(first)
      setUsername('')
      setSent('')
      setMissing(false)
      setRefused(null)
    }
    setPassword('')
  }

  const toLogin = (keepName: boolean) => {
    setRefused(null)
    setMissing(false)
    if (!keepName) {
      setUsername('')
      setSent('')
    }
    setStep('login')
  }
  const submit = () => {
    if (!server) return
    if (!username.trim() || !password) {
      setMissing(true)
      const first = username.trim() ? passwordField : usernameField
      first.current?.focus()
      return
    }
    setMissing(false)
    setRefused(null)
    setSent(username)
    setPassword('')
    start.mutate(
      { serviceId: server.id, username: username.trim(), password },
      {
        onSuccess: () => setStep('result'),
        onError: setRefused,
        // The call remembers what it sent, and that includes the password.
        onSettled: () => start.reset(),
      },
    )
  }

  const result = playImport?.source === 'musicServer' ? playImport : null
  const steps: WizardStep[] = [
    {
      id: 'login',
      label: t('listening.server.steps.login'),
      heading: t('listening.server.login.heading', { name }),
      content: (
        <>
          {refused && <ErrorNotice>{errorMessage(refused)}</ErrorNotice>}
          <p className="text-base text-text-2">{t('listening.server.login.text', { name })}</p>
          {playImport?.source === 'spotify' && playImport.state === 'checked' && (
            <p className="chip rounded-card px-4 py-3 text-base [--chip:var(--color-warn)]">
              {t('listening.server.login.dropsUpload')}
            </p>
          )}
          <FormField
            ref={usernameField}
            label={t('listening.server.login.username')}
            value={username}
            onChange={(event) => setUsername(event.target.value)}
            error={missing && !username.trim() ? 'required' : undefined}
            // Not the browser's saved login: that one is for Starr.
            autoComplete="off"
            autoCapitalize="none"
            spellCheck={false}
            maxLength={1024}
          />
          <FormField
            ref={passwordField}
            label={t('listening.server.login.password')}
            type="password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
            error={missing && !password ? 'required' : undefined}
            // Browsers ignore "off" here and would fill in the password for Starr.
            autoComplete="new-password"
            maxLength={1024}
          />
        </>
      ),
      next: t('listening.server.login.next'),
    },
    { id: 'result', label: t('listening.server.steps.result'), ...resultStep() },
  ]
  if (choice) {
    steps.unshift({
      id: 'server',
      label: t('listening.server.steps.server'),
      heading: t('listening.server.choose.heading'),
      content: (
        <>
          <p className="text-base text-text-2">{t('listening.server.choose.text')}</p>
          <fieldset className="flex flex-col gap-2">
            <legend className="sr-only">{t('listening.server.choose.heading')}</legend>
            {servers.map((s) => (
              <label
                key={s.id}
                className="flex min-h-14 cursor-pointer items-center gap-3.5 rounded-card border border-line bg-night-1 px-4 py-3 transition-colors has-checked:border-text has-disabled:cursor-not-allowed has-focus-visible:outline-2 has-focus-visible:outline-polaris"
              >
                <input
                  type="radio"
                  name="play-server"
                  checked={server?.id === s.id}
                  disabled={s.tooOld}
                  onChange={() => setServerId(s.id)}
                  className="size-4 shrink-0 accent-text outline-none"
                />
                <span className="min-w-0">
                  <span className="block text-base font-semibold text-text">{s.name}</span>
                  {s.tooOld && (
                    <span className="block text-sm text-text-2">
                      {t('listening.server.choose.tooOld')}
                    </span>
                  )}
                </span>
              </label>
            ))}
          </fieldset>
        </>
      ),
      next: t('listening.server.choose.next'),
      ready: server !== undefined && !server.tooOld,
    })
  }

  function resultStep(): Omit<WizardStep, 'id' | 'label'> {
    const another = t('listening.server.another')
    if (!result) {
      return {
        heading: t('listening.server.ended.heading'),
        content: <p className="text-base text-text-2">{t('listening.server.ended.text')}</p>,
        close: t('listening.close'),
        next: another,
      }
    }
    if (isUnderWay(result)) {
      const running = result.state === 'running' && result.plays > 0
      return {
        heading: t(
          running ? 'listening.server.running.heading' : 'listening.server.waiting.heading',
        ),
        content: (
          <>
            <ImportProgress playImport={result} />
            <p className="text-base text-text-2">{t('listening.server.running.text')}</p>
          </>
        ),
        close: t('listening.close'),
      }
    }
    if (result.state === 'done' && result.result) {
      const { added, notStored, unreadable } = result.result
      return {
        heading:
          added > 0
            ? t('listening.server.done.heading', { plays: playsText(added) })
            : t(
                notStored + unreadable > 0
                  ? 'listening.server.done.noneAdded'
                  : 'listening.server.done.nothingNew',
              ),
        content: (
          <>
            <Figures figures={resultFigures(result.result)} />
            <p className="text-base text-text-2">{t('listening.server.done.another')}</p>
          </>
        ),
        close: t('listening.done'),
        next: another,
        other:
          canFollow && added > 0
            ? {
                label: t('followArtists.title'),
                onClick: () => {
                  onClose()
                  void navigate('/for-you/artists')
                },
              }
            : undefined,
      }
    }
    const why = result.failure ?? 'other'
    const again = result.failure ? AGAIN[result.failure] : 'retry'
    return {
      heading: t(`listening.server.failure.${why}.heading`, { name }),
      content: (
        <p className="text-base text-text-2">
          {t(`listening.server.failure.${why}.text`, { name })}
        </p>
      ),
      close: again === 'later' ? t('listening.close') : undefined,
      next: again === 'account' ? another : t('listening.server.retry'),
    }
  }

  const next = () => {
    if (step === 'server') toLogin(true)
    else if (step === 'login') submit()
    else {
      const other = result?.state !== 'failed' || result.failure === 'noPlays'
      toLogin(!other)
    }
  }
  return (
    <Wizard
      open={open}
      title={t('listening.server.title')}
      steps={steps}
      current={step}
      onNext={next}
      onBack={step === 'login' && choice ? () => setStep('server') : undefined}
      onClose={onClose}
      dirty={step !== 'result' && (password !== '' || username !== sent)}
      pending={start.isPending}
    />
  )
}

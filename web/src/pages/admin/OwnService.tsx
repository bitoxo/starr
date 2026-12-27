import {
  ArrowDownIcon,
  ArrowUpIcon,
  EllipsisIcon,
  KeyRoundIcon,
  PauseIcon,
  PencilIcon,
  PlayIcon,
  PlusIcon,
  Trash2Icon,
} from 'lucide-react'
import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import {
  type AcquisitionService,
  type MusicQuality,
  useAcquisitionServices,
  useAddAcquisitionService,
  useChangeAcquisitionService,
  useMusicQuality,
  useOrderAcquisitionServices,
  useRemoveAcquisitionService,
  useReplaceAcquisitionKey,
  useSetMusicQuality,
} from '@/api/acquisitionServices'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { FormField } from '@/components/FormField'
import { ErrorNotice } from '@/components/members'
import { Secret } from '@/components/Secret'
import { StatusChip, type StatusTone } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Label } from '@/components/ui/label'
import { NativeSelect } from '@/components/ui/native-select'
import { ElevationCancelled, useElevation } from '@/lib/elevation'
import { formatDateTime, formatRelative } from '@/lib/format'

import { AdminDocsLink } from './AdminDocsLink'

const ADDRESS = '/api/v1/acquisition/wanted'
const NAME_MAX = 64
const QUALITIES: MusicQuality[] = ['best', 'lossless', 'compact']

const TONE: Record<AcquisitionService['state'], StatusTone> = {
  connected: 'ok',
  new: 'neutral',
  paused: 'neutral',
  silent: 'warn',
  attention: 'bad',
}

/** What is being asked about a service. */
type Asking = { what: 'rename' | 'replace' | 'remove'; service: AcquisitionService }

/**
 * The services the admin runs, which get the albums Starr wants: their state and their order. Shown
 * while no download service is the source of music, and afterwards as long as there is one: its key
 * goes on working for the albums left, so it must stay visible and removable.
 */
export function OwnService({ wishlist }: { wishlist: boolean }) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const list = useAcquisitionServices()
  const add = useAddAcquisitionService()
  const replace = useReplaceAcquisitionKey()
  const change = useChangeAcquisitionService()
  const order = useOrderAcquisitionServices()
  const remove = useRemoveAcquisitionService()
  const elevation = useElevation()
  const [adding, setAdding] = useState(false)
  const [asking, setAsking] = useState<Asking | null>(null)
  /** Shown once, in the dialog; gone when it closes. */
  const [created, setCreated] = useState<string | null>(null)
  if (list.isError) {
    return (
      <div role="alert" className="flex flex-wrap items-center gap-2 border-t border-line pt-3">
        <p className="text-sm text-bad">{t('ownService.unavailable')}</p>
        <Button size="sm" onClick={() => void list.refetch()}>
          {t('common:actions.retry')}
        </Button>
      </div>
    )
  }
  if (!list.data || (!wishlist && list.data.length === 0)) return null
  const services = list.data
  const adapters = services.filter((s) => s.role === 'adapter')

  const showError = (error: unknown) => {
    if (!(error instanceof ElevationCancelled)) toast.error(errorMessage(error))
  }
  const newKey = async (id: number) => {
    setAsking(null)
    try {
      const { key } = await elevation.run(() => replace.mutateAsync(id))
      setCreated(key)
      replace.reset()
    } catch (error) {
      showError(error)
    }
  }
  const move = (from: number, to: number) => {
    const ids = adapters.map((s) => s.id)
    ids.splice(to, 0, ...ids.splice(from, 1))
    order.mutate(ids, { onError: showError })
  }

  return (
    <section
      aria-label={t('ownService.title')}
      className="flex flex-col gap-3 border-t border-line pt-3"
    >
      <div>
        <div className="flex flex-wrap items-center gap-2">
          <h5 className="font-medium text-text">{t('ownService.title')}</h5>
          <StatusChip tone="neutral">{t('ownService.experimental')}</StatusChip>
        </div>
        <p className="max-w-prose text-sm text-text-2">
          {t(wishlist ? 'ownService.text' : 'ownService.textLeft')}
        </p>
        <AdminDocsLink topic="ownService" className="mt-1" />
      </div>
      {services.length > 0 && (
        <ul className="divide-y divide-line rounded-card border border-line">
          {services.map((service) => {
            const place = adapters.indexOf(service)
            return (
              <Row
                key={service.id}
                service={service}
                onUp={place > 0 ? () => move(place, place - 1) : undefined}
                onDown={
                  place >= 0 && place < adapters.length - 1
                    ? () => move(place, place + 1)
                    : undefined
                }
                moving={order.isPending}
                sortable={adapters.length > 1}
                onPause={() =>
                  change.mutate(
                    { id: service.id, paused: service.state !== 'paused' },
                    { onError: showError },
                  )
                }
                onAsk={(what) => setAsking({ what, service })}
              />
            )
          })}
        </ul>
      )}
      {adapters.length > 1 && (
        <p className="max-w-prose text-sm text-text-3">{t('ownService.orderHint')}</p>
      )}
      <Button size="sm" className="self-start" onClick={() => setAdding(true)}>
        <PlusIcon aria-hidden />
        {t('ownService.add')}
      </Button>
      {services.length > 0 && (
        <>
          <Quality />
          <dl>
            <Secret
              name={t('ownService.dialog.address')}
              value={address()}
              copy={t('ownService.dialog.copyAddress')}
              hint={t('ownService.dialog.addressHint')}
            />
          </dl>
        </>
      )}
      {adding && (
        <NameDialog
          title={t('ownService.add')}
          text={t('ownService.addText')}
          initial=""
          confirm={t('ownService.create')}
          onClose={() => setAdding(false)}
          onSubmit={async (name) => {
            const { key } = await elevation.run(() => add.mutateAsync({ name, role: 'adapter' }))
            add.reset()
            setCreated(key)
          }}
        />
      )}
      {asking?.what === 'rename' && (
        <NameDialog
          title={t('ownService.renameTitle', { name: asking.service.name })}
          initial={asking.service.name}
          confirm={t('ownService.rename')}
          onClose={() => setAsking(null)}
          onSubmit={(name) => change.mutateAsync({ id: asking.service.id, name })}
        />
      )}
      <ConfirmDialog
        open={asking?.what === 'replace'}
        onOpenChange={(open) => !open && setAsking(null)}
        title={t('ownService.replaceTitle', { name: asking?.service.name })}
        description={t('ownService.replaceText')}
        confirmLabel={t('ownService.replace')}
        onConfirm={() => asking && void newKey(asking.service.id)}
      />
      <ConfirmDialog
        open={asking?.what === 'remove'}
        onOpenChange={(open) => !open && setAsking(null)}
        title={t('ownService.removeTitle', { name: asking?.service.name })}
        description={t('ownService.removeText')}
        confirmLabel={t('ownService.remove')}
        pending={remove.isPending}
        onConfirm={() =>
          asking &&
          remove.mutate(asking.service.id, {
            onSuccess: () => {
              setAsking(null)
              toast(t('ownService.removed', { name: asking.service.name }))
            },
            onError: showError,
          })
        }
      />
      <KeyDialog value={created} onClose={() => setCreated(null)} />
      {elevation.dialog}
    </section>
  )
}

function address() {
  return new URL(ADDRESS, window.location.origin).href
}

/** A service: what it is called, how it is, and what can be done with it. */
function Row({
  service,
  sortable,
  moving,
  onUp,
  onDown,
  onPause,
  onAsk,
}: {
  service: AcquisitionService
  /** There is more than one to put in order. */
  sortable: boolean
  moving: boolean
  onUp?: () => void
  onDown?: () => void
  onPause: () => void
  onAsk: (what: Asking['what']) => void
}) {
  const { t } = useTranslation('admin')
  const { name, state, message, version, lastUsedAt, orders } = service
  const facts = [
    service.role === 'sorter' && t('ownService.sorter'),
    lastUsedAt
      ? t('ownService.lastUsed', { when: formatRelative(lastUsedAt) })
      : t('ownService.since', { when: formatDateTime(service.keyCreatedAt) }),
    orders > 0 && t('ownService.orders', { count: orders }),
    version && t('ownService.version', { version }),
  ].filter(Boolean)
  const paused = state === 'paused'
  return (
    <li
      aria-label={name}
      className="flex items-center justify-end gap-x-1 py-2 pr-1.5 pl-3 max-sm:flex-wrap"
    >
      <div className="flex min-w-0 flex-1 flex-col gap-0.5 max-sm:basis-full">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <span className="min-w-0 font-medium break-words text-text">{name}</span>
          <StatusChip tone={TONE[state]}>{t(`ownService.state.${state}`)}</StatusChip>
        </div>
        {message && <p className="text-sm break-words text-text">{message}</p>}
        <p className="text-sm break-words text-text-3">{facts.join(' · ')}</p>
      </div>
      {sortable && service.role === 'adapter' && (
        <div className="flex shrink-0">
          <ActionButton
            variant="ghost"
            size="icon"
            busy={false}
            blocked={moving}
            disabled={!onUp}
            aria-label={t('ownService.up', { name })}
            icon={<ArrowUpIcon aria-hidden />}
            onClick={onUp}
          />
          <ActionButton
            variant="ghost"
            size="icon"
            busy={false}
            blocked={moving}
            disabled={!onDown}
            aria-label={t('ownService.down', { name })}
            icon={<ArrowDownIcon aria-hidden />}
            onClick={onDown}
          />
        </div>
      )}
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button variant="ghost" size="icon" aria-label={t('ownService.more', { name })}>
            <EllipsisIcon aria-hidden />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuItem onSelect={onPause}>
            {paused ? <PlayIcon aria-hidden /> : <PauseIcon aria-hidden />}
            {t(paused ? 'ownService.resume' : 'ownService.pause')}
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => onAsk('rename')}>
            <PencilIcon aria-hidden />
            {t('ownService.rename')}
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => onAsk('replace')}>
            <KeyRoundIcon aria-hidden />
            {t('ownService.replace')}
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => onAsk('remove')}>
            <Trash2Icon aria-hidden />
            {t('ownService.remove')}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </li>
  )
}

/** In which quality music is wanted; every service is told. */
function Quality() {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const quality = useMusicQuality(true)
  const set = useSetMusicQuality()
  const id = useId()
  if (!quality.data) return null
  const value = set.isPending ? set.variables : quality.data.quality
  return (
    <div className="flex flex-col gap-1.5">
      <Label htmlFor={id}>{t('ownService.quality.label')}</Label>
      <div className="grid sm:max-w-xs">
        <NativeSelect
          id={id}
          value={value}
          aria-describedby={`${id}-hint`}
          onChange={(event) =>
            set.mutate(event.target.value as MusicQuality, {
              onError: (error) => toast.error(errorMessage(error)),
            })
          }
        >
          {QUALITIES.map((q) => (
            <option key={q} value={q}>
              {t(`ownService.quality.${q}`)}
            </option>
          ))}
        </NativeSelect>
      </div>
      <p id={`${id}-hint`} className="max-w-prose text-sm text-text-3">
        {t('ownService.quality.hint')}
      </p>
    </div>
  )
}

/** Asks for the name of a service. Closes once `onSubmit` went well, or was cancelled. */
function NameDialog({
  title,
  text,
  initial,
  confirm,
  onSubmit,
  onClose,
}: {
  title: string
  text?: string
  initial: string
  confirm: string
  onSubmit: (name: string) => Promise<unknown>
  onClose: () => void
}) {
  const { t } = useTranslation(['admin', 'common'])
  const errorMessage = useApiErrorMessage()
  const [name, setName] = useState(initial)
  const [missing, setMissing] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const submit = async () => {
    if (!name.trim()) {
      setMissing(true)
      return
    }
    setBusy(true)
    setError(null)
    try {
      await onSubmit(name.trim())
      onClose()
    } catch (failure) {
      if (!(failure instanceof ElevationCancelled)) setError(errorMessage(failure))
      setBusy(false)
    }
  }
  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent className="max-w-md" {...(text ? {} : { 'aria-describedby': undefined })}>
        <form
          noValidate
          className="flex flex-col gap-5"
          onSubmit={(event) => {
            event.preventDefault()
            // The dialog stands inside the page's own forms.
            event.stopPropagation()
            if (!busy) void submit()
          }}
        >
          <DialogHeader>
            <DialogTitle>{title}</DialogTitle>
            {text && <DialogDescription>{text}</DialogDescription>}
          </DialogHeader>
          <DialogBody className="flex flex-col gap-3">
            <FormField
              label={t('ownService.name')}
              required
              autoFocus
              autoComplete="off"
              maxLength={NAME_MAX}
              value={name}
              error={missing ? 'required' : undefined}
              onChange={(event) => {
                setName(event.target.value)
                setMissing(false)
              }}
            />
            {error && <ErrorNotice>{error}</ErrorNotice>}
          </DialogBody>
          <DialogFooter>
            <Button type="button" onClick={onClose} disabled={busy}>
              {t('common:actions.cancel')}
            </Button>
            <ActionButton type="submit" variant="primary" busy={busy}>
              {confirm}
            </ActionButton>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** The new key, shown once. */
function KeyDialog({ value, onClose }: { value: string | null; onClose: () => void }) {
  const { t } = useTranslation('admin')
  return (
    <Dialog open={value !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle>{t('ownService.dialog.title')}</DialogTitle>
          <DialogDescription>{t('ownService.dialog.text')}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          <dl className="flex flex-col gap-4 rounded-card bg-night-1 px-4 py-3.5">
            <Secret
              name={t('ownService.dialog.key')}
              value={value ?? ''}
              copy={t('ownService.dialog.copyKey')}
              hint={t('ownService.dialog.once')}
            />
            <Secret
              name={t('ownService.dialog.address')}
              value={address()}
              copy={t('ownService.dialog.copyAddress')}
              hint={t('ownService.dialog.addressHint')}
            />
          </dl>
        </DialogBody>
        <DialogFooter>
          <Button variant="primary" onClick={onClose}>
            {t('ownService.dialog.done')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

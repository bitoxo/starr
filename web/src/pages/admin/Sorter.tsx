import { KeyRoundIcon, PauseIcon, PlayIcon, Trash2Icon } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import {
  useAcquisitionServices,
  useAddAcquisitionService,
  useChangeAcquisitionService,
  useRemoveAcquisitionService,
  useReplaceAcquisitionKey,
} from '@/api/acquisitionServices'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Secret } from '@/components/Secret'
import { StatusChip } from '@/components/StatusChip'
import { Button } from '@/components/ui/button'
import { useAnchor } from '@/lib/anchor'
import { ElevationCancelled, useElevation } from '@/lib/elevation'
import { formatDateTime, formatRelative } from '@/lib/format'
import { SORTER } from '@/lib/services'

import { AdminDocsLink } from './AdminDocsLink'
import { KeyDialog } from './KeyDialog'
import { SERVICE_TONE } from './OwnService'

/** Where the sorter's container finds Starr in `compose.sort.example.yaml`. */
const ADDRESS = 'http://starr:7979'

/**
 * Starr's own sorter, a fixed part of music without a download service: how it is, and setting it
 * up. The server allows one. Beside such a service it shows only as long as there still is one.
 */
export function Sorter({ wishlist }: { wishlist: boolean }) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const list = useAcquisitionServices()
  const add = useAddAcquisitionService()
  const replace = useReplaceAcquisitionKey()
  const change = useChangeAcquisitionService()
  const remove = useRemoveAcquisitionService()
  const elevation = useElevation()
  const [asking, setAsking] = useState<'setUp' | 'replace' | 'remove' | null>(null)
  /** Shown once, in the dialog; gone when it closes. */
  const [created, setCreated] = useState<string | null>(null)
  // What was read before counts while a refresh fails: a new key may be on show.
  const sorter = list.data?.find((s) => s.role === 'sorter')
  const shown = sorter != null || (wishlist && !list.isPending)
  const block = useAnchor<HTMLElement>(SORTER.hash, shown)
  if (!shown) return null
  const state = list.data ? (sorter?.state ?? 'none') : 'unknown'

  const showError = (error: unknown) => {
    if (!(error instanceof ElevationCancelled)) toast.error(errorMessage(error))
  }
  /** Its name shows nowhere in the set-up, so it only has to be free. */
  const freeName = () => {
    const name = t('sorter.title')
    const taken = list.data?.some((s) => s.name.toLowerCase() === name.toLowerCase())
    return taken ? `Starr ${name}` : name
  }
  /** For the sorter with this `id`; without one there is none yet. */
  const newKey = async (id?: number) => {
    setAsking(null)
    try {
      const { key } = await elevation.run(() =>
        id != null
          ? replace.mutateAsync(id)
          : add.mutateAsync({ name: freeName(), role: 'sorter' }),
      )
      setCreated(key)
      // The key stays in the dialog only.
      replace.reset()
      add.reset()
    } catch (error) {
      showError(error)
    }
  }
  const address = (
    <Secret
      name={t('sorter.dialog.address')}
      value={ADDRESS}
      copy={t('ownService.dialog.copyAddress')}
      hint={t('sorter.dialog.addressHint')}
    />
  )
  const paused = state === 'paused'
  const facts = sorter && [
    sorter.lastUsedAt
      ? t('ownService.lastUsed', { when: formatRelative(sorter.lastUsedAt) })
      : t('ownService.since', { when: formatDateTime(sorter.keyCreatedAt) }),
    sorter.orders > 0 && t('sorter.orders', { count: sorter.orders }),
    sorter.version && t('ownService.version', { version: sorter.version }),
  ]

  return (
    <section
      ref={block}
      id={SORTER.hash.slice(1)}
      aria-label={t('sorter.title')}
      className="flex flex-col gap-3 px-5 py-5"
    >
      <div>
        <div className="flex flex-wrap items-center gap-2">
          <h3 className="text-base font-semibold text-text">{t('sorter.title')}</h3>
          <StatusChip tone={sorter ? SERVICE_TONE[sorter.state] : 'neutral'}>
            {t(`sorter.state.${state}`)}
          </StatusChip>
          <StatusChip tone="neutral">{t('ownService.experimental')}</StatusChip>
        </div>
        <p className="max-w-prose text-sm text-text-2">
          {t(wishlist ? 'sorter.text' : 'sorter.textLeft')}
        </p>
        <AdminDocsLink
          topic={state === 'silent' || state === 'attention' ? 'sorterTrouble' : 'sorter'}
          className="mt-1"
        />
      </div>
      {state !== 'none' && (
        <div className="flex flex-col gap-0.5 text-sm break-words">
          {state === 'attention' && sorter?.message && (
            <p className="text-text">{t('inbox.ownFailed.says', { message: sorter.message })}</p>
          )}
          {/* Unknown: the services below say that nothing could be read. */}
          {state !== 'connected' && state !== 'unknown' && (
            <p className="max-w-prose text-text-2">{t(`sorter.now.${state}`)}</p>
          )}
          {facts && <p className="text-text-3">{facts.filter(Boolean).join(' · ')}</p>}
        </div>
      )}
      {(state === 'new' || state === 'silent') && <dl>{address}</dl>}
      {state === 'none' && (
        <Button size="sm" className="self-start" onClick={() => setAsking('setUp')}>
          {t('sorter.setUp')}
        </Button>
      )}
      {sorter && (
        <div className="flex flex-wrap gap-2">
          <ActionButton
            size="sm"
            busy={change.isPending}
            icon={paused ? <PlayIcon aria-hidden /> : <PauseIcon aria-hidden />}
            onClick={() =>
              change.mutate({ id: sorter.id, paused: !paused }, { onError: showError })
            }
          >
            {t(paused ? 'ownService.resume' : 'ownService.pause')}
          </ActionButton>
          <Button size="sm" variant="ghost" onClick={() => setAsking('replace')}>
            <KeyRoundIcon aria-hidden />
            {t('ownService.replace')}
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setAsking('remove')}>
            <Trash2Icon aria-hidden />
            {t('ownService.remove')}
          </Button>
        </div>
      )}
      <ConfirmDialog
        open={asking === 'setUp'}
        onOpenChange={(open) => !open && setAsking(null)}
        title={t('sorter.setUpTitle')}
        description={t('sorter.setUpText')}
        confirmLabel={t('sorter.create')}
        tone="primary"
        onConfirm={() => void newKey()}
      />
      <ConfirmDialog
        open={asking === 'replace'}
        onOpenChange={(open) => !open && setAsking(null)}
        title={t('sorter.replaceTitle')}
        description={t('sorter.replaceText')}
        confirmLabel={t('ownService.replace')}
        onConfirm={() => sorter && void newKey(sorter.id)}
      />
      <ConfirmDialog
        open={asking === 'remove'}
        onOpenChange={(open) => !open && setAsking(null)}
        title={t('sorter.removeTitle')}
        description={t('sorter.removeText')}
        confirmLabel={t('ownService.remove')}
        pending={remove.isPending}
        onConfirm={() =>
          sorter &&
          remove.mutate(sorter.id, {
            onSuccess: () => {
              setAsking(null)
              toast(t('sorter.removed'))
            },
            onError: showError,
          })
        }
      />
      <KeyDialog
        value={created}
        title={t('sorter.dialog.title')}
        text={t('sorter.dialog.text')}
        hint={t('sorter.dialog.once')}
        address={address}
        onClose={() => setCreated(null)}
      />
      {elevation.dialog}
    </section>
  )
}

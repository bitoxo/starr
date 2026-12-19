import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useApiErrorMessage } from '@/api/errors'
import { type MyPlays, useStartReceiving, useStopReceiving } from '@/api/plays'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { CopyButton } from '@/components/CopyButton'
import { StatusChip } from '@/components/StatusChip'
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
import { formatRelative } from '@/lib/format'

import { SourceCard } from './parts'

/** Without a public address set, Starr only knows the path; the browser knows the rest. */
const absolute = (address: string) => new URL(address, window.location.origin).href

/** Receiving new plays from the member's music server: on, off, and whether it works. */
export function Receiving({ plays }: { plays: MyPlays }) {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const start = useStartReceiving()
  const stop = useStopReceiving()
  const [stopping, setStopping] = useState(false)
  /** Shown once, in the dialog; gone when it closes. */
  const [created, setCreated] = useState<{ address: string; token: string } | null>(null)
  const failed = (error: unknown) => void toast.error(errorMessage(error))

  return (
    <SourceCard
      title={t('listening.live.title')}
      chip={
        plays.receiving && (
          <StatusChip tone={plays.lastUsedAt ? 'ok' : 'warn'}>
            {t(plays.lastUsedAt ? 'listening.live.connected' : 'listening.live.silent')}
          </StatusChip>
        )
      }
      actions={
        plays.receiving ? (
          <Button onClick={() => setStopping(true)}>{t('listening.live.turnOff')}</Button>
        ) : (
          <Button
            disabled={start.isPending}
            onClick={() =>
              start.mutate(undefined, {
                onSuccess: (token) => {
                  setCreated(token)
                  start.reset()
                },
                onError: failed,
              })
            }
          >
            {t('listening.live.turnOn')}
          </Button>
        )
      }
    >
      {!plays.receiving && <p>{t('listening.live.off')}</p>}
      {plays.receiving && plays.lastUsedAt && (
        <p>{t('listening.live.lastUsed', { when: formatRelative(plays.lastUsedAt) })}</p>
      )}
      {plays.receiving && !plays.lastUsedAt && (
        <>
          <p>{t('listening.live.waiting')}</p>
          <p className="text-sm">{t('listening.live.lostToken')}</p>
        </>
      )}
      <ConfirmDialog
        open={stopping}
        onOpenChange={setStopping}
        title={t('listening.live.offTitle')}
        description={t('listening.live.offText')}
        confirmLabel={t('listening.live.turnOff')}
        pending={stop.isPending}
        onConfirm={() =>
          stop.mutate(undefined, { onSuccess: () => setStopping(false), onError: failed })
        }
      />
      <Dialog open={created !== null} onOpenChange={(open) => !open && setCreated(null)}>
        <DialogContent className="max-w-lg">
          <DialogHeader>
            <DialogTitle>{t('listening.live.dialog.title')}</DialogTitle>
            <DialogDescription>{t('listening.live.dialog.text')}</DialogDescription>
          </DialogHeader>
          <DialogBody>
            <ol className="flex list-decimal flex-col gap-1.5 pl-5 text-base text-text marker:text-text-3">
              <li>{t('listening.live.dialog.open')}</li>
              <li>{t('listening.live.dialog.enter')}</li>
            </ol>
            <dl className="flex flex-col gap-4 rounded-card bg-night-1 px-4 py-3.5">
              <Secret
                name={t('listening.live.dialog.token')}
                value={created?.token ?? ''}
                copy={t('listening.live.dialog.copyToken')}
                hint={t('listening.live.dialog.once')}
              />
              <Secret
                name={t('listening.live.dialog.address')}
                value={created ? absolute(created.address) : ''}
                copy={t('listening.live.dialog.copyAddress')}
                hint={t('listening.live.dialog.addressHint')}
              />
            </dl>
            <p className="text-sm text-text-2">{t('listening.live.dialog.admin')}</p>
          </DialogBody>
          <DialogFooter>
            <Button variant="primary" onClick={() => setCreated(null)}>
              {t('listening.live.dialog.done')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </SourceCard>
  )
}

function Secret({
  name,
  value,
  copy,
  hint,
}: {
  name: string
  value: string
  copy: string
  hint: string
}) {
  return (
    <div className="flex flex-col gap-0.5">
      <dt className="text-sm font-medium text-text-2">{name}</dt>
      <dd className="flex flex-wrap items-center gap-x-1">
        <span className="type-data min-w-0 flex-1 text-base break-all text-text select-all">
          {value}
        </span>
        <CopyButton value={value} label={copy} />
      </dd>
      <dd className="text-sm text-text-2">{hint}</dd>
    </div>
  )
}

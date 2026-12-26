import { ExternalLinkIcon, MessageSquareTextIcon, XIcon } from 'lucide-react'
import { type ReactNode, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import {
  type AnnouncementText,
  useCurrentAnnouncement,
  useDismissAnnouncement,
} from '@/api/announcements'
import { useApiErrorMessage } from '@/api/errors'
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

/*
 * What an admin tells members. The words are the admin's and stay plain text: React escapes them,
 * line breaks are kept, very long words wrap, and the link shows its own address.
 */

/** The text and the link, without the title. */
export function AnnouncementBody({ text, link }: Pick<AnnouncementText, 'text' | 'link'>) {
  const { t } = useTranslation()
  return (
    <div className="flex min-w-0 flex-col gap-3 text-text-2 wrap-anywhere">
      <p className="whitespace-pre-line">{text}</p>
      {link && (
        <a
          href={link}
          target="_blank"
          rel="noopener noreferrer"
          className="font-medium text-text underline underline-offset-4"
        >
          {link}
          <ExternalLinkIcon aria-hidden className="ml-1 inline size-3.5 text-text-3" />
          <span className="sr-only">{t('notifications.newTab')}</span>
        </a>
      )}
    </div>
  )
}

/** The whole announcement. */
export function AnnouncementDialog({
  announcement,
  onClose,
  children,
}: {
  /** Open while there is one. */
  announcement: AnnouncementText | null
  onClose: () => void
  /** Buttons below it. */
  children?: ReactNode
}) {
  const { t } = useTranslation()
  return (
    <Dialog open={announcement !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle className="wrap-anywhere">{announcement?.title}</DialogTitle>
          <DialogDescription className="text-sm">{t('announcement.from')}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          {announcement && <AnnouncementBody text={announcement.text} link={announcement.link} />}
        </DialogBody>
        {children && <DialogFooter>{children}</DialogFooter>}
      </DialogContent>
    </Dialog>
  )
}

/** The strip itself, also shown as a preview while an admin writes. */
export function AnnouncementStripView({
  title,
  onRead,
  onClose,
}: {
  title: string
  onRead?: () => void
  onClose?: () => void
}) {
  const { t } = useTranslation()
  return (
    <section
      aria-label={t('announcement.label')}
      className="flex items-center gap-2 border-b border-line bg-night-2 py-1 pr-2 pl-4 text-sm"
    >
      <MessageSquareTextIcon
        aria-hidden
        className="mr-1 size-4 shrink-0 text-info"
        strokeWidth={1.75}
      />
      <p className="min-w-0 flex-1 truncate font-medium text-text">{title}</p>
      <Button variant="ghost" size="sm" onClick={onRead}>
        {t('announcement.read')}
        <span className="sr-only">: {title}</span>
      </Button>
      <Button
        variant="ghost"
        size="icon"
        className="size-8"
        aria-label={t('announcement.close')}
        onClick={onClose}
      >
        <XIcon aria-hidden />
      </Button>
    </section>
  )
}

/**
 * On top of every member page: the newest announcement, until the member closes it, it ends or an
 * admin takes it back. Lives in the shell, so screen readers hear it once when it comes, not again
 * on every page.
 */
export function AnnouncementStrip() {
  const { t } = useTranslation()
  const announcement = useCurrentAnnouncement().data?.announcement ?? null
  const dismiss = useDismissAnnouncement()
  const errorMessage = useApiErrorMessage()
  const [reading, setReading] = useState<number | null>(null)

  const close = (id: number) =>
    dismiss.mutate(id, {
      onSuccess: () => {
        setReading(null)
        // The strip goes away: focus moves to the page, never to <body>.
        document.getElementById('main')?.focus()
      },
      onError: (error) => toast.error(errorMessage(error)),
    })

  return (
    <>
      <p role="status" className="sr-only">
        {announcement && t('announcement.announced', { title: announcement.title })}
      </p>
      {announcement && (
        <AnnouncementStripView
          title={announcement.title}
          onRead={() => setReading(announcement.id)}
          onClose={() => close(announcement.id)}
        />
      )}
      {/* Beside the strip, not in it: the dialog still closes softly when the strip is gone. */}
      <AnnouncementDialog
        announcement={announcement?.id === reading ? announcement : null}
        onClose={() => setReading(null)}
      >
        <Button disabled={dismiss.isPending} onClick={() => announcement && close(announcement.id)}>
          {t('announcement.done')}
        </Button>
      </AnnouncementDialog>
    </>
  )
}

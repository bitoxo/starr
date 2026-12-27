import { ExternalLinkIcon, MessageSquareTextIcon, XIcon } from 'lucide-react'
import { type ReactNode, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation } from 'react-router'
import { toast } from 'sonner'

import {
  type AnnouncementText,
  useCurrentAnnouncement,
  useDismissAnnouncement,
} from '@/api/announcements'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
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
import { cn } from '@/lib/utils'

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
      className="flex items-center gap-2 border-b border-line bg-night-2 py-1 pr-safe-2 pl-safe-4 text-sm max-lg:rounded-card max-lg:border max-lg:pr-1 max-lg:pl-3"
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

/** A card on the page, with the page's margins. */
const ON_PHONE =
  'max-lg:pt-2 max-lg:pr-[max(--spacing(3),var(--safe-right))] max-lg:pl-[max(--spacing(3),var(--safe-left))]'

/** How long a page counts as still loading: an announcement then has its place at once. */
const LOADING_MS = 1500

/**
 * On top of every member page: the newest announcement, until the member closes it, it ends or an
 * admin takes it back. Lives in the shell, so screen readers hear it once when it comes, not again
 * on every page.
 *
 * It never moves a page somebody is reading: one that comes later lies over the page's upper edge
 * and takes a place of its own on the next page; the place of one that ends stays empty until then.
 * From 1024 px it sticks, so it is seen at once; below it scrolls away with the page, and the bell
 * has it. Needs a positioned parent, whose lower edge it goes to.
 */
export function AnnouncementStrip() {
  const { t } = useTranslation()
  const { data, dataUpdatedAt } = useCurrentAnnouncement()
  const announcement = data?.announcement ?? null
  const { pathname } = useLocation()
  const known = data !== undefined
  const [opened] = useState(() => Date.now())
  // Whether this page has a place for it: decided once per page, as soon as the answer is there.
  const [place, setPlace] = useState({ pathname, known, kept: announcement !== null })
  if (place.pathname !== pathname) {
    setPlace({ pathname, known, kept: announcement !== null })
  } else if (known && !place.known) {
    // The first answer belongs to the page that is still loading, unless it took long.
    const inTime = dataUpdatedAt - opened < LOADING_MS
    setPlace({ pathname, known, kept: announcement !== null && inTime })
  }
  const shownId = announcement?.id
  const before = useRef(shownId)
  useEffect(() => {
    // Taken back while it had the focus: that goes to the page, never to <body>.
    if (before.current !== undefined && shownId === undefined) {
      if (document.activeElement === document.body) {
        document.getElementById('main')?.focus({ preventScroll: true })
      }
    }
    before.current = shownId
  }, [shownId])
  const dismiss = useDismissAnnouncement()
  const errorMessage = useApiErrorMessage()
  const [reading, setReading] = useState<number | null>(null)

  const close = (id: number) =>
    dismiss.mutate(id, {
      onSuccess: () => {
        setReading(null)
        setPlace((now) => ({ ...now, kept: false }))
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
      {!announcement && place.kept && (
        <div aria-hidden className={ON_PHONE}>
          <div className="invisible">
            <AnnouncementStripView title="" />
          </div>
        </div>
      )}
      {announcement && (
        <div
          className={cn(
            ON_PHONE,
            !place.kept &&
              // Below the phone's header, which floats there.
              'absolute inset-x-0 top-full max-lg:pt-(--header-room) max-lg:-mt-(--safe-top) motion-safe:animate-in motion-safe:duration-(--dur-2) motion-safe:fade-in',
          )}
        >
          <AnnouncementStripView
            title={announcement.title}
            onRead={() => setReading(announcement.id)}
            onClose={() => close(announcement.id)}
          />
        </div>
      )}
      {/* Beside the strip, not in it: the dialog still closes softly when the strip is gone. */}
      <AnnouncementDialog
        announcement={announcement?.id === reading ? announcement : null}
        onClose={() => setReading(null)}
      >
        <ActionButton
          busy={dismiss.isPending}
          onClick={() => announcement && close(announcement.id)}
        >
          {t('announcement.done')}
        </ActionButton>
      </AnnouncementDialog>
    </>
  )
}

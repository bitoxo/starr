import { XIcon } from 'lucide-react'
import { Dialog as DialogPrimitive } from 'radix-ui'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { TitleRef } from '@/api/discover'
import { Ambient } from '@/components/Ambient'
import { AlbumDetail, ArtistDetail, LabelDetail } from '@/components/detail/MusicDetail'
import { PodcastDetail } from '@/components/detail/PodcastDetail'
import { NotFound } from '@/components/detail/states'
import { TitleDetail } from '@/components/detail/TitleDetail'
import { DESKTOP } from '@/components/shell/useSidebar'
import { forgetFlownCover } from '@/lib/coverMorph'
import { type DetailStage, DetailStageContext } from '@/lib/detailStage'
import { matchesMedia } from '@/lib/media'
import { focusElement, useReturnFocus } from '@/lib/returnFocus'
import { titleRefParam } from '@/lib/seasons'
import { useTitleSheet } from '@/lib/useTitleSheet'
import { cn } from '@/lib/utils'

/*
 * The detail overlay (A7): one modal dialog for movies, series, albums, artists, labels and podcasts, opened by
 * `?title=<kind>-<id>` over whatever page is showing. Back or Esc closes it and focus goes back to
 * the poster that opened it (the page heading after a deep link). Below 1024 px it fills the
 * screen. The page underneath keeps its scroll and lanes.
 */

/** Renders the detail overlay for whatever `?title=` names (member shell). */
export function DetailViewHost() {
  const { ref, raw, close } = useTitleSheet()
  return <DetailView titleRef={ref} open={raw !== null} onClose={close} />
}

export function DetailView({
  titleRef,
  open,
  onClose,
}: {
  /** What `?title=` names; null when it names nothing valid ("not found"). */
  titleRef: TitleRef | null
  open: boolean
  onClose: () => void
}) {
  const { t } = useTranslation('common')
  const focus = useReturnFocus()
  const [ambient, setAmbient] = useState<string | null>(null)
  const [memory] = useState(() => new Map<string, unknown>())
  // A stable stage: the host hands a new `onClose` each render, the views only need to call it.
  const closeRef = useRef(onClose)
  useEffect(() => {
    closeRef.current = onClose
  }, [onClose])
  const [stage] = useState<DetailStage>(() => ({
    setAmbient,
    memory,
    close: () => closeRef.current(),
  }))
  // The opener is taken before any effect of the view runs: with cached data the tabs take
  // focus in their own effect, Radix then sees focus inside and never calls `onOpenAutoFocus`.
  const { capture } = focus
  useLayoutEffect(() => {
    if (open) capture()
  }, [open, capture])
  // Nothing of a closed overlay lingers into the next one.
  useEffect(() => {
    if (open) return
    memory.clear()
    forgetFlownCover()
  }, [open, memory])

  return (
    <DialogPrimitive.Root open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="detail-overlay fixed inset-0 z-50 isolate bg-night-0/85">
          <Ambient src={ambient} className="inset-0" />
        </DialogPrimitive.Overlay>
        <DialogPrimitive.Content
          aria-describedby={undefined}
          // Focus starts on the dialog; once the tabs are there the first one takes it (A7). On
          // phones the view stays at its top, also where the tabs are further down (landscape).
          onOpenAutoFocus={(event) => {
            event.preventDefault()
            const dialog = event.currentTarget
            if (!(dialog instanceof HTMLElement)) return
            // Cached data: the tabs are already there.
            const tab = dialog.querySelector<HTMLElement>('[role="tab"][data-state="active"]')
            focusElement(tab ?? dialog, { quiet: !matchesMedia(DESKTOP) })
          }}
          onCloseAutoFocus={focus.onCloseAutoFocus}
          className={cn(
            'group/detail detail-dialog fixed inset-0 z-50 overflow-y-auto overscroll-contain bg-night-1 outline-none',
            // It never moves sideways; rows inside it do.
            'max-lg:overflow-x-hidden',
            // The upper edge is a border: the view scrolls away there, not below the clock.
            'border-t-(length:--safe-top) border-transparent',
            // From 1024 px it touches no edge, so nothing in it has to keep clear of one.
            '*:gutter-5 sm:*:gutter-10 lg:*:safe-none',
            'lg:top-safe-6 lg:right-safe-6 lg:bottom-safe-6 lg:left-safe-6 lg:mx-auto lg:max-w-[70rem] lg:rounded-panel lg:border lg:border-line',
          )}
        >
          <DetailStageContext.Provider value={stage}>
            {/* Sticky, so the way out stays in reach however far the view scrolls; it scrolls along
                while a trailer plays, since nothing may cover YouTube's player. */}
            <div className="sticky top-0 z-30 h-0 group-has-data-[player-place=open]/detail:relative">
              <DialogPrimitive.Close className="glass over-image absolute top-3 right-safe-5 grid size-11 cursor-pointer place-items-center rounded-full transition-colors duration-(--dur-1) lg:top-4 lg:right-10 lg:bg-night-0/85 lg:text-text-2 lg:hover:text-text">
                <XIcon aria-hidden className="size-5" />
                <span className="sr-only">{t('actions.close')}</span>
              </DialogPrimitive.Close>
            </div>
            {titleRef ? (
              <DetailBody key={titleRefParam(titleRef)} titleRef={titleRef} />
            ) : (
              <NotFound />
            )}
          </DetailStageContext.Provider>
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  )
}

function DetailBody({ titleRef }: { titleRef: TitleRef }) {
  switch (titleRef.kind) {
    case 'album':
      return <AlbumDetail id={titleRef.id} />
    case 'artist':
      return <ArtistDetail id={titleRef.id} />
    case 'label':
      return <LabelDetail id={titleRef.id} />
    case 'podcast':
      return <PodcastDetail id={titleRef.id} />
    default:
      return <TitleDetail titleRef={titleRef} />
  }
}

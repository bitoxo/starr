import { ExternalLinkIcon, PlayIcon, SquareIcon } from 'lucide-react'
import { type ReactNode, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { TitleDetails } from '@/api/discover'
import { Button } from '@/components/ui/button'

type Trailer = NonNullable<TitleDetails['trailer']>

/** The look of the dialog's close button, for what stands beside it. */
const PILL =
  'glass over-image inline-flex h-11 cursor-pointer items-center gap-2 rounded-full px-4 text-sm font-medium whitespace-nowrap text-text transition-colors duration-(--dur-1) max-sm:gap-1.5 max-sm:px-3 lg:bg-night-0/85 lg:hover:bg-night-0'

/**
 * The trailer's place in the header's bar. Where trailers play here, one button starts and ends
 * it (it stays, so focus does too), with the video's page on YouTube beside it meanwhile: YouTube
 * refuses some videos on other sites. Otherwise it is a link to that page.
 */
export function TrailerBar({
  trailer,
  playing,
  onToggle,
}: {
  trailer: Trailer
  playing: boolean
  onToggle: () => void
}) {
  const { t } = useTranslation(['member', 'common'])
  if (!trailer.playsHere) {
    return (
      <YouTubeLink trailer={trailer}>
        <PlayIcon aria-hidden className="size-4 fill-current" />
        {t('trailer.play')}{' '}
        <span className="font-normal lg:text-text-2">{t('common:youtube.name')}</span>
      </YouTubeLink>
    )
  }
  return (
    <>
      {playing && <YouTubeLink trailer={trailer}>{t('common:youtube.name')}</YouTubeLink>}
      <button type="button" onClick={onToggle} className={PILL}>
        {playing ? (
          <>
            <SquareIcon aria-hidden className="size-3.5 fill-current" />
            {t('trailer.end')}
          </>
        ) : (
          <>
            <PlayIcon aria-hidden className="size-4 fill-current" />
            {t('trailer.play')}{' '}
            <span className="font-normal lg:text-text-2">{t('common:youtube.name')}</span>
          </>
        )}
      </button>
    </>
  )
}

function YouTubeLink({ trailer, children }: { trailer: Trailer; children: ReactNode }) {
  const { t } = useTranslation('member')
  return (
    <a
      href={trailer.url}
      target="_blank"
      rel="noopener noreferrer"
      title={t('trailer.linkHint')}
      className={PILL}
    >
      {children}
      <ExternalLinkIcon aria-hidden className="size-4 lg:text-text-2" />
    </a>
  )
}

/**
 * YouTube's player. It exists only while the trailer plays: nothing is loaded from YouTube before,
 * and taking the frame away ends it. Nothing may cover it (YouTube's rules).
 */
export function TrailerPlayer({ trailer, title }: { trailer: Trailer; title: string }) {
  const { t } = useTranslation(['member', 'common'])
  const blocked = useFrameBlocked()
  return (
    <div className="size-full overflow-hidden bg-night-0 shadow-[0_12px_28px_rgb(0_0_0/0.45)] motion-safe:animate-[detail-fade-in_var(--dur-3)_var(--ease-out)_both] lg:rounded-card">
      {blocked ? (
        <div
          role="alert"
          className="flex size-full flex-col items-center justify-center gap-4 px-6 text-center"
        >
          <p className="max-w-prose text-base text-text-2">{t('trailer.reloadHint')}</p>
          <Button onClick={() => window.location.reload()}>{t('common:actions.reload')}</Button>
        </div>
      ) : (
        <iframe
          src={`https://www.youtube-nocookie.com/embed/${trailer.key}?autoplay=1&playsinline=1&rel=0`}
          title={t('trailer.frame', { title })}
          allow="autoplay; encrypted-media; fullscreen; picture-in-picture"
          // YouTube refuses to play without knowing the site; the page's own policy tells it nothing.
          referrerPolicy="strict-origin-when-cross-origin"
          className="size-full border-0"
        />
      )}
    </div>
  )
}

/**
 * Whether the browser refused the frame: a page keeps the security policy it was loaded with, so
 * one opened before an admin turned trailers on allows the player only after a reload.
 */
function useFrameBlocked() {
  const [blocked, setBlocked] = useState(false)
  useEffect(() => {
    const onViolation = (event: SecurityPolicyViolationEvent) => {
      if (event.effectiveDirective === 'frame-src') setBlocked(true)
    }
    document.addEventListener('securitypolicyviolation', onViolation)
    return () => document.removeEventListener('securitypolicyviolation', onViolation)
  }, [])
  return blocked
}

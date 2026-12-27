import {
  ChevronRightIcon,
  CirclePlusIcon,
  type LucideIcon,
  PlayIcon,
  RepeatIcon,
} from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { toast } from 'sonner'

import type { DiscoverCategory } from '@/api/discover'
import { useApiErrorMessage } from '@/api/errors'
import { useFollows } from '@/api/follows'
import { useDismissWelcome } from '@/api/me'
import { useSession } from '@/auth/session'
import { FOCUS_SEARCH, isBrowseCategory } from '@/components/shell/nav'
import { Skeleton } from '@/components/Skeleton'
import { Button } from '@/components/ui/button'
import { formatOrList } from '@/lib/format'
import { firstHeading, focusElement } from '@/lib/returnFocus'

/**
 * What Starr does for a new member, on Discover until they dismiss it: a line per main action (what
 * they follow, what they can request, where to play it) for the categories they can browse. The
 * server remembers the dismissal, so it stays away on every device.
 */
export function WelcomeCard({ categories }: { categories: DiscoverCategory[] }) {
  const { t } = useTranslation('member')
  const welcome = useSession().me?.welcome === true
  const dismiss = useDismissWelcome()
  const errorMessage = useApiErrorMessage()
  if (!welcome) return null
  return (
    <section
      aria-labelledby="welcome-heading"
      className="rounded-card border border-line bg-night-1 p-5 max-sm:pb-2 lg:grid lg:grid-cols-[13rem_minmax(0,1fr)] lg:gap-8 lg:px-6"
    >
      <div className="flex items-center justify-between gap-4 max-lg:mb-4 lg:flex-col lg:items-start lg:justify-center">
        <h2 id="welcome-heading" className="type-display text-xl font-bold text-text">
          {t('welcome.title')}
        </h2>
        <Button
          size="sm"
          onClick={() => {
            // The button goes with the card; the view stays where it is.
            const heading = firstHeading()
            if (heading) focusElement(heading, { quiet: true })
            dismiss.mutate(undefined, { onError: (error) => toast.error(errorMessage(error)) })
          }}
        >
          {t('welcome.dismiss')}
        </Button>
      </div>
      <WelcomeLines categories={categories} />
    </section>
  )
}

function WelcomeLines({ categories }: { categories: DiscoverCategory[] }) {
  const { t } = useTranslation('member')
  const follows = useFollows()
  const has = (name: string) => categories.some((c) => c.category === name)
  // Following and requesting only where requests can be made.
  const open = categories.filter((c) => c.requestable).map((c) => c.category as string)
  const requestable = open.filter(isBrowseCategory)
  const count = (kind: 'artist' | 'series') =>
    follows.data?.filter((f) => f.kind === kind).length ?? 0
  const artists = count('artist')
  const series = count('series')
  const video = has('movies') || has('series')
  const audio = has('music') || has('podcasts')
  const app = video ? (audio ? 'both' : 'watch') : has('music') ? 'music' : 'podcasts'
  return (
    <ul className="divide-y divide-line">
      {requestable.includes('music') && (
        <Line
          icon={RepeatIcon}
          pending={follows.isPending}
          text={artists > 0 ? t('welcome.artists', { count: artists }) : t('welcome.artistsNone')}
          to={artists > 0 ? '/discover/music' : '/search?category=music'}
          link={artists > 0 ? t('category.yourArtists') : t('welcome.findArtists')}
        />
      )}
      {requestable.includes('series') && (
        <Line
          icon={RepeatIcon}
          pending={follows.isPending}
          text={series > 0 ? t('welcome.series', { count: series }) : t('welcome.seriesNone')}
          to="/discover/series"
          link={t('welcome.browseSeries')}
        />
      )}
      {requestable.length > 0 && (
        <Line
          icon={CirclePlusIcon}
          text={t('welcome.request', {
            things: formatOrList(requestable.map((c) => t(`welcome.things.${c}`))),
          })}
          to="/search"
          link={t('welcome.search')}
        />
      )}
      <Line
        icon={PlayIcon}
        text={t(`welcome.apps.${app}`)}
        to="/services"
        link={t('services.title')}
      />
    </ul>
  )
}

/** One action: what it is, and where to go for it. `pending`: its text is not known yet. */
function Line({
  icon: Icon,
  text,
  to,
  link,
  pending = false,
}: {
  icon: LucideIcon
  text: string
  to: string
  link: string
  pending?: boolean
}) {
  const { t } = useTranslation('common')
  return (
    <li className="grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-3 py-2.5 first:pt-0 last:pb-0 max-sm:pb-0 sm:grid-cols-[auto_minmax(0,1fr)_auto]">
      <Icon aria-hidden className="size-4 text-text-3" strokeWidth={1.75} />
      {pending ? (
        <span aria-busy className="col-span-full col-start-2">
          <span className="sr-only">{t('status.loading')}</span>
          <Skeleton className="h-6 w-72 max-w-full" />
        </span>
      ) : (
        <>
          <p className="text-base text-text">{text}</p>
          <Link
            to={to}
            // As the search button does: straight into the field.
            state={to.startsWith('/search') ? FOCUS_SEARCH : undefined}
            className="inline-flex min-h-6 items-center gap-1 justify-self-start rounded-control text-sm text-text-2 underline-offset-4 transition-colors hover:text-text hover:underline max-lg:min-h-11 max-sm:col-start-2"
          >
            {link}
            <ChevronRightIcon aria-hidden className="size-3.5" />
          </Link>
        </>
      )}
    </li>
  )
}

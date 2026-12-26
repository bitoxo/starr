import { CheckIcon } from 'lucide-react'
import { memo, useId, useRef } from 'react'
import { useTranslation } from 'react-i18next'

import type { ArtistCandidate, ArtistPick, HeardArtist } from '@/api/heardArtists'
import { Disclosure } from '@/components/Disclosure'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { canTick } from '@/lib/followArtists'
import { formatRegion } from '@/lib/format'

import { useListened } from './useListened'

const TYPES = ['person', 'group', 'orchestra', 'choir', 'character'] as const

/** One of the member's artists: a tick, how long they were heard, and who it is where unclear. */
export const ArtistRow = memo(function ArtistRow({
  artist,
  ticked,
  sameAs,
  searching,
  asking,
  picked,
  onToggle,
  onAsk,
  onPick,
}: {
  artist: HeardArtist
  ticked: boolean
  /** The name this artist already has further up. */
  sameAs?: string
  searching: boolean
  /** The choice of who it is stands open. */
  asking: boolean
  /** Said on this page who it is, out of these: the list no longer brings them. */
  picked?: ArtistCandidate[]
  onToggle: (name: string) => void
  onAsk: (name: string, open: boolean) => void
  onPick: (pick: Omit<ArtistPick, 'wasTicked'>, offered: ArtistCandidate[]) => void
}) {
  const { t } = useTranslation('member')
  const listened = useListened()
  const id = useId()
  const chooser = useRef<HTMLButtonElement>(null)
  const { name, state, following } = artist
  const candidates = artist.candidates.length > 0 ? artist.candidates : (picked ?? [])
  const able = canTick(artist)
  const unclear = state === 'choose'
  const hasChoice = candidates.length > 0 && !following

  const chooserText = t(unclear ? 'followArtists.choose.button' : 'followArtists.choose.change')

  const pick = (mbid: string | null) => {
    chooser.current?.focus({ preventScroll: true })
    onPick({ name, mbid, again: state === 'matched' }, candidates)
  }

  const status = following
    ? null
    : state === 'open'
      ? t(searching ? 'followArtists.state.searching' : 'followArtists.state.open')
      : state === 'notFound' || state === 'dismissed'
        ? t(`followArtists.state.${state}`)
        : null
  return (
    <li className="border-b border-line">
      <div className="flex min-h-16 items-center gap-3">
        <label
          className={
            able
              ? 'flex min-w-0 flex-1 cursor-pointer items-center gap-3.5 self-stretch py-2'
              : 'flex min-w-0 flex-1 items-center gap-3.5 self-stretch py-2'
          }
        >
          <Checkbox
            checked={following || ticked}
            disabled={!able}
            onCheckedChange={() => onToggle(name)}
            aria-labelledby={`${id}-name`}
            aria-describedby={`${id}-heard ${id}-status`}
            // Clear of the bar at the bottom when the keyboard comes here.
            className="scroll-mt-24 scroll-mb-60"
          />
          <span className="flex min-w-0 flex-col">
            <span
              id={`${id}-name`}
              className={
                able || following
                  ? 'text-base font-medium break-words text-text'
                  : 'text-base font-medium break-words text-text-2'
              }
            >
              {name}
            </span>
            <span id={`${id}-heard`} className="truncate text-sm text-text-3">
              {listened(artist.msHeard)}
              {sameAs !== undefined && ` · ${t('followArtists.sameAs', { name: sameAs })}`}
            </span>
          </span>
        </label>
        <span id={`${id}-status`} className="shrink-0 text-sm text-text-3 empty:hidden">
          {following ? (
            <span className="flex items-center gap-1.5 text-text-2">
              <CheckIcon aria-hidden className="size-4" />
              {t('follows.following')}
            </span>
          ) : (
            status
          )}
        </span>
        {hasChoice && (
          <Button
            ref={chooser}
            size="sm"
            variant={unclear ? 'secondary' : 'ghost'}
            aria-expanded={asking}
            aria-label={`${chooserText} ${name}`}
            onClick={() => onAsk(name, !asking)}
          >
            {chooserText}
          </Button>
        )}
      </div>
      <Disclosure open={hasChoice && asking}>
        <div
          role="group"
          data-choice={name}
          aria-label={t('followArtists.choose.label', { name })}
          className="flex flex-col gap-2 pb-4 sm:pl-7.5"
        >
          {candidates.map((candidate) => (
            <button
              key={candidate.mbid}
              type="button"
              onClick={() => pick(candidate.mbid)}
              className="flex min-h-11 cursor-pointer scroll-mt-24 scroll-mb-60 flex-col rounded-card border border-line bg-night-1 px-4 py-2.5 text-left transition-colors hover:border-text-3"
            >
              <span className="text-base font-semibold text-text">{candidate.name}</span>{' '}
              <Words candidate={candidate} />
            </button>
          ))}
          {state !== 'dismissed' && (
            <Button variant="ghost" size="sm" className="self-start" onClick={() => pick(null)}>
              {t('followArtists.choose.none')}
            </Button>
          )}
        </div>
      </Disclosure>
    </li>
  )
})

/** What tells an artist from others of the same name: "German pop singer · Germany · Person". */
function Words({ candidate }: { candidate: ArtistCandidate }) {
  const { t } = useTranslation('member')
  const type = TYPES.find((one) => one === candidate.type?.toLowerCase())
  const words = [
    candidate.disambiguation,
    // Codes that start with X are no countries ("worldwide").
    candidate.country && !candidate.country.startsWith('X') && formatRegion(candidate.country),
    type && t(`followArtists.type.${type}`),
  ].filter(Boolean)
  return (
    <span className="text-sm text-text-2">
      {words.length > 0 ? words.join(' · ') : t('followArtists.choose.noWords')}
    </span>
  )
}

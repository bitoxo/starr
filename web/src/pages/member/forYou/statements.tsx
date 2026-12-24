import { EllipsisIcon } from 'lucide-react'
import { useId } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useApiErrorMessage } from '@/api/errors'
import type { MixTrack } from '@/api/mixes'
import {
  type MixArtist,
  type MixStatement,
  type MixStatementKind,
  useMixStatements,
  useStateAboutArtist,
  useTakeBackStatement,
} from '@/api/mixStatements'
import { QueryError } from '@/components/QueryError'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { formatLongDayMonth } from '@/lib/format'
import { useFocusNextOnRemoval } from '@/lib/returnFocus'
import { showUndoToast } from '@/lib/undo'

import { focusHeading, useFailed } from './parts'

const KINDS: MixStatementKind[] = ['notThisArtist', 'phase']

/** Says something about an artist, then what that means, with undo. Outlives the track's row. */
export function useTellMixes() {
  const { t } = useTranslation('member')
  const { mutateAsync: state } = useStateAboutArtist()
  const { mutateAsync: takeBack } = useTakeBackStatement()
  const failed = useFailed()
  return (kind: MixStatementKind, track: MixTrack, artist: MixArtist) => {
    const { name } = artist
    state({ kind, track, artist }).then(({ statement, isNew }) => {
      const message = t(`forYou.tell.${kind}.done`, { artist: name })
      // Said before: undo would take back what was said then.
      if (!isNew) return void toast(message)
      showUndoToast({
        message,
        onUndo: () => {
          // The button goes with its toast.
          focusHeading()
          takeBack(statement).then(
            () =>
              void toast(t(`forYou.tell.${kind}.undone`, { artist: name }), {
                id: `mix-statement-${statement.id}`,
              }),
            failed,
          )
        },
      })
    }, failed)
  }
}

/** What the member can tell their mixes at a track. With several artists on it, about each one. */
export function TrackMenu({
  track,
  onTell,
  className,
}: {
  track: MixTrack
  onTell: (kind: MixStatementKind, artist: MixArtist) => void
  className?: string
}) {
  const { t } = useTranslation('member')
  const id = useId()
  const [only, ...others] = track.artists
  if (!only) return null
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          size="icon"
          aria-label={t('forYou.tell.label', { title: track.title })}
          className={className}
        >
          <EllipsisIcon aria-hidden strokeWidth={1.75} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        align="end"
        collisionPadding={8}
        className="max-h-(--radix-dropdown-menu-content-available-height) w-80 max-w-[calc(100vw-1rem)] overflow-y-auto"
      >
        {KINDS.map((kind) =>
          others.length === 0 ? (
            <DropdownMenuItem
              key={kind}
              className="flex-col items-start gap-0.5"
              onSelect={() => onTell(kind, only)}
            >
              <span className="font-medium text-text">{t(`forYou.tell.${kind}.title`)}</span>
              <span className="text-sm">
                {t(`forYou.tell.${kind}.text`, { artist: only.name })}
              </span>
            </DropdownMenuItem>
          ) : (
            <DropdownMenuGroup key={kind} aria-labelledby={`${id}-${kind}`}>
              <DropdownMenuLabel
                id={`${id}-${kind}`}
                className="flex flex-col gap-0.5 pb-1 text-text-2"
              >
                <span className="text-base font-medium text-text">
                  {t(`forYou.tell.${kind}.title`)}
                </span>
                {t(`forYou.tell.${kind}.which`)}
              </DropdownMenuLabel>
              {track.artists.map((artist) => (
                <DropdownMenuItem
                  key={artist.id}
                  className="pl-5 break-words text-text max-lg:min-h-11"
                  onSelect={() => onTell(kind, artist)}
                >
                  <span className="min-w-0">{artist.name}</span>
                </DropdownMenuItem>
              ))}
            </DropdownMenuGroup>
          ),
        )}
        <DropdownMenuSeparator />
        <DropdownMenuLabel className="text-text-2">{t('forYou.tell.stays')}</DropdownMenuLabel>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** What the member told their mixes and can take back; nothing while there is nothing. */
export function Statements() {
  const { t } = useTranslation('member')
  const errorMessage = useApiErrorMessage()
  const { data, error, refetch } = useMixStatements()
  // One the server has not confirmed yet cannot be taken back.
  const said = data?.filter(({ id }) => id > 0) ?? []
  const failed = !data && error
  if (said.length === 0 && !failed) return null
  return (
    <section aria-labelledby="mixes-told" className="flex flex-col gap-4.5">
      <div className="flex flex-wrap items-baseline gap-x-3.5 gap-y-1">
        <h2 id="mixes-told" className="type-display text-2xl font-bold text-text">
          {t('forYou.told.title')}
        </h2>
        <p className="text-base text-text-2">{t('forYou.told.text')}</p>
      </div>
      {failed ? (
        <QueryError message={errorMessage(failed)} onRetry={() => void refetch()} />
      ) : (
        <ul className="border-b border-line">
          {said.map((statement) => (
            <Line key={statement.id} statement={statement} />
          ))}
        </ul>
      )}
    </section>
  )
}

function Line({ statement }: { statement: MixStatement }) {
  const { t } = useTranslation('member')
  const { mutateAsync: takeBack } = useTakeBackStatement()
  const failed = useFailed()
  const { ref, arm } = useFocusNextOnRemoval<HTMLLIElement>()
  const { kind, artist, statedAt } = statement
  return (
    <li ref={ref} className="flex items-center justify-between gap-4 border-t border-line py-3">
      <span className="flex min-w-0 flex-col">
        <span className="text-base font-semibold break-words text-text">{artist.name}</span>
        <span className="text-sm text-text-2">
          {t(`forYou.told.${kind}`, { when: formatLongDayMonth(statedAt) })}
        </span>
      </span>
      <Button
        size="sm"
        aria-label={t('forYou.told.takeBackLabel', {
          what: t(`forYou.tell.${kind}.title`),
          artist: artist.name,
        })}
        onClick={() => {
          arm()
          takeBack(statement).catch(failed)
        }}
      >
        {t('forYou.told.takeBack')}
      </Button>
    </li>
  )
}

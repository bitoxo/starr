import { ExternalLinkIcon } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { type AlbumMatch, useDecideMatch } from '@/api/albumMatches'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { Button } from '@/components/ui/button'
import { showUndoToast } from '@/lib/undo'
import { focusElement } from '@/lib/returnFocus'
import { cn } from '@/lib/utils'

import { useActionError } from './useActionError'

/** So many are shown until the admin asks for all. */
const IN_ROW = 3

type Side = Pick<AlbumMatch['listed'], 'artist' | 'title' | 'year' | 'tracks'>

/** One of the two albums: what it is called, its year and its tracks. */
function AlbumSide({
  label,
  album,
  types,
  link,
  differs,
}: {
  label: string
  album: Side
  /** "Live", where the title need not say so. */
  types?: string
  link?: string | null
  differs: AlbumMatch['differences']
}) {
  const { t } = useTranslation(['admin', 'member'])
  const mark = (what: AlbumMatch['differences'][number]) => differs.includes(what) && 'text-warn'
  return (
    <div className="flex min-w-0 flex-col leading-tight">
      <dt className="text-sm text-text-3">{label}</dt>
      <dd className="flex min-w-0 flex-col">
        {link ? (
          <a
            href={link}
            target="_blank"
            rel="noopener noreferrer"
            aria-label={t('albums.musicbrainzLabel', { title: album.title })}
            className={cn(
              'relative inline-flex max-w-full items-center gap-1.5 self-start rounded-control font-semibold break-words text-text underline decoration-text-3 underline-offset-4 transition-colors after:absolute after:inset-x-0 after:-inset-y-3 hover:decoration-text',
              mark('version'),
            )}
          >
            {album.title}
            <ExternalLinkIcon aria-hidden className="size-3.5 shrink-0 text-text-3" />
          </a>
        ) : (
          <span className={cn('font-semibold break-words text-text', mark('version'))}>
            {album.title}
          </span>
        )}
        <span className="text-sm text-text-2">
          {[album.artist, types].filter(Boolean).join(' · ')}
        </span>
        <span className="type-data text-sm text-text-2">
          <span className={cn(mark('year'))}>{album.year ?? t('inbox.matches.noYear')}</span>
          {' · '}
          <span className={cn(mark('tracks'))}>
            {album.tracks == null
              ? t('inbox.matches.noTracks')
              : t('member:music.tracks', { count: album.tracks })}
          </span>
        </span>
      </dd>
    </div>
  )
}

/**
 * Ordered albums beside albums of a music server that may be them, or were and are gone: both
 * sides, in what they differ, and what the admin says to it.
 */
export function AlbumMatches({
  matches,
  primary = false,
  onSettled,
}: {
  matches: AlbumMatch[]
  /** The opened request asks about a single one: its confirmation is the gold action there. */
  primary?: boolean
  /** The last one was decided. */
  onSettled: () => void
}) {
  const { t } = useTranslation(['admin', 'member'])
  const decide = useDecideMatch()
  const errorMessage = useApiErrorMessage()
  const { error, clear, fail } = useActionError()
  const { variables: sent } = decide
  const [all, setAll] = useState(false)
  const list = useRef<HTMLUListElement>(null)
  // The button goes: on to the first of those it brought.
  useEffect(() => {
    const first = all && list.current?.children[IN_ROW]
    if (first instanceof HTMLElement) focusElement(first)
  }, [all])
  const shown = all ? matches : matches.slice(0, IN_ROW)

  const run = async (match: AlbumMatch, decision: 'confirm' | 'refuse') => {
    if (decide.isPending) return
    clear()
    try {
      await decide.mutateAsync({ id: match.id, decision })
    } catch (e) {
      fail(e, match.ordered.title)
      return
    }
    const message = t(`inbox.matches.${match.state}.${decision}Done`, {
      title: match.ordered.title,
    })
    if (match.state === 'suggested' && decision === 'refuse') {
      showUndoToast({
        message,
        onUndo: () =>
          void decide
            .mutateAsync({ id: match.id, decision: 'unrefuse' })
            .catch((e: unknown) => toast.error(errorMessage(e))),
      })
    } else {
      toast(message)
    }
    // Confirming one settles all that were offered for the same order.
    const left = matches.filter((m) =>
      decision === 'confirm' ? m.orderId !== match.orderId : m.id !== match.id,
    )
    if (left.length === 0) onSettled()
  }

  return (
    <div className="flex basis-full flex-col gap-2">
      <ul ref={list} className="flex flex-col gap-2">
        {shown.map((match) => {
          const { id, state, ordered, listed, differences } = match
          const busy = (decision: string) =>
            decide.isPending && sent?.id === id && sent.decision === decision
          return (
            <li
              key={id}
              className="flex flex-wrap items-center justify-between gap-x-4 gap-y-3 rounded-card outline-none border border-line px-3 py-3"
            >
              <div className="flex min-w-0 flex-1 basis-72 flex-col gap-2">
                <dl className="grid gap-x-6 gap-y-3 sm:grid-cols-2">
                  <AlbumSide
                    label={t('inbox.matches.ordered')}
                    album={ordered}
                    types={ordered.secondaryTypes
                      .map((s) => t(`member:music.secondary.${s}`))
                      .join(' · ')}
                    link={ordered.musicbrainzUrl}
                    differs={differences}
                  />
                  <AlbumSide
                    label={t(`inbox.matches.${state}.listed`, {
                      service: listed.service ?? t('albums.matched.removedServer'),
                    })}
                    album={listed}
                    differs={differences}
                  />
                </dl>
                <p className="text-sm text-text-2">
                  {state === 'vanished'
                    ? t(
                        listed.service
                          ? 'inbox.matches.vanished.why'
                          : 'inbox.matches.vanished.whyRemoved',
                      )
                    : differences.length > 0
                      ? t('inbox.matches.differs', {
                          what: differences
                            .map((d) => t(`inbox.matches.difference.${d}`))
                            .join(', '),
                        })
                      : t('inbox.matches.same')}
                </p>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                <ActionButton
                  size="sm"
                  variant={primary && matches.length === 1 ? 'primary' : 'secondary'}
                  busy={busy('confirm')}
                  blocked={decide.isPending}
                  aria-label={t(`inbox.matches.${state}.confirmLabel`, { title: listed.title })}
                  onClick={() => void run(match, 'confirm')}
                >
                  {t(`inbox.matches.${state}.confirm`)}
                </ActionButton>
                <ActionButton
                  size="sm"
                  variant="ghost"
                  busy={busy('refuse')}
                  blocked={decide.isPending}
                  aria-label={t(`inbox.matches.${state}.refuseLabel`, { title: listed.title })}
                  onClick={() => void run(match, 'refuse')}
                >
                  {t(`inbox.matches.${state}.refuse`)}
                </ActionButton>
              </div>
            </li>
          )
        })}
      </ul>
      {shown.length < matches.length && (
        <Button size="sm" variant="ghost" className="self-start" onClick={() => setAll(true)}>
          {t('inbox.matches.more', { count: matches.length - shown.length })}
        </Button>
      )}
      {error && (
        <p role="alert" className="text-sm text-bad">
          {error}
        </p>
      )}
    </div>
  )
}

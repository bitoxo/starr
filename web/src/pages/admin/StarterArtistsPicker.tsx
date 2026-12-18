import { PlusIcon, XIcon } from 'lucide-react'
import { useId, useRef, useState, type Ref } from 'react'
import { useTranslation } from 'react-i18next'

import { useApiErrorMessage } from '@/api/errors'
import { useArtistSearch } from '@/api/members'
import { FormField } from '@/components/FormField'
import {
  MAX_STARTER_ARTISTS,
  readStarterDraft,
  type StarterArtist,
  type StarterDraft,
} from '@/lib/starterArtists'
import { useDebounced } from '@/lib/useDebounced'
import { cn } from '@/lib/utils'

/** The name with what tells same-named artists apart. */
function labelOf({ name, disambiguation }: StarterArtist): string {
  return disambiguation ? `${name} (${disambiguation})` : (name ?? '')
}

/**
 * The artists the new member follows from the start: picked by search, or pasted as links or IDs.
 * Pasted lines stay in the text field, so they can be corrected there; they are not looked up.
 */
export function StarterArtistsPicker({
  value,
  onChange,
  pasteRef,
}: {
  value: StarterDraft
  onChange: (next: StarterDraft) => void
  /** The text field, for the form to focus while the draft can't be sent. */
  pasteRef?: Ref<HTMLTextAreaElement>
}) {
  const { t } = useTranslation('admin')
  const id = useId()
  const searchField = useRef<HTMLInputElement>(null)
  const hintId = `${id}-hint`
  const problemId = `${id}-problem`
  const { artists, invalid, ok } = readStarterDraft(value)
  const tooMany = artists.length > MAX_STARTER_ARTISTS

  return (
    <fieldset className="flex flex-col gap-3">
      <legend className="mb-1.5 text-sm font-medium text-text-2">
        {t('invitations.dialog.artists')}
      </legend>
      <p className="-mt-1 text-sm text-text-3">{t('invitations.dialog.artistsHint')}</p>
      <ArtistSearch
        inputRef={searchField}
        taken={new Set(artists.map((a) => a.id))}
        onPick={(artist) => onChange({ ...value, picked: [...value.picked, artist] })}
      />
      {value.picked.length > 0 && (
        <ul className="flex flex-wrap gap-2">
          {value.picked.map((artist) => (
            <li key={artist.id}>
              <button
                type="button"
                aria-label={t('invitations.dialog.artistRemove', { name: labelOf(artist) })}
                onClick={() => {
                  onChange({ ...value, picked: value.picked.filter((a) => a.id !== artist.id) })
                  // The button goes away with the artist.
                  searchField.current?.focus()
                }}
                className="inline-flex cursor-pointer items-center gap-1.5 rounded-full border border-line bg-night-1 px-3 py-1 text-left text-sm text-text transition-colors hover:border-text-3 max-lg:min-h-11"
              >
                <span>
                  {artist.name}
                  {artist.disambiguation && (
                    <span className="ml-1.5 text-text-3">{artist.disambiguation}</span>
                  )}
                </span>
                <XIcon aria-hidden className="size-3.5 shrink-0 text-text-3" />
              </button>
            </li>
          ))}
        </ul>
      )}
      <div className="flex flex-col gap-1.5">
        <label htmlFor={id} className="text-sm text-text">
          {t('invitations.dialog.artistPaste')}
        </label>
        <textarea
          ref={pasteRef}
          id={id}
          value={value.pasted}
          onChange={(e) => onChange({ ...value, pasted: e.target.value })}
          rows={4}
          spellCheck={false}
          autoCapitalize="none"
          autoComplete="off"
          aria-invalid={ok ? undefined : true}
          aria-describedby={ok ? hintId : problemId}
          className={cn(
            'w-full min-w-0 resize-y rounded-control border border-line bg-night-0 px-3 py-2 text-base text-text transition-colors outline-hidden',
            'hover:border-text-3 focus-visible:border-polaris focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-0 focus-visible:outline-polaris/40',
            // Focused by a refused submit: the message below comes into view with it.
            'scroll-mb-28 aria-invalid:border-bad',
          )}
        />
        {ok ? (
          <p id={hintId} className="text-sm text-text-3">
            {t('invitations.dialog.artistPasteHint')}
          </p>
        ) : (
          <div id={problemId} className="flex flex-col gap-1 text-sm text-bad">
            {invalid.length > 0 && (
              <p className="break-words whitespace-pre-line">
                {t('invitations.dialog.artistsInvalid', { count: invalid.length })}
                {`\n${invalid.join('\n')}`}
              </p>
            )}
            {tooMany && (
              <p>
                {t('invitations.dialog.artistsTooMany', {
                  count: artists.length,
                  max: MAX_STARTER_ARTISTS,
                })}
              </p>
            )}
          </div>
        )}
        {artists.length > 0 && !tooMany && (
          <p className="type-data text-sm text-text-2">
            {t('invitations.dialog.artistsCount', {
              count: artists.length,
              max: MAX_STARTER_ARTISTS,
            })}
          </p>
        )}
      </div>
    </fieldset>
  )
}

/** Search the music catalog's artists as the admin types; a hit adds itself. */
function ArtistSearch({
  inputRef,
  taken,
  onPick,
}: {
  inputRef: Ref<HTMLInputElement>
  taken: ReadonlySet<string>
  onPick: (artist: StarterArtist) => void
}) {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const [text, setText] = useState('')
  const query = useDebounced(text.trim(), 400)
  const search = useArtistSearch(query)
  const hits = query ? (search.data ?? []) : []

  return (
    <div className="flex flex-col gap-1.5">
      <FormField
        ref={inputRef}
        label={t('invitations.dialog.artistSearch')}
        type="search"
        value={text}
        maxLength={200}
        autoComplete="off"
        onChange={(e) => setText(e.target.value)}
        // Enter would send the invitation; the search runs by itself.
        onKeyDown={(e) => {
          if (e.key === 'Enter') e.preventDefault()
        }}
      />
      <p role="status" className="text-sm text-text-3 empty:hidden">
        {query && search.isFetching
          ? t('invitations.dialog.artistSearching')
          : query && search.isSuccess && hits.length === 0
            ? t('invitations.dialog.artistNoHits')
            : null}
      </p>
      {query && search.isError && (
        <p role="alert" className="text-sm text-bad">
          {errorMessage(search.error)}
        </p>
      )}
      {hits.length > 0 && (
        <ul className="flex max-h-60 flex-col divide-y divide-line overflow-y-auto rounded-card border border-line">
          {hits.map((hit) => {
            const artist = {
              id: hit.id,
              name: hit.name,
              disambiguation: hit.disambiguation ?? undefined,
            }
            const added = taken.has(hit.id)
            return (
              <li key={hit.id}>
                <button
                  type="button"
                  aria-label={t(
                    added ? 'invitations.dialog.artistAdded' : 'invitations.dialog.artistAdd',
                    { name: labelOf(artist) },
                  )}
                  aria-disabled={added || undefined}
                  onClick={() => {
                    if (!added) onPick(artist)
                  }}
                  className="flex w-full cursor-pointer items-center gap-3 px-3 py-2 text-left transition-colors hover:bg-night-1 focus-visible:-outline-offset-2 aria-disabled:cursor-default aria-disabled:opacity-60 max-lg:min-h-11"
                >
                  <span className="min-w-0 flex-1 text-base text-text">
                    {hit.name}
                    {hit.disambiguation && (
                      <span className="ml-2 text-sm text-text-3">{hit.disambiguation}</span>
                    )}
                  </span>
                  {added ? (
                    <span className="text-sm text-text-3">
                      {t('invitations.dialog.artistAddedShort')}
                    </span>
                  ) : (
                    <PlusIcon aria-hidden className="size-4 shrink-0 text-text-3" />
                  )}
                </button>
              </li>
            )
          })}
        </ul>
      )}
    </div>
  )
}

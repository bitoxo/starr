import { Fragment, useEffect, useEffectEvent, useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { errorCode, useApiErrorMessage } from '@/api/errors'
import {
  type PossibleEdition,
  useAlbumEditions,
  useChooseOtherEdition,
  useLookForEditions,
} from '@/api/sorting'
import { ActionButton } from '@/components/ActionButton'
import { Spinner } from '@/components/Spinner'
import { Button } from '@/components/ui/button'
import {
  DialogBody,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { formatAndList, formatDay, formatRegion } from '@/lib/format'

import { Choice, EffectBox } from './parts'
import { useDecisionText, useNames } from './text'

/** Names of tracks and files shown before "and 3 more". */
const SHOWN = 5

/**
 * Which edition the files are: only the sorter can say which come into question, so it is asked
 * first, and the admin chooses from its answer. An answer for files that have changed since does
 * not count; it is asked again.
 */
export function ChooseEdition({
  id,
  title,
  run,
  onBack,
  onDone,
}: {
  id: number
  title: string
  run: string
  onBack: () => void
  onDone: () => void
}) {
  const { t } = useTranslation(['admin', 'common', 'member'])
  const errorMessage = useApiErrorMessage()
  const text = useDecisionText()
  const answer = useAlbumEditions(id, true)
  const look = useLookForEditions()
  const choose = useChooseOtherEdition()
  const [chosen, setChosen] = useState<string | null>(null)
  const name = useId()
  const effectsId = useId()
  // An answer about other files is none.
  const found = answer.data?.run === run ? answer.data : undefined
  const state = found?.state ?? (answer.data ? 'none' : undefined)

  const ask = () => {
    choose.reset()
    look.mutate({ id, run })
  }
  const askFirst = useEffectEvent(ask)
  // Nobody asked about these files yet.
  useEffect(() => {
    if (state === 'none') askFirst()
  }, [state, run])

  const option = found?.editions.find((e) => e.edition.id === chosen && !e.current)
  const others = found?.editions.some((e) => !e.current)
  const error = choose.error ?? look.error ?? answer.error
  const failed = error && errorMessage(error)
  const looking = !failed && state !== 'known' && state !== 'refused'

  const confirm = () => {
    if (!option || choose.isPending) return
    choose.mutate(
      { id, run, edition: option.edition.id },
      {
        onSuccess: () => {
          toast(t('decisions.editions.done', { title }))
          onDone()
        },
        onError: (e) => {
          if (errorCode(e) === 'acquisitions.edition_not_offered') setChosen(null)
        },
      },
    )
  }

  return (
    <form
      noValidate
      className="flex flex-col gap-5"
      onSubmit={(e) => {
        e.preventDefault()
        confirm()
      }}
    >
      <DialogHeader>
        <DialogTitle>{t('decisions.editions.title', { title })}</DialogTitle>
        <DialogDescription>{t('decisions.editions.description')}</DialogDescription>
      </DialogHeader>
      <DialogBody>
        <div role="status" className="empty:hidden">
          {looking && (
            <div className="flex items-start gap-3 text-sm text-text-2">
              <Spinner className="mt-0.5 size-4 shrink-0" />
              <span className="flex flex-col gap-1">
                <span>{t('decisions.editions.looking')}</span>
                <span className="text-text-3">{t('decisions.editions.lookingLater')}</span>
              </span>
            </div>
          )}
          {state === 'refused' && (
            <p className="text-sm text-text">
              {t('decisions.editions.refused', { why: text.refusal(found?.code) })}
            </p>
          )}
          {state === 'known' && !others && (
            <p className="text-sm text-text">{t('decisions.editions.none')}</p>
          )}
        </div>
        {state === 'known' && others && (
          <fieldset className="flex flex-col gap-2" disabled={choose.isPending}>
            <legend className="sr-only">{t('decisions.why.editions')}</legend>
            {!found?.editionsKnown && (
              <p className="mb-2 text-sm text-text-2">{t('decisions.editions.notKnown')}</p>
            )}
            {found?.editions.map((one) => (
              <Fragment key={one.edition.id}>
                <Choice
                  name={name}
                  checked={one.current ? false : one === option}
                  disabled={one.current}
                  describedBy={one === option ? effectsId : undefined}
                  onChange={() => {
                    setChosen(one.edition.id)
                    choose.reset()
                  }}
                  label={
                    <>
                      {one.edition.date || one.edition.title
                        ? text.edition({ date: one.edition.date, tracks: one.tracks })
                        : t('decisions.editions.unnamed', { id: one.edition.id.slice(0, 8) })}{' '}
                      {one.current && (
                        <span className="ml-1 text-sm font-normal text-text-2">
                          {t('decisions.editions.current')}
                        </span>
                      )}
                    </>
                  }
                >
                  <EditionFacts edition={one.edition} fit={one.fit} tracks={one.tracks} />
                </Choice>
                {one === option && <Outcome id={effectsId} of={one} until={found.until} />}
              </Fragment>
            ))}
          </fieldset>
        )}
        {failed && (
          <p role="alert" className="text-sm text-bad">
            {failed}
          </p>
        )}
      </DialogBody>
      <DialogFooter>
        <Button type="button" variant="ghost" onClick={onBack}>
          {t('decisions.editions.back')}
        </Button>
        {(state === 'refused' || failed) && !option && (
          <ActionButton type="button" busy={look.isPending} onClick={ask}>
            {t('decisions.editions.again')}
          </ActionButton>
        )}
        {state === 'known' && others && (
          <ActionButton type="submit" variant="primary" busy={choose.isPending} disabled={!option}>
            {t('decisions.editions.confirm')}
          </ActionButton>
        )}
      </DialogFooter>
    </form>
  )
}

/** What tells an edition from the others, and how much of it there is. */
export function EditionFacts({
  edition: { title, country, formats },
  fit,
  tracks,
}: Pick<PossibleEdition, 'edition' | 'fit' | 'tracks'>) {
  const { t } = useTranslation('admin')
  const media = [...new Set(formats)].join(' + ')
  return (
    <>
      {[title, country && formatRegion(country), media].filter(Boolean).join(' · ')}
      <span className="type-data block text-text-3">
        {t('decisions.why.fit', { fit, count: tracks })}
      </span>
    </>
  )
}

function Outcome({ id, of, until }: { id: string; of: PossibleEdition; until?: string | null }) {
  const { t } = useTranslation('admin')
  const names = useNames()
  const loses = of.lost
    .map((loss) => ({
      server: loss.server,
      what: [
        loss.starsAndCounts > 0 && t('decisions.editions.stars', { count: loss.starsAndCounts }),
        loss.playlistEntries > 0 &&
          t('decisions.editions.playlists', { count: loss.playlistEntries }),
        loss.albumStar && t('decisions.editions.albumStar'),
      ].filter((one) => one !== false),
    }))
    .filter((loss) => loss.what.length > 0)
  return (
    <EffectBox id={id} title={t('decisions.correct.consequences')}>
      <li>
        {of.missing.count > 0
          ? t('decisions.editions.missing', { names: names(of.missing, SHOWN) })
          : t('decisions.editions.nothingMissing')}
      </li>
      {of.left.count > 0 && (
        <li>{t('decisions.editions.left', { names: names(of.left, SHOWN) })}</li>
      )}
      {of.added > 0 && (
        <li>
          {t('decisions.editions.added', { count: of.added })}
          {until && ` ${t('decisions.editions.addedUntil', { day: formatDay(until) })}`}
        </li>
      )}
      {loses.map((loss) => (
        <li key={loss.server}>
          {t('decisions.editions.lost', { server: loss.server, what: formatAndList(loss.what) })}
        </li>
      ))}
      {loses.length === 0 && of.lost.length > 0 && <li>{t('decisions.editions.lostNothing')}</li>}
      <li>{t('decisions.editions.undo')}</li>
    </EffectBox>
  )
}

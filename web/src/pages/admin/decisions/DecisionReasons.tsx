import { ExternalLinkIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import type { DecidedEdition, SorterDecision, SorterDelivery } from '@/api/sorting'
import { Details } from '@/components/Disclosure'
import type { AlbumStory } from '@/lib/albumStory'
import { outcome } from '@/lib/albumStory'
import { formatDateTime, formatNumber, formatTrackLength } from '@/lib/format'

import { useDecisionText, useNames } from './text'

/*
 * What a decision rests on: for each delivery what came and from whom, and for each decision about
 * it what was compared. The newest delivery is on top.
 */
export function DecisionReasons({ story }: { story: AlbumStory }) {
  // The one sentence there is stands above already.
  const said = story.decided.length === 1 && story.headline?.type === 'decided'
  return (
    <ul className="flex flex-col divide-y divide-line rounded-control border border-line bg-night-0">
      {story.deliveries.toReversed().map((delivery, index) => (
        <li key={`${delivery.delivery}-${index}`} className="px-3 py-3">
          <Delivery delivery={delivery} said={said} />
        </li>
      ))}
    </ul>
  )
}

function Delivery({ delivery, said }: { delivery: SorterDelivery; said: boolean }) {
  const { t } = useTranslation('admin')
  const text = useDecisionText()
  const { service, broughtAt, delivered } = delivery
  const when = broughtAt ? formatDateTime(broughtAt) : null
  return (
    <div className="flex flex-col gap-2 text-sm text-text-2">
      <p className="flex flex-wrap items-baseline justify-between gap-x-3">
        <span className="font-medium text-text">
          {!when
            ? t('decisions.why.unknown')
            : service
              ? t('decisions.why.from', { service, when })
              : t('decisions.why.own', { when })}
        </span>
        {delivered && <Came delivered={delivered} />}
      </p>
      {delivery.decisions.map((decision, index) => (
        <div key={index} className="flex flex-col gap-2">
          {!said && <p>{text.decided({ delivery, decision })}</p>}
          <Reasons decision={decision} />
        </div>
      ))}
      {delivered && delivered.files.length > 0 && <CameFiles delivered={delivered} />}
    </div>
  )
}

type Delivered = NonNullable<SorterDelivery['delivered']>

/** "12 files · FLAC, 16 bit, 44.1 kHz", or the formats alone where they differ. */
function Came({ delivered }: { delivered: Delivered }) {
  const { t } = useTranslation('admin')
  const formats = new Set(delivered.files.map(quality))
  const [only] = formats
  const shown =
    formats.size === 1
      ? only
      : [...new Set(delivered.files.map((f) => f.format.toUpperCase()))].join(', ')
  return (
    <span className="type-data text-text-3">
      {[t('decisions.why.files', { count: delivered.count }), shown].filter(Boolean).join(' · ')}
    </span>
  )
}

function quality(file: Delivered['files'][number]): string {
  const { format, bitDepth, sampleRate, bitrate } = file
  return [
    format.toUpperCase(),
    bitDepth && sampleRate
      ? `${bitDepth}\u00a0bit, ${formatNumber(sampleRate / 1000)}\u00a0kHz`
      : bitrate && `${formatNumber(bitrate)}\u00a0kbit/s`,
  ]
    .filter(Boolean)
    .join(' ')
}

function CameFiles({ delivered }: { delivered: Delivered }) {
  const { t } = useTranslation('admin')
  const names = useNames()
  const { files, count } = delivered
  return (
    <Details
      summary={t('decisions.why.came')}
      summaryClassName="w-fit text-text-2 hover:text-text max-lg:py-3"
    >
      <ul className="flex flex-col gap-1.5 pt-2">
        {files.map((file) => (
          <li key={file.path} className="flex flex-col leading-snug">
            <span className="flex justify-between gap-3">
              <span className="min-w-0 break-words text-text">{file.path}</span>
              <span className="type-data shrink-0 text-text-3">
                {formatTrackLength(file.lengthMs / 1000)}
              </span>
            </span>
            {file.track && (
              <span className="text-text-3">
                {t('decisions.why.trackOf', {
                  track: [
                    file.track.disc
                      ? `${file.track.disc}-${file.track.position}`
                      : file.track.position,
                    file.track.title,
                  ].join(' '),
                })}
              </span>
            )}
          </li>
        ))}
        {count > files.length && <li>{names({ count: count - files.length, first: [] })}</li>}
      </ul>
    </Details>
  )
}

/** Old files are the whole album: a few names tell which. */
const SHOWN = 5

/** What belongs to one decision; nothing where its sentence says it all. */
function Reasons({ decision }: { decision: SorterDecision }) {
  const { t } = useTranslation('admin')
  const names = useNames()
  const { left, damaged, old, lengths = [], doubles = [], namedAlbum, namedArtist } = decision
  const list = (title: string, all: typeof left, show?: number) =>
    all && all.count > 0 && <Fact title={title}>{names(all, show)}</Fact>
  return (
    <dl className="flex flex-col gap-2 empty:hidden">
      <Editions decision={decision} />
      {(namedArtist || namedAlbum) && (
        <Fact title={t('decisions.why.named')}>
          {[namedArtist, namedAlbum].filter(Boolean).join(' – ')}
        </Fact>
      )}
      {lengths.length > 0 && (
        <Fact title={t('decisions.why.lengths')}>
          <ul>
            {lengths.map((length) => (
              <li key={length.file}>
                {t('decisions.why.length', {
                  track: length.track,
                  file: formatTrackLength(length.lengthMs / 1000),
                  expected: formatTrackLength(length.trackMs / 1000),
                })}
                {!length.whole &&
                  length.lengthMs < length.trackMs &&
                  ` · ${t('decisions.why.cut')}`}
              </li>
            ))}
          </ul>
        </Fact>
      )}
      {doubles.length > 0 && (
        <Fact title={t('decisions.why.doubles')}>
          <ul>
            {doubles.map((double) => (
              <li key={double.taken}>
                {t('decisions.why.double', { taken: double.taken, left: names(double.left) })}
              </li>
            ))}
          </ul>
        </Fact>
      )}
      {list(t('decisions.why.left'), left)}
      {list(t('decisions.why.damaged'), damaged)}
      {list(t('decisions.why.old'), old, SHOWN)}
    </dl>
  )
}

function Fact({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col">
      <dt className="text-text-3">{title}</dt>
      <dd className="min-w-0 break-words text-text">{children}</dd>
    </div>
  )
}

/** The edition taken beside those it was compared with. */
function Editions({ decision }: { decision: SorterDecision }) {
  const { t } = useTranslation('admin')
  const { kind, edition, others = [], allKnown = true } = decision
  if (!edition) return null
  const oldAndNew = kind === 'replaced_old' || kind === 'kept_old'
  // One edition alone was compared with nothing, and the sentence names it.
  const returned = outcome(kind) === 'returned'
  if (others.length === 0 && !returned) {
    return allKnown ? null : (
      <Fact title={t('decisions.why.editions')}>{t('decisions.why.notAll')}</Fact>
    )
  }
  const mark = oldAndNew
    ? t('decisions.why.newEdition')
    : t(returned ? 'decisions.why.closest' : 'decisions.why.taken')
  return (
    <Fact title={t('decisions.why.editions')}>
      <ul className="flex flex-col">
        <Edition edition={edition} mark={mark} />
        {others.map((other) => (
          <Edition
            key={other.id}
            edition={other}
            mark={oldAndNew ? t('decisions.why.oldEdition') : null}
          />
        ))}
      </ul>
      {!allKnown && <p className="text-text-2">{t('decisions.why.notAll')}</p>}
    </Fact>
  )
}

function Edition({ edition, mark }: { edition: DecidedEdition; mark: string | null }) {
  const { t } = useTranslation('admin')
  const text = useDecisionText()
  const label = text.edition(edition)
  return (
    <li className="flex flex-col pb-1">
      <span className="flex flex-wrap items-baseline gap-x-3">
        <a
          href={`https://musicbrainz.org/release/${edition.id}`}
          target="_blank"
          rel="noreferrer"
          aria-label={t('decisions.why.musicbrainz', { edition: label })}
          className="type-data relative inline-flex items-center gap-1 rounded-control underline decoration-text-3 underline-offset-4 transition-colors after:absolute after:inset-x-0 after:-inset-y-1 hover:decoration-text max-lg:py-3"
        >
          {label}
          <ExternalLinkIcon aria-hidden className="size-3 text-text-3" />
        </a>
        {mark && <span className="text-text-2">{mark}</span>}
      </span>
      <span className="type-data text-text-3">
        {t('decisions.why.fit', { fit: edition.fit, count: edition.tracks })}
      </span>
    </li>
  )
}

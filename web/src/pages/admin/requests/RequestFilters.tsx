import { SlidersHorizontalIcon } from 'lucide-react'
import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { useOnlyByHand } from '@/api/acquisitionServices'
import { useMembers } from '@/api/members'
import { type MusicShown, REQUEST_STATES } from '@/api/requests'
import { Disclosure } from '@/components/Disclosure'
import { Button } from '@/components/ui/button'
import { requestState, stateLabel } from '@/lib/states'

import { useCategoryLabel } from '../inbox/items'
import { CATEGORIES, FilterSelect } from './cells'

export const DECIDED = ['week', 'any'] as const
export type Decided = (typeof DECIDED)[number]

/** How open albums are, and why others count as there (`MusicShown` of the server). */
const OPEN_ALBUMS = ['open', 'not_found', 'attention', 'upcoming'] as const
const THERE_ALBUMS = ['by_hand', 'matched'] as const
export const MUSIC = [...OPEN_ALBUMS, ...THERE_ALBUMS] as const satisfies MusicShown[]

/** What stands behind "Filter", as it is in the URL; empty: not set. */
export interface Filters {
  state: string
  category: string
  member: number
  music: MusicShown | ''
  decided: Decided | ''
}
export const NO_FILTERS: Filters = { state: '', category: '', member: 0, music: '', decided: '' }

/** "Filter" with how many are set, and below it the filters themselves. */
export function RequestFilters({
  filters,
  wishlist,
  onChange,
}: {
  filters: Filters
  /** There is music without a download service. */
  wishlist: boolean
  onChange: (patch: Partial<Filters>) => void
}) {
  const { t } = useTranslation('admin')
  const [open, setOpen] = useState(false)
  const panelId = useId()
  const active = Object.values(filters).filter(Boolean).length
  return (
    <>
      <Button
        size="sm"
        className="max-lg:h-11"
        aria-expanded={open}
        aria-controls={panelId}
        onClick={() => setOpen(!open)}
      >
        <SlidersHorizontalIcon aria-hidden />
        {active > 0
          ? t('requests.filters.openActive', { count: active })
          : t('requests.filters.open')}
      </Button>
      <div id={panelId} className="order-last w-full empty:hidden">
        <Disclosure open={open}>
          <Panel filters={filters} wishlist={wishlist} active={active > 0} onChange={onChange} />
        </Disclosure>
      </div>
    </>
  )
}

function Panel({
  filters: { state, category, member, music, decided },
  wishlist,
  active,
  onChange,
}: {
  filters: Filters
  wishlist: boolean
  active: boolean
  onChange: (patch: Partial<Filters>) => void
}) {
  const { t } = useTranslation('admin')
  const categoryLabel = useCategoryLabel()
  const byHand = useOnlyByHand(wishlist)
  const members = useMembers({}).data ?? []
  const options = (shown: readonly MusicShown[]) =>
    shown.map((m) => (
      <option key={m} value={`music:${m}`}>
        {t(`requests.filters.musicShown.${m}`)}
      </option>
    ))
  return (
    <div className="flex flex-wrap items-center gap-x-5 gap-y-3 rounded-card border border-line bg-night-1 p-4">
      <FilterSelect
        label={t('requests.filters.category')}
        value={category}
        onChange={(next) => onChange({ category: next })}
      >
        <option value="">{t('requests.filters.allCategories')}</option>
        {CATEGORIES.map((c) => (
          <option key={c} value={c}>
            {categoryLabel(c)}
          </option>
        ))}
      </FilterSelect>
      <FilterSelect
        label={t('requests.filters.memberLabel')}
        value={member ? String(member) : ''}
        onChange={(v) => onChange({ member: Number(v) || 0 })}
      >
        <option value="">{t('requests.filters.allMembers')}</option>
        {member > 0 && !members.some((m) => m.id === member) && (
          <option value={member}>#{member}</option>
        )}
        {members.map(({ id, displayName }) => (
          <option key={id} value={id}>
            {displayName}
          </option>
        ))}
      </FilterSelect>
      {(wishlist || music || decided) && (
        <FilterSelect
          label={t('requests.filters.music')}
          value={music ? `music:${music}` : decided && `decided:${decided}`}
          onChange={(value) => {
            // One choice: how its albums are, or what Starr decided about their files.
            const [key, chosen] = value.split(':')
            onChange({ music: '', decided: '', ...(key && { [key]: chosen }) })
          }}
        >
          <option value="">{t('requests.filters.musicAll')}</option>
          <optgroup label={t('requests.filters.musicOpenGroup')}>{options(OPEN_ALBUMS)}</optgroup>
          <optgroup label={t('requests.filters.musicThereGroup')}>{options(THERE_ALBUMS)}</optgroup>
          {DECIDED.map((d) => (
            <option key={d} value={`decided:${d}`}>
              {t(`requests.filters.decidedShown.${d}`)}
            </option>
          ))}
        </FilterSelect>
      )}
      <FilterSelect
        label={t('requests.filters.state')}
        value={state}
        onChange={(next) => onChange({ state: next })}
      >
        <option value="">{t('requests.filters.allStates')}</option>
        {REQUEST_STATES.map((s) => (
          <option key={s} value={s}>
            {/* One server state for both: movies are searched for, albums may wait for files. */}
            {s === 'submitted' && byHand
              ? `${stateLabel(requestState(s))} / ${stateLabel(requestState(s, null, null, { byHand }))}`
              : stateLabel(requestState(s))}
          </option>
        ))}
      </FilterSelect>
      {active && (
        <Button size="sm" variant="ghost" onClick={() => onChange(NO_FILTERS)}>
          {t('requests.filters.reset')}
        </Button>
      )}
    </div>
  )
}

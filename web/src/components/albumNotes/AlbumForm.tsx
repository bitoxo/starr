import { type ReactNode, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { TypedAlbum } from '@/api/albumNotes'
import { RequiredMark } from '@/components/FormField'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { NativeSelect } from '@/components/ui/native-select'

const TYPES = ['album', 'ep', 'single', 'broadcast', 'other'] as const

/** As the server checks them (`starr_core::album_notes`); it has the last word. */
const TITLE_MAX = 200
const RELEASED = /^\d{4}(-(0[1-9]|1[0-2])(-(0[1-9]|[12]\d|3[01]))?)?$/
const BARCODE = /^\d{8,14}$/

type Field = 'title' | 'released' | 'trackCount' | 'barcode'
const FIELDS: Field[] = ['title', 'released', 'trackCount', 'barcode']

type Values = Record<Field, string> & { releaseType: string }

/** What an earlier answer or note holds in somebody's own words; never what Deezer says. */
function initial(album: Partial<TypedAlbum> | null | undefined): Values {
  return {
    title: album?.title ?? '',
    releaseType: album?.releaseType ?? '',
    released: album?.released ?? '',
    trackCount: album?.trackCount == null ? '' : String(album.trackCount),
    barcode: album?.barcode ?? '',
  }
}

/** The fields whose value cannot be right. */
function wrong(v: Values): Set<Field> {
  const bad = new Set<Field>()
  const length = [...v.title.trim()].length
  if (length === 0 || length > TITLE_MAX) bad.add('title')
  if (v.released.trim() && !RELEASED.test(v.released.trim())) bad.add('released')
  const tracks = Number(v.trackCount.trim() || 1)
  if (!Number.isInteger(tracks) || tracks < 1 || tracks > 999) bad.add('trackCount')
  if (v.barcode.trim() && !BARCODE.test(v.barcode.replaceAll(/[\s-]/g, ''))) bad.add('barcode')
  return bad
}

/**
 * What somebody knows about an album, in their own words: a title, and what helps to recognise it.
 * Checked on submit, with the error at the field.
 */
export function AlbumForm({
  start,
  id,
  onSubmit,
  children,
}: {
  start?: Partial<TypedAlbum> | null
  /** The form's id, for a submit button outside of it. */
  id: string
  onSubmit: (album: TypedAlbum) => void
  children?: ReactNode
}) {
  const { t } = useTranslation('member')
  const [values, setValues] = useState(() => initial(start))
  const [bad, setBad] = useState<ReadonlySet<Field>>(new Set())
  const form = useRef<HTMLFormElement>(null)
  const base = useId()
  const set = (field: keyof Values, value: string) => {
    setValues((v) => ({ ...v, [field]: value }))
    if (bad.has(field as Field)) setBad(new Set([...bad].filter((f) => f !== field)))
  }

  const text = (field: Field, extra: { hint?: boolean; numeric?: boolean } = {}) => {
    const fieldId = `${base}-${field}`
    const error = bad.has(field)
    return (
      <div className="flex min-w-0 flex-col gap-1.5">
        <Label htmlFor={fieldId}>
          {t(`missing.form.${field}`)}
          {field === 'title' && <RequiredMark />}
        </Label>
        <Input
          id={fieldId}
          name={field}
          value={values[field]}
          onChange={(e) => set(field, e.target.value)}
          required={field === 'title'}
          maxLength={field === 'title' ? TITLE_MAX : 20}
          inputMode={extra.numeric ? 'numeric' : undefined}
          autoComplete="off"
          aria-invalid={error || undefined}
          aria-describedby={error || extra.hint ? `${fieldId}-note` : undefined}
        />
        {(error || extra.hint) && (
          <p id={`${fieldId}-note`} className={error ? 'text-sm text-bad' : 'text-sm text-text-3'}>
            {error ? t(`missing.form.error.${field}`) : t('missing.form.releasedHint')}
          </p>
        )}
      </div>
    )
  }

  return (
    <form
      ref={form}
      id={id}
      noValidate
      className="flex flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        // A dialog's portal does not stop React events: not another form's submit.
        e.stopPropagation()
        const found = wrong(values)
        setBad(found)
        const first = FIELDS.find((f) => found.has(f))
        if (first) {
          form.current?.querySelector<HTMLElement>(`[name="${first}"]`)?.focus()
          return
        }
        onSubmit({
          title: values.title.trim(),
          releaseType: TYPES.find((type) => type === values.releaseType),
          released: values.released.trim() || undefined,
          trackCount: values.trackCount.trim() ? Number(values.trackCount) : undefined,
          barcode: values.barcode.replaceAll(/[\s-]/g, '') || undefined,
        })
      }}
    >
      {children}
      {text('title')}
      <fieldset className="flex flex-col gap-4">
        <legend className="mb-3 text-sm text-text-3">{t('missing.form.optional')}</legend>
        <div className="grid gap-4 sm:grid-cols-2">
          <div className="flex min-w-0 flex-col gap-1.5">
            <Label htmlFor={`${base}-type`}>{t('missing.form.releaseType')}</Label>
            <NativeSelect
              id={`${base}-type`}
              value={values.releaseType}
              onChange={(e) => set('releaseType', e.target.value)}
            >
              <option value="">{t('missing.form.typeUnknown')}</option>
              {TYPES.map((type) => (
                <option key={type} value={type}>
                  {t(`music.types.${type}`)}
                </option>
              ))}
            </NativeSelect>
          </div>
          {text('trackCount', { numeric: true })}
          {text('released', { hint: true })}
          {text('barcode', { numeric: true })}
        </div>
      </fieldset>
    </form>
  )
}

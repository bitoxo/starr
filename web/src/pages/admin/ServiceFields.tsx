import { CircleAlertIcon, TriangleAlertIcon } from 'lucide-react'
import { useId, useRef } from 'react'
import { type Control, Controller, type UseFormReturn, useWatch } from 'react-hook-form'
import { useTranslation } from 'react-i18next'
import { z } from 'zod'

import type { Service, ServiceType } from '@/api/services'
import { FormField } from '@/components/FormField'
import { Checkbox } from '@/components/ui/checkbox'
import { serviceErrorTopic } from '@/lib/docs/admin'
import { useScrollIntoDialogView } from '@/lib/dialogView'
import { exampleUrl, sameOrigin, serviceErrorKey } from '@/lib/services'
import { required } from '@/lib/validation'

import { AdminDocsLink } from './AdminDocsLink'

/*
 * The connection of a service: name, address, key or login. The same fields for adding one (the
 * wizard) and for editing it (the form); what is required differs.
 */

const httpUrl = /^https?:\/\/[^\s/?#]+/i

const connectionSchema = z.object({
  name: required,
  baseUrl: z.string().trim().regex(httpUrl, { message: 'url' }),
  apiKey: z.string().trim(),
  username: z.string().trim(),
  password: z.string(),
  /** Optional: empty, or an http(s) URL. */
  publicUrl: z
    .string()
    .trim()
    .refine((value) => value === '' || httpUrl.test(value), { message: 'url' }),
  termsAccepted: z.boolean(),
})

export type ConnectionValues = z.infer<typeof connectionSchema>

/** Editing: key and login may stay empty, the stored ones are kept. */
export const editConnectionSchema = connectionSchema

/**
 * Adding checks everything at once: the key or login the type takes is required here too, so all
 * missing fields show together.
 */
export function addConnectionSchema(type: ServiceType | undefined) {
  return connectionSchema.superRefine((values, ctx) => {
    const need = (path: keyof ConnectionValues, message = 'required') =>
      ctx.addIssue({ code: 'custom', path: [path], message })
    if (takesKey(type) && values.apiKey === '') need('apiKey')
    if (takesLogin(type) && values.username === '') need('username')
    if (takesLogin(type) && values.password === '') need('password')
    if (type?.termsUrl && !values.termsAccepted) need('termsAccepted', 'terms')
  })
}

/** Services without an API key take an admin's login (Navidrome). */
export function takesLogin(type: ServiceType | undefined): boolean {
  return type?.credential === 'login'
}

export function takesKey(type: ServiceType | undefined): boolean {
  return (type?.needsCredential ?? true) && !takesLogin(type)
}

/** Services whose libraries Starr reads link members to their web client. */
export function hasLibraries(type: ServiceType | undefined): boolean {
  return type?.capabilities.includes('libraries') ?? false
}

/** What to keep in mind about the address of a public service. */
const URL_HINT = {
  tmdb: 'services.form.baseUrlHintTmdb',
  musicbrainz: 'services.form.baseUrlHintMusicBrainz',
  itunes: 'services.form.baseUrlHintItunes',
  deezer: 'services.form.baseUrlHintDeezer',
  stashdb: 'services.form.baseUrlHintStashDb',
} as const

/** The fields for a service of `type`; `service` is the one being edited. */
export function ConnectionFields({
  form,
  typeId,
  type,
  service,
}: {
  form: UseFormReturn<ConnectionValues>
  typeId: string
  type: ServiceType | undefined
  service?: Service
}) {
  const { t } = useTranslation('admin')
  const { errors } = form.formState
  const publicUrl = useWatch({ control: form.control, name: 'publicUrl' })
  const baseUrl = useWatch({ control: form.control, name: 'baseUrl' })
  // The stored key or login is not sent to another server.
  const newServer = service !== undefined && !sameOrigin(baseUrl ?? '', service.baseUrl)
  const urlHint = typeId in URL_HINT ? URL_HINT[typeId as keyof typeof URL_HINT] : null

  return (
    <>
      <FormField
        label={t('services.form.name')}
        hint={t('services.form.nameHint')}
        error={errors.name?.message}
        autoComplete="off"
        {...form.register('name')}
      />
      <FormField
        label={t('services.form.baseUrl')}
        hint={
          urlHint ? t(urlHint) : t('services.form.baseUrlHint', { example: exampleUrl(typeId) })
        }
        error={errors.baseUrl?.message}
        placeholder={exampleUrl(typeId, type?.defaultBaseUrl)}
        autoComplete="off"
        autoCapitalize="none"
        spellCheck={false}
        inputMode="url"
        {...form.register('baseUrl')}
      />
      {typeId === 'musicbrainz' && <AdminDocsLink topic="mirror" className="-mt-3" />}
      {takesLogin(type) && (
        <>
          <FormField
            label={t('services.form.username')}
            hint={
              newServer
                ? t('services.form.loginNewServer')
                : service && t('services.form.loginKeep')
            }
            error={errors.username?.message}
            autoComplete="off"
            autoCapitalize="none"
            spellCheck={false}
            {...form.register('username')}
          />
          <FormField
            label={t('services.form.password')}
            hint={t('services.form.passwordHint')}
            error={errors.password?.message}
            type="password"
            autoComplete="new-password"
            spellCheck={false}
            {...form.register('password')}
          />
        </>
      )}
      {takesKey(type) && (
        <FormField
          label={typeId === 'tmdb' ? t('services.form.apiKeyTmdb') : t('services.form.apiKey')}
          hint={t(
            newServer
              ? 'services.form.apiKeyNewServer'
              : service
                ? 'services.form.apiKeyKeep'
                : 'services.form.apiKeyHint',
          )}
          error={errors.apiKey?.message}
          type="password"
          autoComplete="off"
          spellCheck={false}
          {...form.register('apiKey')}
        />
      )}
      {hasLibraries(type) && (
        <FormField
          label={t('services.form.publicUrl')}
          hint={t('services.form.publicUrlHint')}
          error={errors.publicUrl?.message}
          placeholder="https://watch.example.com"
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          inputMode="url"
          {...form.register('publicUrl')}
        />
      )}
      {hasLibraries(type) && !publicUrl?.trim() && (
        <p role="note" className="flex items-start gap-2 text-sm text-warn">
          <TriangleAlertIcon aria-hidden className="mt-0.5 size-4 shrink-0" />
          {t('services.form.publicUrlMissing')}
        </p>
      )}
      {!service && type?.termsUrl && <TermsField url={type.termsUrl} control={form.control} />}
    </>
  )
}

/**
 * A service's terms of use (Deezer): what they allow in short, a link to them and a tick the
 * wizard requires.
 */
function TermsField({ url, control }: { url: string; control: Control<ConnectionValues> }) {
  const { t } = useTranslation('admin')
  const id = useId()
  return (
    <Controller
      control={control}
      name="termsAccepted"
      render={({ field, fieldState }) => (
        <fieldset
          aria-describedby={`${id}-summary`}
          className="flex flex-col gap-3 rounded-card border border-line bg-night-1 px-4 py-3"
        >
          <legend className="sr-only">{t('services.form.termsTitle')}</legend>
          <p aria-hidden className="text-sm font-medium text-text">
            {t('services.form.termsTitle')}
          </p>
          <p id={`${id}-summary`} className="text-sm text-text-2">
            {t('services.form.termsSummary')}{' '}
            <a
              href={url}
              target="_blank"
              rel="noopener noreferrer"
              className="rounded-control text-text underline underline-offset-4 transition-colors hover:text-text-2"
            >
              {t('services.form.termsLink')}
            </a>
          </p>
          <div className="flex items-start gap-3">
            <Checkbox
              id={id}
              ref={field.ref}
              checked={field.value}
              onCheckedChange={(on) => field.onChange(on === true)}
              onBlur={field.onBlur}
              aria-invalid={fieldState.error ? true : undefined}
              aria-describedby={fieldState.error ? `${id}-error` : undefined}
              className="mt-0.5"
            />
            <label htmlFor={id} className="text-sm text-text">
              {t('services.form.termsAccept')}
            </label>
          </div>
          {fieldState.error && (
            <p id={`${id}-error`} className="text-sm text-bad">
              {t('services.form.termsRequired')}
            </p>
          )}
        </fieldset>
      )}
    />
  )
}

/** Why saving failed, in the words for a service. */
export function ErrorBanner({ code }: { code: string }) {
  const { t } = useTranslation('admin')
  const ref = useRef<HTMLDivElement>(null)
  const help = serviceErrorTopic(code)
  useScrollIntoDialogView(ref)
  return (
    <div
      ref={ref}
      role="alert"
      className="chip flex items-start gap-2.5 rounded-card px-4 py-3 text-base [--chip:var(--color-bad)]"
    >
      <CircleAlertIcon aria-hidden className="mt-0.5 size-4 shrink-0 text-bad" />
      <div className="flex min-w-0 flex-col gap-1">
        <span>{t(serviceErrorKey(code), { defaultValue: t('services.errors.unavailable') })}</span>
        {help && <AdminDocsLink topic={help} />}
      </div>
    </div>
  )
}

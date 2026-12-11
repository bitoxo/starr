import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { useApiErrorMessage } from '@/api/errors'
import { useSetLanguage } from '@/api/me'
import { useSession } from '@/auth/session'
import { SelectField } from '@/components/MultiSelect'
import { languages as shipped, type UiLanguage } from '@/locales'

/** Whether there is a language to choose: with one shipped language the setting stays hidden. */
export function canChooseLanguage(languages: readonly UiLanguage[] = shipped): boolean {
  return languages.length > 1
}

/**
 * The signed-in person's UI language, saved to their account and shown at once. Each language is
 * named in its own language, so a person who cannot read the current one still finds theirs.
 */
export function LanguageSetting({
  hint,
  languages = shipped,
}: {
  hint?: string
  /** The shipped languages; tests pass their own. */
  languages?: readonly UiLanguage[]
}) {
  const { t, i18n } = useTranslation()
  const me = useSession().me
  const save = useSetLanguage()
  const errorMessage = useApiErrorMessage()
  if (!me || !canChooseLanguage(languages)) return null
  const current = save.isPending ? save.variables : (i18n.resolvedLanguage ?? me.language)
  return (
    <SelectField
      label={t('language.title')}
      hideLabel
      hint={hint}
      value={current}
      disabled={save.isPending}
      onChange={(code) =>
        save.mutate(code, { onError: (error) => toast.error(errorMessage(error)) })
      }
    >
      {languages.map((language) => (
        <option key={language.code} value={language.code} lang={language.code}>
          {language.name}
        </option>
      ))}
    </SelectField>
  )
}

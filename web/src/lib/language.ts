import type { QueryClient } from '@tanstack/react-query'
import i18n from 'i18next'

import { ME_KEY, type Me } from '@/auth/session'
import { languages, loaders, namespaces } from '@/locales'

/*
 * Which language the UI is shown in. Signed in, the person's saved choice (`language` from
 * `auth/me`); signed out (login, setup, invitation, password pages), the first browser language the
 * UI ships, else English. English is bundled, every other language is loaded on first use.
 */

/** The source language and fallback. */
export const DEFAULT_LANGUAGE = 'en'

function shipped(code: string): boolean {
  return languages.some((language) => language.code === code)
}

/** The first of the browser's languages the UI ships (`de-AT` counts as `de`), else English. */
export function browserLanguage(
  preferred: readonly string[] = typeof navigator === 'undefined' ? [] : navigator.languages,
): string {
  for (const tag of preferred) {
    const code = tag.toLowerCase()
    if (shipped(code)) return code
    const base = code.split('-')[0] ?? code
    if (shipped(base)) return base
  }
  return DEFAULT_LANGUAGE
}

/** Adds a language's strings to i18next, once; nothing for English or an unknown language. */
export async function loadLanguage(code: string): Promise<void> {
  const loader = loaders[code]
  if (!loader || i18n.hasResourceBundle(code, 'common')) return
  const bundle = await loader()
  for (const ns of namespaces) i18n.addResourceBundle(code, ns, bundle[ns], true, true)
}

let latest = 0

/**
 * Shows the UI in `code` at once, without reload; a language the UI does not ship shows English.
 * `<html lang>` follows (see `i18n.ts`). When calls overlap, the last one wins.
 */
export async function applyLanguage(code: string): Promise<void> {
  const target = shipped(code) ? code : DEFAULT_LANGUAGE
  const call = ++latest
  await loadLanguage(target)
  if (call !== latest || i18n.language === target) return
  await i18n.changeLanguage(target)
}

/**
 * Keeps the UI language in step with the session: the saved choice once `auth/me` answers, the
 * browser's language when it says nobody is signed in. Returns the unsubscribe function.
 */
export function followSessionLanguage(client: QueryClient): () => void {
  let applied: string | null = null
  const sync = () => {
    const me = client.getQueryData<Me | null>(ME_KEY)
    // Until `auth/me` answers, the UI stays as it is: no flash of the browser's language (and no
    // download of it) for someone whose saved choice differs.
    if (me === undefined) return
    const code = me?.language ?? browserLanguage()
    if (code === applied) return
    applied = code
    // A language that fails to load (offline, old build) leaves the current one.
    applyLanguage(code).catch(() => {
      applied = null
    })
  }
  sync()
  return client.getQueryCache().subscribe((event) => {
    if (event.query.queryKey[0] === ME_KEY[0] && event.query.queryKey[1] === ME_KEY[1]) sync()
  })
}

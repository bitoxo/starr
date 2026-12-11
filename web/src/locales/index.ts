import admin from './en/admin.json'
import auth from './en/auth.json'
import common from './en/common.json'
import member from './en/member.json'

// English is the source language and the fallback. It is bundled: no async loading, no flash of
// keys. Every other language is its own chunk, loaded when chosen (see `loaders`).
export const resources = { en: { common, auth, admin, member } } as const

export const namespaces = ['common', 'auth', 'admin', 'member'] as const

export type Namespace = (typeof namespaces)[number]

/** All strings of one language: one JSON object per namespace, shaped like English's. */
export type Bundle = Record<Namespace, Record<string, unknown>>

export interface UiLanguage {
  /** Language code, as stored in the person's profile (`en`, `de`). */
  code: string
  /** The language's name in that language ("English", "Deutsch"). */
  name: string
}

/**
 * The languages the UI ships, and the only ones a person can pick. A language is listed here only
 * once every string is translated (a test compares each with English). The server keeps the same
 * list (`UI_LANGUAGES` in `crates/starr-server/src/api/common.rs`); add a language to both in the
 * same change.
 */
export const languages: readonly UiLanguage[] = [
  { code: 'en', name: 'English' },
  { code: 'de', name: 'Deutsch' },
]

/**
 * How each shipped language other than English is loaded: a dynamic `import()`, so Vite puts it in
 * its own chunk and nobody downloads a language they do not use. For a language `xx` with its
 * files in `./xx/`: `xx: () => import('./xx').then((m) => m.default)`.
 */
export const loaders: Readonly<Record<string, () => Promise<Bundle>>> = {
  de: () => import('./de').then((m) => m.default),
}

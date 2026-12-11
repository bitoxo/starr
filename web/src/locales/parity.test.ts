import { describe, expect, it } from 'vitest'

import { pseudoBundle } from '@/test/pseudo'

import { type Bundle, languages, loaders, type Namespace, namespaces, resources } from '.'

/*
 * A language ships only when it is complete: every namespace has exactly English's keys, each
 * string uses the same `{{variables}}`, and every counted string has the plural forms that language
 * needs (i18next's `_one`/`_other`/`_few`/… suffixes against `Intl.PluralRules`). A language still
 * in progress (a folder here that is not in `languages` yet) gets the same check for the namespaces
 * it already has; the missing ones may follow in later changes.
 */

const PLURAL = /_(zero|one|two|few|many|other)$/
const FORMS = /_(one|two|few|many|other)$/

function flatten(value: unknown, prefix = '', out = new Map<string, string>()) {
  if (typeof value === 'string') {
    out.set(prefix, value)
  } else if (value && typeof value === 'object') {
    for (const [key, inner] of Object.entries(value)) {
      flatten(inner, prefix ? `${prefix}.${key}` : key, out)
    }
  }
  return out
}

function variables(text: string): string[] {
  return [...text.matchAll(/\{\{\s*([^}\s,]+)[^}]*\}\}/g)].map((m) => m[1] ?? '').sort()
}

const same = (a: string[], b: string[]) => a.join(',') === b.join(',')

/** Everything that keeps `strings` (one namespace of `lang`) from shipping next to `en`. */
function parityProblems(lang: string, en: object, strings: object): string[] {
  const source = flatten(en)
  const target = flatten(strings)
  // Counted strings: English has `<base>_other`; `_zero` is an optional extra form.
  const plurals = new Set(
    [...source.keys()].filter((k) => k.endsWith('_other')).map((k) => k.replace(PLURAL, '')),
  )
  const isForm = (key: string) => FORMS.test(key) && plurals.has(key.replace(PLURAL, ''))
  const problems: string[] = []

  for (const [key, text] of source) {
    if (isForm(key)) continue
    const translated = target.get(key)
    if (translated === undefined) problems.push(`missing ${key}`)
    else if (!same(variables(text), variables(translated))) problems.push(`variables of ${key}`)
  }
  for (const key of target.keys()) {
    if (!isForm(key) && !source.has(key)) problems.push(`extra ${key}`)
  }

  const needed = new Intl.PluralRules(lang).resolvedOptions().pluralCategories
  for (const base of plurals) {
    const allowed = new Set(
      [...source.entries()]
        .filter(([key]) => key.replace(PLURAL, '') === base && PLURAL.test(key))
        .flatMap(([, text]) => variables(text)),
    )
    for (const form of needed) {
      if (!target.has(`${base}_${form}`)) problems.push(`missing ${base}_${form}`)
    }
    for (const key of target.keys()) {
      const match = FORMS.exec(key)
      if (!match || key.replace(PLURAL, '') !== base) continue
      if (!needed.includes(match[1] as Intl.LDMLPluralRule)) problems.push(`extra ${key}`)
      else if (variables(target.get(key) ?? '').some((v) => !allowed.has(v))) {
        problems.push(`variables of ${key}`)
      }
    }
  }
  return problems
}

function bundleProblems(lang: string, bundle: Bundle): string[] {
  return namespaces.flatMap((ns) =>
    parityProblems(lang, resources.en[ns], bundle[ns]).map((problem) => `${ns}: ${problem}`),
  )
}

/** Like `bundleProblems`, but only for the namespaces `bundle` already has. */
function partialProblems(lang: string, bundle: Partial<Bundle>): string[] {
  return namespaces.flatMap((ns) => {
    const strings = bundle[ns]
    if (!strings) return []
    return parityProblems(lang, resources.en[ns], strings).map((problem) => `${ns}: ${problem}`)
  })
}

/** Every translation file on disk, by language and namespace (`de/auth.json` → `de`, `auth`). */
const files = import.meta.glob<Record<string, unknown>>('./*/*.json', {
  eager: true,
  import: 'default',
})
const onDisk = new Map<string, Record<string, Record<string, unknown>>>()
for (const [path, strings] of Object.entries(files)) {
  const [, lang = '', ns = ''] = /^\.\/([^/]+)\/([^/]+)\.json$/.exec(path) ?? []
  onDisk.set(lang, { ...onDisk.get(lang), [ns]: strings })
}
const shipped = new Set(languages.map((l) => l.code))
const inProgress = [...onDisk.keys()].filter((code) => !shipped.has(code))

describe('every shipped language is complete', () => {
  it('lists English, named in English, and a loader for every other language', () => {
    expect(languages[0]).toEqual({ code: 'en', name: 'English' })
    const others = languages.filter((l) => l.code !== 'en').map((l) => l.code)
    expect(Object.keys(loaders).sort()).toEqual(others.sort())
  })

  it.each(languages.filter((l) => l.code !== 'en').map((l) => [l.code] as const))(
    '%s has every English string, variable and plural form',
    async (code) => {
      const load = loaders[code]
      if (!load) throw new Error(`no loader for ${code}`)
      expect(bundleProblems(code, await load())).toEqual([])
    },
  )
})

describe('every language in progress matches English so far', () => {
  it('has only known namespaces, each with every English string, variable and plural form', () => {
    // The glob must see the files at all, or this test passes without checking anything.
    expect(Object.keys(onDisk.get('en') ?? {}).sort()).toEqual([...namespaces].sort())
    const problems = inProgress.flatMap((code) => {
      const bundle = onDisk.get(code) ?? {}
      const unknown = Object.keys(bundle).filter((ns) => !namespaces.includes(ns as Namespace))
      return [
        ...unknown.map((ns) => `${ns}: unknown namespace`),
        ...partialProblems(code, bundle),
      ].map((problem) => `${code} ${problem}`)
    })
    expect(problems).toEqual([])
  })
})

describe('the parity check', () => {
  it('passes English against itself and the pseudo-locale', () => {
    expect(bundleProblems('en', resources.en as unknown as Bundle)).toEqual([])
    expect(bundleProblems('de', pseudoBundle())).toEqual([])
  })

  it('finds missing, extra and changed strings', () => {
    const en = { a: 'Hi {{name}}', nested: { b: 'B' } }
    expect(parityProblems('de', en, { a: 'Hallo', nested: { b: 'B', c: 'C' } })).toEqual([
      'variables of a',
      'extra nested.c',
    ])
    expect(parityProblems('de', en, { a: 'Hallo {{name}}' })).toEqual(['missing nested.b'])
  })

  it('checks only the namespaces a language in progress already has', () => {
    const en = resources.en as unknown as Bundle
    expect(partialProblems('de', { auth: en.auth })).toEqual([])
    expect(partialProblems('de', {})).toEqual([])
    const { title: _dropped, ...login } = en.auth.login as Record<string, string>
    expect(partialProblems('de', { auth: { ...en.auth, login } })).toEqual([
      'auth: missing login.title',
    ])
  })

  it('asks for the plural forms each language needs', () => {
    const en = { items_one: '{{count}} item', items_other: '{{count}} items' }
    expect(
      parityProblems('de', en, { items_one: 'ein Eintrag', items_other: '{{count}}' }),
    ).toEqual([])
    // Polish needs `few` and `many`; Japanese has only `other`.
    expect(parityProblems('pl', en, { items_one: 'a', items_other: 'b' })).toEqual([
      'missing items_few',
      'missing items_many',
    ])
    expect(parityProblems('ja', en, { items_one: 'a', items_other: '{{count}} 件' })).toEqual([
      'extra items_one',
    ])
    expect(parityProblems('de', en, { items_one: '{{n}}', items_other: '{{count}}' })).toEqual([
      'variables of items_one',
    ])
  })
})

import type { Bundle } from '@/locales'
import admin from '@/locales/en/admin.json'
import auth from '@/locales/en/auth.json'
import common from '@/locales/en/common.json'
import member from '@/locales/en/member.json'

/*
 * A pseudo-locale for tests only: English with every string wrapped in "⟦…⟧", `{{variables}}` kept
 * as they are. It proves the language path (lazy loading, switching, `<html lang>`) without a real
 * translation, and a page shown in it makes every untranslated string stand out.
 */

function wrap(value: unknown): unknown {
  if (typeof value === 'string') return `⟦${value}⟧`
  if (value && typeof value === 'object') {
    return Object.fromEntries(Object.entries(value).map(([key, inner]) => [key, wrap(inner)]))
  }
  return value
}

/** Every namespace of English, wrapped. */
export function pseudoBundle(): Bundle {
  return {
    common: wrap(common) as Bundle['common'],
    auth: wrap(auth) as Bundle['auth'],
    admin: wrap(admin) as Bundle['admin'],
    member: wrap(member) as Bundle['member'],
  }
}

export default pseudoBundle

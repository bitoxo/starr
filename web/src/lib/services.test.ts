import { describe, expect, it } from 'vitest'

import admin from '@/locales/en/admin.json'

import type { CategorySettings } from '@/api/categories'
import {
  checkResult,
  exampleUrl,
  safeHttpUrl,
  sameOrigin,
  serviceDependencies,
  serviceErrorKey,
  servicesIntro,
  serviceStatus,
} from './services'

describe('exampleUrl', () => {
  it('gives each type its own address and keeps public defaults', () => {
    expect(exampleUrl('sonarr')).toBe('http://sonarr:8989')
    expect(exampleUrl('navidrome')).toBe('http://navidrome:4533')
    expect(exampleUrl('tmdb', 'https://api.themoviedb.org')).toBe('https://api.themoviedb.org')
    expect(new Set(['radarr', 'sonarr', 'lidarr', 'whisparr'].map((t) => exampleUrl(t))).size).toBe(
      4,
    )
  })
})

describe('serviceDependencies', () => {
  it('lists every role a service has, per category', () => {
    const role = (serviceId: number) => ({ serviceId })
    const categories = [
      { category: 'movies', catalogs: [role(1)], source: role(2), consumers: [role(3)] },
      { category: 'series', catalogs: [role(1)], source: null, consumers: [role(3)] },
    ] as unknown as CategorySettings[]
    expect(serviceDependencies(categories, 1)).toEqual([
      { category: 'movies', role: 'catalog' },
      { category: 'series', role: 'catalog' },
    ])
    expect(serviceDependencies(categories, 2)).toEqual([{ category: 'movies', role: 'source' }])
    expect(serviceDependencies(categories, 9)).toEqual([])
  })
})

describe('serviceStatus', () => {
  const now = new Date('2026-12-25T12:00:00Z')
  const checked = (lastCheckAt: string | null, lastError: string | null = null) =>
    serviceStatus({ lastCheckAt, lastError, updatedAt: '2026-12-25T11:59:00Z' }, now)

  it('is what the last check found while that is recent', () => {
    expect(checked(null)).toBe('pending')
    expect(checked('2026-12-25T11:45:00Z')).toBe('ok')
    expect(checked('2026-12-25T11:45:00Z', 'transient')).toBe('unreachable')
    expect(checked('2026-12-25T11:45:00Z', 'credentials_invalid')).toBe('error')
  })

  it('is neither connected nor broken once the last check is more than an hour old', () => {
    expect(checked('2026-12-25T11:00:00Z')).toBe('ok')
    expect(checked('2026-12-25T10:59:59Z')).toBe('stale')
    expect(checked('2026-11-10T09:00:00Z')).toBe('stale')
    expect(checked('2026-11-10T09:00:00Z', 'transient')).toBe('stale')
    // Added long ago, and still no check: not "checking" for ever.
    const waiting = { lastCheckAt: null, lastError: null, updatedAt: '2026-12-24T12:00:00Z' }
    expect(serviceStatus(waiting, now)).toBe('stale')
  })
})

describe('checkResult', () => {
  it('is pending until the first check and then follows the error class', () => {
    expect(checkResult({ lastCheckAt: null, lastError: null })).toBe('pending')
    const at = '2026-11-01T12:00:00Z'
    expect(checkResult({ lastCheckAt: at, lastError: null })).toBe('ok')
    expect(checkResult({ lastCheckAt: at, lastError: 'version_unsupported' })).toBe('warning')
    expect(checkResult({ lastCheckAt: at, lastError: 'throttled' })).toBe('warning')
    expect(checkResult({ lastCheckAt: at, lastError: 'credentials_invalid' })).toBe('error')
    // The service cannot be called at all until the key is re-entered.
    expect(checkResult({ lastCheckAt: at, lastError: 'credentials_unreadable' })).toBe('error')
  })
})

describe('serviceErrorKey', () => {
  it('has a translation for every code the API and the check can return', () => {
    const codes = [
      'transient',
      'throttled',
      'credentials_invalid',
      'not_found',
      'rejected',
      'version_unsupported',
      'unknown',
      'credentials_unreadable',
      'adapter_unknown',
      'services.name_taken',
      'services.not_found',
      'services.secrets_unavailable',
      'validation.adapter_type',
      'validation.service_name',
      'validation.base_url',
      'validation.api_key',
      'validation.credential_required_for_new_origin',
    ]
    const errors: Record<string, string> = admin.services.errors
    for (const code of codes) {
      const key = serviceErrorKey(code).replace('services.errors.', '')
      expect(errors[key], code).toBeTruthy()
    }
  })
})

describe('servicesIntro', () => {
  it('names what the member has to do first, else what the cards wait for', () => {
    expect(servicesIntro([])).toBe('empty')
    expect(servicesIntro(['ready', 'ready'])).toBe('ready')
    expect(servicesIntro(['suspended', 'suspended'])).toBe('suspended')
    expect(servicesIntro(['ready', 'oldPassword', 'activate'])).toBe('activate')
    expect(servicesIntro(['ready', 'oldPassword', 'waiting'])).toBe('oldPassword')
    expect(servicesIntro(['ready', 'waiting'])).toBe('notYet')
    expect(servicesIntro(['undecided'])).toBe('notYet')
    expect(servicesIntro(['settingUp', 'ready'])).toBe('notYet')
  })
})

describe('safeHttpUrl', () => {
  it('links only web addresses', () => {
    expect(safeHttpUrl('https://kino.example.org')).toBe('https://kino.example.org/')
    expect(safeHttpUrl('http://192.168.1.4:8096')).toBe('http://192.168.1.4:8096/')
    expect(safeHttpUrl('javascript:alert(1)')).toBeNull()
    expect(safeHttpUrl('kino.local')).toBeNull()
  })
})

describe('sameOrigin (stored key never follows the URL to another server)', () => {
  it('compares scheme, host and port, not the path', () => {
    expect(sameOrigin('http://radarr:7878', 'http://radarr:7878/radarr')).toBe(true)
    expect(sameOrigin('http://radarr', 'http://radarr:80/')).toBe(true)
    expect(sameOrigin('HTTP://Radarr:7878', 'http://radarr:7878')).toBe(true)
    expect(sameOrigin('http://radarr:7878', 'http://radarr:7879')).toBe(false)
    expect(sameOrigin('http://radarr:7878', 'https://radarr:7878')).toBe(false)
    expect(sameOrigin('http://radarr:7878', 'http://evil:7878')).toBe(false)
  })

  it('treats an unparsable URL as another origin', () => {
    expect(sameOrigin('http://radarr:7878', 'radarr:7878')).toBe(false)
    expect(sameOrigin('', 'http://radarr')).toBe(false)
  })
})

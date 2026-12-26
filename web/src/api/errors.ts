import { useTranslation } from 'react-i18next'

import { useAdminBehind } from '@/auth/session'

import type { components } from './schema'

/** A failed API call with the machine-readable code from the server. */
export class ApiError extends Error {
  readonly code: string
  readonly status: number
  constructor(code: string, status: number) {
    super(code)
    this.code = code
    this.status = status
  }
}

export type Effect = components['schemas']['Effect']

/**
 * The action has consequences the admin must agree to first (409 `*.confirm_required`): nothing
 * changed; send it again with `confirm` after naming the `effects`.
 */
export class ConfirmRequired extends ApiError {
  readonly effects: Effect[]
  constructor(code: string, effects: Effect[]) {
    super(code, 409)
    this.effects = effects
  }
}

interface FetchResult<T> {
  data?: T
  error?: unknown
  response: Response
}

function codeOf(error: unknown): string {
  if (error && typeof error === 'object' && 'code' in error && typeof error.code === 'string') {
    return error.code
  }
  return 'unavailable'
}

function effectsOf(error: unknown): Effect[] | null {
  if (error && typeof error === 'object' && 'effects' in error && Array.isArray(error.effects)) {
    return error.effects as Effect[]
  }
  return null
}

/** The data of a successful openapi-fetch call; throws [`ApiError`] otherwise. */
export async function unwrap<T>(call: Promise<FetchResult<T>>): Promise<T> {
  const { data, error, response } = await call
  if (!response.ok) {
    const effects = response.status === 409 ? effectsOf(error) : null
    if (effects) throw new ConfirmRequired(codeOf(error), effects)
    throw new ApiError(codeOf(error), response.status)
  }
  return data as T
}

/** The error code of anything thrown by an API call. */
export function errorCode(error: unknown): string {
  return error instanceof ApiError ? error.code : 'unavailable'
}

/**
 * Translate an API error code into a sentence (`common:apiErrors.<code>`). Members read a neutral
 * sentence; an admin, also in member view, reads the `_admin` variant where one exists: which
 * service failed and where to fix it.
 */
export function useApiErrorCodeMessage() {
  const { t, i18n } = useTranslation()
  const admin = useAdminBehind()
  return (code: string): string => {
    const key = `apiErrors.${code}`
    if (admin && i18n.exists(`${key}_admin`)) return t(`${key}_admin` as 'apiErrors.unavailable')
    return i18n.exists(key) ? t(key as 'apiErrors.unavailable') : t('apiErrors.unavailable')
  }
}

/** Translate anything thrown by an API call, see [`useApiErrorCodeMessage`]. */
export function useApiErrorMessage() {
  const message = useApiErrorCodeMessage()
  return (error: unknown): string => message(errorCode(error))
}

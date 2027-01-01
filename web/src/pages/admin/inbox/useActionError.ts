import { useQueryClient } from '@tanstack/react-query'
import { createContext, useContext, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import type { AdminAttention } from '@/api/attention'
import { useApiErrorMessage } from '@/api/errors'
import { ATTENTION_KEY } from '@/lib/attention'
import { privateToast } from '@/lib/privateGate'

/** The entry of the Inbox an action belongs to; `null`: the same action on another page. */
export const InboxEntry = createContext<{ id: string; onGone: () => void } | null>(null)

/**
 * Why an action did not work: said where it was started or, if the admin has gone on to another
 * entry or this one is settled meanwhile, in a toast that names what it was about (`title`; `null`
 * for a private one or several).
 */
export function useActionError() {
  const { t } = useTranslation('admin')
  const errorMessage = useApiErrorMessage()
  const client = useQueryClient()
  const entry = useContext(InboxEntry)
  const [error, setError] = useState<string | null>(null)
  const here = useRef(false)
  useEffect(() => {
    here.current = true
    return () => {
      here.current = false
    }
  }, [])
  const fail = (e: unknown, title: string | null) => {
    const message = errorMessage(e)
    const list = client.getQueryData<AdminAttention>(ATTENTION_KEY)
    // The list is read again before a failure is told: its place may be about to go.
    const gone = entry !== null && list?.items.every(({ id }) => id !== entry.id) === true
    if (here.current && !gone) return setError(message)
    const text = t('inbox.rowError', { message })
    if (title === null) privateToast(text, {}, 'error')
    else toast.error(title, { description: text })
    if (gone) entry.onGone()
  }
  return { error, clear: () => setError(null), fail }
}

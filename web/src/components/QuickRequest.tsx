import { PlusIcon } from 'lucide-react'
import { type ReactNode, type RefObject, useLayoutEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { type TitleCard, useCreateRequest } from '@/api/discover'
import { useApiErrorMessage } from '@/api/errors'
import { ActionButton } from '@/components/ActionButton'
import { StateChip } from '@/components/StateChip'
import { Button } from '@/components/ui/button'
import { placesIn, RESULT_IN } from '@/lib/result'
import { cardState, type StateView } from '@/lib/states'
import { cn } from '@/lib/utils'

/**
 * The one action of a focused title (hero, preview card, info strip; A3, A4): its state chip once
 * it has one, else Request in Polaris (one gold per focused context). Movies and albums are
 * requested at once; a series opens its detail view to choose seasons. Nothing while the category
 * takes no requests. The request is a member's own and never private here: Discover and search show
 * no private titles.
 */
export function QuickRequest({
  card,
  requestable,
  onOpen,
  size = 'default',
  focusAfter,
  inert = false,
  renderState,
  className,
}: {
  card: TitleCard
  requestable: boolean
  onOpen: (card: TitleCard) => void
  size?: 'default' | 'sm'
  /** Where focus goes when the button gives way to the chip (never `<body>`). */
  focusAfter?: RefObject<HTMLElement | null>
  /** Out of the tab order (the preview card is for pointers only). */
  inert?: boolean
  /** Shows the state instead of the chip (the hero's status plaque), `arrival` on its element. */
  renderState?: (state: StateView, arrival: string | undefined) => ReactNode
  className?: string
}) {
  const { t } = useTranslation('member')
  const create = useCreateRequest()
  const errorMessage = useApiErrorMessage()
  // Until the lists come back with the new state, show what the server just said.
  const [done, setDone] = useState<StateView | null>(null)
  const state = cardState(card) ?? done

  // The press the state answers: what stands beside the button glides, and focus moves on.
  const [pressed, setPressed] = useState(false)
  const press = useRef<{ glide: () => void; hadFocus: boolean } | null>(null)
  const hasState = state !== null
  useLayoutEffect(() => {
    if (!hasState || !press.current) return
    const { glide, hadFocus } = press.current
    press.current = null
    glide()
    // Only if focus went with the button; meanwhile it may have moved on by itself.
    if (hadFocus && document.activeElement === document.body) focusAfter?.current?.focus()
  }, [hasState, focusAfter])

  if (state) {
    const arrival = pressed ? RESULT_IN : undefined
    if (renderState) return renderState(state, arrival)
    return <StateChip state={state} className={cn(size === 'sm' && 'text-xs', arrival)} />
  }
  // Artists are requested album by album; labels never (each of their albums is).
  if (!requestable || card.kind === 'artist' || card.kind === 'label') return null
  if (card.kind === 'series') {
    return (
      <Button
        variant="primary"
        size={size}
        className={className}
        tabIndex={inert ? -1 : undefined}
        onClick={() => onOpen(card)}
      >
        <PlusIcon aria-hidden />
        {t('discover.card.chooseSeasons')}
      </Button>
    )
  }
  return (
    <ActionButton
      variant="primary"
      size={size}
      className={className}
      tabIndex={inert ? -1 : undefined}
      busy={create.isPending}
      doing="requesting"
      onClick={(event) => {
        const button = event.currentTarget
        setPressed(true)
        press.current = {
          glide: placesIn(button.parentElement),
          hadFocus: button === document.activeElement,
        }
        create.mutate(
          { kind: card.kind, titleId: card.id },
          {
            onSuccess: ({ request }) => {
              const pending = request.state === 'pending_approval'
              setDone({ key: pending ? 'awaitingApproval' : 'approved' })
              toast(
                t(pending ? 'discover.card.requestedPending' : 'discover.card.requestedApproved', {
                  title: card.title,
                }),
              )
            },
            onError: (error) => {
              toast.error(errorMessage(error))
              press.current = null
              setPressed(false)
            },
          },
        )
      }}
      icon={<PlusIcon aria-hidden />}
    >
      {t('discover.card.request')}
    </ActionButton>
  )
}

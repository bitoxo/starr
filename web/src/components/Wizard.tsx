import { CheckIcon, ExternalLinkIcon } from 'lucide-react'
import { type ReactNode, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { ActionButton } from '@/components/ActionButton'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Button } from '@/components/ui/button'
import { Dialog, DialogBody, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { UnsavedChangesGuard } from '@/components/UnsavedChanges'
import { cn } from '@/lib/utils'

/*
 * A task in steps (design README, "Wizard"): for something with an order, where a step needs
 * explaining or happens elsewhere. The wizard knows steps, not what they are about: the flow that
 * uses it owns its data, decides which step is current and what next, back and close do.
 */

export interface WizardStep {
  id: string
  /** One word, shown in the list of steps. */
  label: string
  /** Whether a step before the current one was done (default) or skipped: the tick. */
  done?: boolean
  /** What to do in this step; gets the focus when the step comes up. */
  heading: string
  content: ReactNode
  /** Names the button that goes on. A step without it has none. */
  next?: string
  /** Whether the next step is open (default: yes). */
  ready?: boolean
  /** The step is done elsewhere: this link is the gold button, `next` stands beside it. */
  link?: { href: string; label: string }
  /** Nothing to do here but wait, or all done: closing is the gold button, `next` beside it. */
  close?: string
  /** One quiet way around the usual order, such as "I already have the file". */
  other?: { label: string; onClick: () => void }
}

export function Wizard({
  open,
  title,
  steps,
  current,
  onNext,
  onBack,
  onClose,
  onClosed,
  dirty = false,
  pending = false,
}: {
  open: boolean
  /** The whole task, above the steps. */
  title: string
  /** Two to five. */
  steps: WizardStep[]
  /** `id` of the step shown. */
  current: string
  onNext: () => void
  /** Without it there is no way back from this step. */
  onBack?: () => void
  onClose: () => void
  /** After the closing animation, for a flow that is only mounted while it is open. */
  onClosed?: () => void
  /** Closing would lose input: ask first. */
  dirty?: boolean
  /** `onNext` is at work. */
  pending?: boolean
}) {
  const { t } = useTranslation()
  const [asking, setAsking] = useState(false)
  const heading = useRef<HTMLHeadingElement>(null)
  const index = Math.max(
    0,
    steps.findIndex((s) => s.id === current),
  )
  const step = steps[index]
  const says = step?.heading
  // A new step, or a step that asks for something else now: whatever had the focus may be gone.
  // On opening the dialog moves the focus itself.
  useEffect(() => heading.current?.focus(), [current, says])
  if (!step) return null

  const close = () => (dirty ? setAsking(true) : onClose())
  const goldNext = !step.link && !step.close
  return (
    <>
      <Dialog open={open} onOpenChange={(next) => !next && close()}>
        <DialogContent
          aria-describedby={undefined}
          onOpenAutoFocus={(event) => {
            event.preventDefault()
            heading.current?.focus()
          }}
          onCloseAutoFocus={onClosed}
          className={cn(
            'lg:min-h-[min(36rem,calc(var(--safe-height)-48px))] lg:max-w-[42rem] lg:p-8',
            // The whole screen on touch layouts, so the buttons are always at the bottom edge.
            'max-lg:top-0 max-lg:left-0 max-lg:h-dvh max-lg:max-h-none max-lg:w-full max-lg:max-w-none max-lg:translate-x-0 max-lg:translate-y-0 max-lg:rounded-none max-lg:border-0',
            // Then it has to keep clear of the screen's edges itself.
            'max-lg:gutter-6 max-lg:px-gutter max-lg:pt-safe-6 max-lg:pb-[max(--spacing(6),var(--safe-bottom))] max-lg:*:safe-inherit',
          )}
        >
          <form
            noValidate
            className="flex min-h-0 flex-1 flex-col gap-6"
            onSubmit={(event) => {
              event.preventDefault()
              if (step.next && step.ready !== false && !pending) onNext()
            }}
          >
            <div className="flex shrink-0 flex-col gap-4">
              <DialogTitle className="pr-10 font-sans text-base font-semibold tracking-normal text-text-2 [font-stretch:100%]">
                {title}
              </DialogTitle>
              <Steps steps={steps} index={index} />
            </div>
            <DialogBody className="flex-1">
              <div
                key={step.id}
                className="flex flex-col gap-5 motion-safe:animate-in motion-safe:duration-(--dur-2) motion-safe:fade-in-0"
              >
                <h3
                  ref={heading}
                  tabIndex={-1}
                  className="type-display text-2xl font-bold text-balance text-text outline-none"
                >
                  {step.heading}
                </h3>
                {step.content}
              </div>
            </DialogBody>
            {/* Gold first: what the eye looks for and the keyboard reaches first. */}
            <div className="flex shrink-0 flex-col gap-2 sm:flex-row sm:flex-wrap sm:items-center">
              {step.link && (
                <Button asChild variant="primary">
                  <a href={step.link.href} target="_blank" rel="noreferrer">
                    {step.link.label}
                    <ExternalLinkIcon aria-hidden />
                    <span className="sr-only">{t('wizard.newTab')}</span>
                  </a>
                </Button>
              )}
              {step.close && (
                <Button type="button" variant="primary" onClick={close}>
                  {step.close}
                </Button>
              )}
              {step.next && (
                <ActionButton
                  type="submit"
                  variant={goldNext ? 'primary' : 'secondary'}
                  busy={pending}
                  disabled={step.ready === false}
                >
                  {step.next}
                </ActionButton>
              )}
              {onBack && (
                <Button type="button" variant="secondary" disabled={pending} onClick={onBack}>
                  {t('wizard.back')}
                </Button>
              )}
              {step.other && (
                <Button
                  type="button"
                  variant="ghost"
                  disabled={pending}
                  onClick={step.other.onClick}
                >
                  {step.other.label}
                </Button>
              )}
            </div>
          </form>
        </DialogContent>
      </Dialog>
      {open && dirty && <UnsavedChangesGuard when />}
      <ConfirmDialog
        open={open && asking}
        onOpenChange={setAsking}
        title={t('unsaved.title')}
        description={t('unsaved.description')}
        confirmLabel={t('unsaved.leave')}
        onConfirm={() => {
          setAsking(false)
          onClose()
        }}
      />
    </>
  )
}

/** Where one is: every label visible, finished steps ticked, the current one marked. */
function Steps({ steps, index }: { steps: WizardStep[]; index: number }) {
  const { t } = useTranslation()
  return (
    <ol aria-label={t('wizard.steps')} className="flex gap-1.5">
      {steps.map((step, i) => (
        <li
          key={step.id}
          aria-current={i === index ? 'step' : undefined}
          className={cn(
            'flex min-w-0 flex-1 flex-col gap-2 text-xs sm:text-sm',
            i === index ? 'font-semibold text-text' : 'text-text-2',
          )}
        >
          <span
            aria-hidden
            className={cn('h-1 rounded-full', i <= index ? 'bg-text' : 'bg-line')}
          />
          <span className="flex items-center gap-1 hyphens-auto">
            {i < index && step.done !== false && (
              <>
                <CheckIcon aria-hidden className="size-3.5 shrink-0" />
                <span className="sr-only">{t('wizard.done')}</span>
              </>
            )}
            <span className="min-w-0 break-words">{step.label}</span>
          </span>
        </li>
      ))}
    </ol>
  )
}

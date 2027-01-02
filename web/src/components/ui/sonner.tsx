import { Toaster as Sonner, type ToasterProps } from 'sonner'

import { useToastsClearOfPressed } from '@/lib/toastsClear'
import { useToastsInReach } from '@/lib/toastsReach'

// Clear of the menu, of a selection bar, of the screen's edges (`index.css`) and of the button just
// pressed.
const BOTTOM = 'max(var(--toast-bottom), var(--over-pressed, 0px))'

export function Toaster(props: ToasterProps) {
  useToastsClearOfPressed()
  useToastsInReach()
  return (
    <Sonner
      theme="dark"
      position="bottom-right"
      offset={{ bottom: BOTTOM, right: 'calc(var(--safe-right) + 24px)' }}
      mobileOffset={{
        bottom: BOTTOM,
        right: 'calc(var(--safe-right) + 16px)',
        left: 'calc(var(--safe-left) + 16px)',
      }}
      toastOptions={{
        classNames: {
          toast:
            'rounded-card! border! border-line! bg-night-2! text-text! font-sans! text-base! shadow-none!',
          description: 'text-text-2!',
        },
      }}
      {...props}
    />
  )
}

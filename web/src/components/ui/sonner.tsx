import { Toaster as Sonner, type ToasterProps } from 'sonner'

export function Toaster(props: ToasterProps) {
  return (
    <Sonner
      theme="dark"
      position="bottom-right"
      // Clear of the tab bar, of a selection bar and of the screen's edges (`index.css`).
      offset={{ bottom: 'var(--toast-bottom)', right: 'calc(var(--safe-right) + 24px)' }}
      mobileOffset={{
        bottom: 'var(--toast-bottom)',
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

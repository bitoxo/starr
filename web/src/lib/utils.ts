import { clsx, type ClassValue } from 'clsx'
import { extendTailwindMerge } from 'tailwind-merge'

/** tailwind-merge only knows Tailwind's default theme: the radius and easing tokens from
    `@theme` in `index.css` have to be named here, or `rounded-full` and `rounded-card` both
    stay on an element and the stylesheet order, not the call site, decides. */
const twMerge = extendTailwindMerge({
  extend: {
    theme: {
      radius: ['control', 'card', 'panel'],
      ease: ['playful'],
    },
  },
})

/** Merge Tailwind classes; later classes win over conflicting earlier ones. */
export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs))
}

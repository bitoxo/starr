import { useTranslation } from 'react-i18next'

const YOUTUBE_TERMS = 'https://www.youtube.com/t/terms'
const GOOGLE_PRIVACY = 'https://policies.google.com/privacy'

/** The terms and the privacy policy whoever plays a trailer is under, side by side. */
export function YouTubeTerms() {
  const { t } = useTranslation('common')
  return (
    <p className="flex flex-wrap gap-x-4 gap-y-1 text-sm">
      {[
        { href: YOUTUBE_TERMS, label: t('youtube.terms') },
        { href: GOOGLE_PRIVACY, label: t('youtube.privacy') },
      ].map(({ href, label }) => (
        <a
          key={href}
          href={href}
          target="_blank"
          rel="noopener noreferrer"
          className="inline-flex items-center rounded-control text-text underline decoration-line underline-offset-2 hover:decoration-text max-lg:min-h-11"
        >
          {label}
        </a>
      ))}
    </p>
  )
}

import i18n from 'i18next'
import { initReactI18next } from 'react-i18next'

import { namespaces, resources } from './locales'

// Starts in English; `lib/language.ts` switches to the person's or the browser's language.
void i18n.use(initReactI18next).init({
  lng: 'en',
  fallbackLng: 'en',
  defaultNS: 'common',
  ns: namespaces,
  resources,
  interpolation: { escapeValue: false },
})

// Screen readers, hyphenation and spell checking follow the UI language.
i18n.on('languageChanged', (lng) => {
  if (typeof document !== 'undefined') document.documentElement.lang = lng
})

export default i18n

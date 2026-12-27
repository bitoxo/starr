/*
 * The pages of the documentation the app links to. `docs/site/scripts/check-app-links.mjs` reads
 * both lists and fails when a page or a heading is gone; it runs in plain Node, so these files
 * import nothing from the app. Pages for admins only are in `admin.ts`, which members never load.
 */

/** Where the documentation is published, the same as `url` in `docs/site/astro.config.mjs`. */
export const DOCS_SITE = 'https://bitoxo.github.io/starr'

/** For members and for everybody who isn't signed in. Each has its text in `common:docs`. */
export const DOCS = {
  lockedOut: '/troubleshooting/#locked-out-as-admin',
  myServices: '/using-starr/#your-services-and-your-one-password',
  ownApp: '/using-starr/#open-titles-in-your-own-app',
  listening: '/your-listening/',
  mixes: '/your-listening/#turn-on-mixes',
} as const

export type DocsTopic = keyof typeof DOCS

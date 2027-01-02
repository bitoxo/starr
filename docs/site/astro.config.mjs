import starlight from '@astrojs/starlight'
import { defineConfig } from 'astro/config'
import starlightLinksValidator from 'starlight-links-validator'
import { beta, release, starrDocs } from './integration.mjs'

// Where the site is published. A domain of its own is a change of this line:
// everything else (base path, links, search) follows from it.
const url = new URL('https://bitoxo.github.io/starr')

const repo = 'https://github.com/bitoxo/starr'

export default defineConfig({
  site: url.origin,
  base: url.pathname,
  trailingSlash: 'always',
  // Before Starlight: the link check must see the links with their base path.
  integrations: [
    starrDocs(),
    starlight({
      title: 'Starr docs',
      description: 'Documentation for Starr, one front door for your media stack.',
      logo: {
        dark: './src/assets/starr-mark.svg',
        light: './src/assets/starr-mark-on-light.svg',
        alt: '',
      },
      favicon: '/favicon.svg',
      // One language, at the root. A second one is an entry here and a folder
      // below src/content/docs; the switch appears by itself.
      defaultLocale: 'root',
      locales: { root: { label: 'English', lang: 'en' } },
      social: [{ icon: 'github', label: 'Starr on GitHub', href: repo }],
      editLink: { baseUrl: `${repo}/edit/main/docs/site/` },
      customCss: [
        '@fontsource-variable/bricolage-grotesque/standard.css',
        '@fontsource-variable/instrument-sans/wdth.css',
        './src/styles/starr.css',
      ],
      // Commands stand in a plain box, not in a drawn terminal window.
      expressiveCode: { defaultProps: { frame: 'none' } },
      components: {
        SiteTitle: './src/components/SiteTitle.astro',
        ThemeProvider: './src/components/ThemeProvider.astro',
      },
      // Only pages that exist: an unknown slug fails the build.
      sidebar: [
        { label: 'Start', items: [{ label: 'Home', slug: 'index' }, 'quick-start', 'what-starr-touches', 'coming-from-seerr'] },
        {
          label: 'Run Starr',
          items: ['install', 'reverse-proxy', 'two-containers', 'backups', 'updates'],
        },
        {
          label: 'Connect your stack',
          items: [
            'movies-and-series',
            'jellyfin-and-emby',
            'music',
            'music-without-lidarr',
            'leaving-lidarr',
            'sorter',
            'musicbrainz-mirror',
            'podcasts',
          ],
        },
        {
          label: 'Look after it',
          items: ['categories', 'members', 'accounts', 'notifications', 'plays-and-mixes', 'private-category'],
        },
        { label: 'For members', items: ['using-starr', 'your-listening'] },
        { label: 'Reference', items: ['services', 'own-service', 'build-an-adapter', 'troubleshooting', 'configuration'] },
      ],
      plugins: [starlightLinksValidator()],
    }),
  ],
  vite: { define: { __STARR_RELEASE__: JSON.stringify(release), __STARR_BETA__: JSON.stringify(beta) } },
})

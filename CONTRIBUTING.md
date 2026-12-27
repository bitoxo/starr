# Contributing

Thanks for looking. Starr has one maintainer, so clear bug reports, well-described problems, testing against your own stack and review of the security-relevant parts help most.

- **Bugs** go to a [bug report](https://github.com/bitoxo/starr/issues/new?template=bug_report.yml), **ideas** to a [feature request](https://github.com/bitoxo/starr/issues/new?template=feature_request.yml): describe the problem, not only the fix. 👍 the requests you want too; I sort by them and label new ones within a week.
- **Questions** go to [Discussions › Q&A](https://github.com/bitoxo/starr/discussions/categories/q-a), **security problems** [privately](SECURITY.md), never to a public issue.
- **Code:** open an issue first for anything bigger than a bug fix. Larger features get a short written spec in the issue, which the maintainer accepts before code is written; new crates, core traits or large dependencies need agreement first. Tests first for logic and bug fixes, `just check` passes, one concern per pull request, [Conventional Commits](https://www.conventionalcommits.org/) title.
- **Changelog:** a change users or admins notice adds a small file in [`changelog.d/`](changelog.d/README.md), at most 30 words per entry; don't edit `CHANGELOG.md`, so pull requests don't conflict there.
- **Documentation** lives in `docs/site/` as plain Markdown, one file per page in `src/content/docs/`; the configuration page is generated from `config.rs`, so change it there and run `just gen-config-docs`. `just docs` shows the site with live reload, `just docs-check` checks variable names, links and anchors. Write links from the root of the site (`/configuration/`), and mark what is not in a release yet with "From the next release", or with its number if that is decided ("From 0.17.0"). Whoever changes a feature updates its page in the same pull request, or says there why not. How to set something up belongs on the site; a topic without a page there stays in the [README](README.md#good-to-know) until it has one.
- **AI tools** are fine; Starr itself is built with Claude Code. Say in the pull request how you used them, and understand every line well enough to explain it in your own words. Unreviewed bulk output gets closed.

## Translating

The web UI's strings live in `web/src/locales/`, one folder per language with one JSON file per area (`common`, `auth`, `member`, `admin`). To add a language:

1. Copy `web/src/locales/en/` to a folder named after the language code (say `web/src/locales/fr/`) and translate the values. Keep the keys, every `{{variable}}` and every markup tag; give each counted string exactly the plural forms your language uses (`_one`, `_few`, `_many`, `_other`, …), adding missing ones and dropping the rest.
2. Keep a `GLOSSARY.md` next to the files, like [the German one](web/src/locales/de/GLOSSARY.md): the words Starr uses for requests, members, categories and so on, and the tone, so every string says the same thing the same way.
3. `just check` runs a parity test that lists every missing or extra key, changed variable and missing plural form. Partial work is welcome in a pull request, but a language ships only once it is complete.
4. To ship it, add an `index.ts` like `web/src/locales/de/index.ts`, add the language to `languages` and `loaders` in `web/src/locales/index.ts` and to `UI_LANGUAGES` in `crates/starr-server/src/api/common.rs` (a test checks both lists match). It then appears in everyone's language setting.

Emails are English for now.

Development setup is in the [README](README.md#contributing). By contributing you agree that your contribution is licensed under [GPL-3.0-or-later](LICENSE).

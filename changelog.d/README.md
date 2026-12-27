# Changelog fragments

Every change users or admins notice adds one small file here instead of a line in [CHANGELOG.md](../CHANGELOG.md). Two pull requests then never edit the same lines, so they do not conflict.

**Name:** `<slug>.<kind>.md`. The slug says what it is about, in lowercase letters, digits and hyphens, and belongs to this one change (the branch topic works well, the name of a page does not). A change of two kinds adds two files. The kinds, in the order they appear in a release:

| Kind | For |
|---|---|
| `update` | what an admin must do or know before updating: a new host to allow, a new limit, more disk space. Only when there is something. |
| `added`, `changed`, `fixed`, `removed`, `security` | what is different for the people who use or run Starr |

**Content:** one line per entry, mostly one entry per file:

```markdown
- **Name**: what is different. (#80)
```

- The name comes first and is what readers scan for: the feature, page or job, as the UI calls it.
- **At most 30 words**, one or two sentences. Say what readers can do now or what no longer goes wrong. How it is built, API fields, migrations and edge cases belong in the pull request; how to set it up belongs on the [documentation site](https://bitoxo.github.io/starr/), linked by its full address (`https://bitoxo.github.io/starr/backups/`). A topic that has no page there yet stays in the README (`https://github.com/bitoxo/starr#announcements`).
- The issue goes at the very end, if there is one that fits; several as `(#80, #81)`. Leave out the pull request: its number is added at release time.

Good, `request-sorting.added.md`:

```markdown
- **Sort requests**: by date, title or member, and the page remembers your choice. (#80)
```

Bad: no name, nothing to scan for, and details nobody needs in order to decide whether to update:

```markdown
- The page that lists the requests of all members now has a select field with which they can be sorted by the date they were made, by title or by member, for which `GET /api/v1/requests` takes a new parameter `sort` and a migration adds an index; the choice is kept in the browser, and requests without a date come last.
```

`just check` checks names, format and length. Changes nobody notices (refactoring, tests, CI) need no file.

## At a release

`just changelog` moves all fragments into `## Unreleased` of the changelog, under the heading of their kind and sorted by file name, and deletes them. It links every entry to the pull requests that wrote it, found through the squash commits (`… (#123)`), and to its issues. A fragment renamed after its merge loses the link to its first pull request.

The whole release stays within **300 words**, with an intro of **at most 40** (none for a patch release). If it gets longer, merge related entries, small fixes first, and keep all their links.

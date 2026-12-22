# Changelog fragments

Every change users or admins notice adds one small file here instead of a line in [CHANGELOG.md](../CHANGELOG.md). Two pull requests then never edit the same lines, so they do not conflict.

**Name:** `<slug>.<kind>.md`. The slug says what it is about, in lowercase letters, digits and hyphens, and belongs to this one change (the branch topic works well, the name of a page does not). The kind is one of `added`, `changed`, `fixed`, `removed`, `security`. A change of two kinds adds two files.

**Content:** the finished changelog entry, one line starting with `- `. Say what is different for the reader, not how it is built. Several entries of one kind are several lines.

For example `changelog.d/request-sorting.added.md`:

```markdown
- Requests can be sorted by the date they were made.
```

`just check` checks names and format. Changes nobody notices (refactoring, tests, CI) need no file.

For a release, `just changelog` moves all fragments into `## Unreleased` of the changelog, under the heading of their kind and sorted by file name, and deletes them.

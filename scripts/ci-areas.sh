#!/usr/bin/env bash
# Which CI jobs a change needs (.github/workflows/ci.yml, job `changes`).
#
#   git diff --name-only --no-renames A B | scripts/ci-areas.sh
#   scripts/ci-areas.sh --code
#   scripts/ci-areas.sh --test
#
# Reads changed paths, prints `rust=true|false` and `web=true|false`; both
# false: only text or the documentation site changed (which has a workflow of
# its own, docs.yml). Only paths known to be harmless for an area skip
# it, everything else (workflows, justfile, scripts, new top-level files)
# runs all.
#   rust  format, clippy, tests, API types, rollback check
#   web   format, lint, typecheck, tests, build
# With --code it prints a hash of every file of HEAD that needs a job: the
# same as long as only text changes.
set -euo pipefail

area() { # path -> none, rust, web or all
  case "$1" in
    # Generated from config.rs; a Rust test compares it.
    docs/configuration.md) echo rust ;;
    # Prettier checks the Markdown beside the web sources too.
    web/src/*.md) echo web ;;
    *.md | docs/images/*) echo none ;;
    docs/site/*) echo none ;;
    # The rust job compares them with the server, and runs their own tests.
    examples/adapter/*) echo rust ;;
    # The API types check (in the rust job) reads the generated types and
    # uses the generator pinned in package.json and the lock file; a Rust
    # test reads the list of languages.
    web/src/api/schema.d.ts | web/package.json | web/pnpm-lock.yaml | web/src/locales/index.ts) echo all ;;
    web/src/* | web/public/* | web/index.html) echo web ;;
    # The server embeds web/dist, but these jobs build it with an empty one.
    crates/* | Cargo.toml | Cargo.lock | .cargo/* | rust-toolchain.toml | rustfmt.toml | clippy.toml | deny.toml) echo rust ;;
    *) echo all ;;
  esac
}

areas() {
  local path rust=false web=false
  while IFS= read -r path; do
    case "$(area "$path")" in
      rust) rust=true ;;
      web) web=true ;;
      all) rust=true web=true ;;
    esac
  done
  printf 'rust=%s\nweb=%s\n' "$rust" "$web"
}

code() {
  local entry
  git ls-tree -r --full-tree HEAD | while IFS= read -r entry; do
    [ "$(area "${entry#*$'\t'}")" = none ] || printf '%s\n' "$entry"
  done | git hash-object --stdin
}

self_test() {
  local want paths got failed=0
  while read -r want paths; do
    got=$(tr ' ' '\n' <<<"$paths" | areas | tr '\n' ' ')
    case "$want" in
      none) want="rust=false web=false " ;;
      rust) want="rust=true web=false " ;;
      web) want="rust=false web=true " ;;
      all) want="rust=true web=true " ;;
    esac
    [ "$got" = "$want" ] || { echo "$paths: $got, expected $want"; failed=1; }
  done <<'CASES'
none README.md changelog.d/x.fixed.md docs/images/a/b.png
none docs/site/astro.config.mjs docs/site/pnpm-lock.yaml docs/site/src/content/docs/index.md
none docs/own-service.md examples/adapter/README.md
rust examples/adapter/adapter.py
rust examples/adapter/exchanges.json
rust docs/configuration.md
rust docs/configuration.md docs/site/package.json
rust crates/starr-db/migrations/1_x.sql README.md
rust Cargo.lock
web web/src/pages/Home.tsx CHANGELOG.md
web web/src/locales/de/member.json
web web/src/locales/de/GLOSSARY.md
all web/src/pages/Home.tsx crates/starr-core/src/lib.rs
all web/src/api/schema.d.ts
all web/src/locales/index.ts
all web/pnpm-lock.yaml
all web/vite.config.ts
all .github/workflows/ci.yml
all justfile
all scripts/rollback-check.sh
all .github/workflows/docs.yml
all docs/something-new.py
all something-new
CASES
  [ "$failed" = 0 ] && echo "ci-areas: ok"
  return "$failed"
}

case "${1:-}" in
  --test) self_test ;;
  --code) code ;;
  *) areas ;;
esac

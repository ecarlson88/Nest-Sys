<!--
Title: `subsys: lowercase imperative summary` (see AGENTS.md). PRs are
squash-merged, so the title becomes the commit subject on main.
-->

## Description

<!-- One or two sentences: what this changes and why. Link the issue it closes. -->

## Testing

<!-- How you verified it: on which unit, what you tried there, and the
browser simulator if used. -->

## Checklist

- [ ] One self-contained change; each commit builds and passes its tests.
- [ ] `cargo test --workspace --locked` and `cargo clippy --workspace --locked --all-targets -- -D warnings` pass.
- [ ] `pre-commit run --all-files` passes.
- [ ] An app: `tools/launcher/APPS.md`'s "Before calling an app done" is checked on a unit, or what was not is named.
- [ ] No firmware dumps, credentials, keys, addresses, logos or private device logs are committed.

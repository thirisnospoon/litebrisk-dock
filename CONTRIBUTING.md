# Contributing

Bug reports and pull requests are welcome. For anything larger than a fix, open an issue
first so we can agree on the approach.

## Before a pull request

All of these run in CI and must pass:

```
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo xtask layers
cargo xtask notices --check
cargo deny check
cargo xtask budget --build
```

- `cargo xtask layers` checks which crates may depend on which
  ([docs/architecture.md](docs/architecture.md)).
- `cargo xtask notices` regenerates `THIRD-PARTY-NOTICES.txt`; run it after changing
  dependencies and commit the result.
- `cargo xtask update-key FILE` makes the key that signs updates, and `cargo xtask dist --key
  FILE` signs the setup with it ([ADR 0014](docs/adr/0014-updates.md)). Only a maintainer needs
  these.
- `cargo xtask budget` measures the release build against [docs/budget.md](docs/budget.md).
  It hides the taskbar while the dock runs and gives it back after. A change that goes over
  a limit needs a reason in the pull request.

## Experimenting

Set `LITEBRISK_DOCK_DATA` to a scratch folder so the dock does not touch your real
settings. If the taskbar stays hidden after an experiment, run
`litebrisk-dock.exe --restore-taskbar` with the same variable set.

## Code

- Rules without I/O (layout, springs, the restart policy) go in `domain` and are tested
  there. Animation is a function of time and input; the platform side only applies it.
- Every Windows API call and every `unsafe` block lives in `crates/platform`, each block
  with a `// SAFETY:` comment. Handles and COM objects are owned by types that release them.
- The UI thread never waits on the shell, the disk or another process.
- Messages from other processes are hints: read the current state again.
- No `unwrap` on data from disk, the shell or another process.
- A decision that changes a trust boundary, the data model or a process the app starts gets
  an ADR in [docs/adr](docs/adr) before the code.

## Commits

One logical change per commit. The subject is short and says what changed ("Dock: keep the
edge reserved after Explorer restarts"); the body, when there is one, says why.

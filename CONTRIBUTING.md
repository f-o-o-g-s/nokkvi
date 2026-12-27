# Contributing to Nokkvi

This is a personal project I use daily. Contributions are welcome, but review might be slow since it's just me.

Please read the [AI Disclosure](#ai-disclosure) section before diving in.

## Expectations

- **I only merge what I use:** Because I maintain this codebase through prompts and testing, every new feature is something I have to maintain long-term. I generally only merge changes that fit my daily workflow. If you want to build something huge or very specific (like full Windows support or a totally new layout), it might be better to fork the project!
- **Bug reports are as good as code:** Not a programmer? Neither am I. If you find a bug, just opening an issue with clear steps to reproduce it is incredibly helpful.
- **Things might break:** This is my daily driver, but it's a hobby project. I might overhaul the UI or break features on a whim. There are no stability guarantees here.

## Getting Started

### Prerequisites

- Rust toolchain via [rustup](https://rustup.rs/) (stable + nightly)
- System dependencies (Arch Linux): `pacman -S pipewire alsa-lib fontconfig pkgconf cmake clang`

### First-time setup

After cloning, point git at the repo's hook directory once:

```bash
git config --local core.hooksPath .githooks
```

The pre-commit hook (`.githooks/pre-commit`) keeps the Navidrome/PipeWire version pins in `README.md` current, refuses `CHANGELOG.md` bullets over 25 words, and refuses a minor/major version bump that hasn't archived the previous minor's `CHANGELOG.md` entries. Without this config line set, the hook silently does nothing.

### Build & Test

```bash
cargo build                                            # Debug build
cargo build --release                                  # Release build
cargo test --workspace                                 # Run tests (all three crates)
cargo clippy --workspace --all-targets -- -D warnings  # Lint (CI fails on any warning)
cargo +nightly fmt --all                               # Format (nightly required)
```

All of these checks need to pass before submitting a PR.

The tests never touch your own nokkvi config, database or cache. They run on a throwaway folder in your temp dir (`nokkvi-test-<pid>`), so they start from the defaults on every machine. They also stay off the network: they only talk to small servers they start on your own machine. Both only hold for a normal test run: `cargo test --release` reads and writes your real files and can reach the network, so leave `--release` off. The few that do need the internet are marked ignored and only get out with `NOKKVI_LIVE_NETWORK=1`.

Formatting uses **nightly rustfmt** with a custom `rustfmt.toml` (100-char lines, crate-level import merging). Install nightly with `rustup toolchain install nightly` if you don't have it.

## Good Contributions

- Bug fixes, especially edge cases, panics, or rendering issues
- Performance improvements (this is an audio app, latency matters)
- Documentation, screenshots, user guides
- New themes in `themes/`

## Things to Avoid

- Major architectural changes without opening an issue first
- Adding new dependencies unless truly necessary
- Breaking the TEA pattern (every view uses The Elm Architecture)
- `.unwrap()` in production code

## Debug logging

Nokkvi writes a per-session log to `~/.local/state/nokkvi/nokkvi.log` (truncated on each launch). For deeper debugging, set `RUST_LOG` before launching:

```bash
RUST_LOG=trace nokkvi
RUST_LOG=nokkvi_data::audio=trace,nokkvi=debug nokkvi   # narrower
```

Attach the log file when filing an issue.

## Submitting Changes

1. Fork the repo and create a feature branch
2. Make your changes
3. Make sure `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo +nightly fmt --all -- --check` pass
4. Open a PR clearly explaining **what** you did and **why**. Since I rely on AI to help me review code, good comments and a clear PR description make things way easier for me.

## AI Disclosure

**This project is entirely AI-generated.** All the code was written by AI (primarily Claude) with my direction. I'm not a developer. I come up with the ideas, test things, and steer the project, but I don't write code.

What that means in practice:

- There are probably patterns in here that experienced developers would do differently. That's fine.
- If you spot something that could be better, PRs or issues explaining the "why" are appreciated.
- I use this as my daily music player and it works great for me, but no professional developer has reviewed the codebase.
- AI-generated contributions are fine too. Use whatever tools you want.

## Code of Conduct

Be kind, be constructive, be patient. This is a hobby project. Life comes first.

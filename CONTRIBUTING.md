# Contributing

Thanks for helping with Sungma. This file says how to report a problem, propose a change, and what a pull request needs before it merges. Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md).

## Reporting a bug or asking for a feature

Open a [GitHub issue](https://github.com/dzong-labs/Sungma/issues). For a bug, give the version or commit, the namespace and fact documents that show it, what you expected and what happened.

A question about using Sungma, or an idea that isn't a concrete request yet, goes to [GitHub Discussions](https://github.com/dzong-labs/Sungma/discussions). Issues are for bugs and for work that is agreed or ready to agree on.

A security flaw goes through [SECURITY.md](SECURITY.md) instead, never a public issue. A barrier for someone using assistive technology goes through [ACCESSIBILITY.md](ACCESSIBILITY.md).

## Proposing a change

For anything larger than a small fix, open an issue first so we can agree on the design before you write the code. Issues labeled [good first issue](https://github.com/dzong-labs/Sungma/labels/good%20first%20issue) are small and self-contained.

Then send a pull request against `main`. Each pull request is squashed into one commit, so its title becomes the commit message. Write it in the imperative and say what changes, as the existing history does: "Add Author: sign-in, Home and sign-out behind the BFF".

## What a pull request needs

CI's `passed` check must succeed. It runs these, and the hooks run most of them locally:

- Formatting: `cargo fmt --all --check`.
- Lints: `cargo clippy --workspace --all-targets --all-features` with warnings denied. The workspace denies `unsafe`, `unwrap`, `expect`, `panic!`, indexing and their kin, in tests and testkits as well: failures are values. The fuzz targets, outside the workspace, fail by panicking, as libFuzzer expects. A test returns a `Result` and propagates with `?`, and fails through `assert!` and its kin. An exception is an `#[expect]` on the one item that needs it, with its reason, such as a test that checks recovery from a panic. Every crate must inherit the workspace lints.
- Docs: `cargo doc --workspace --no-deps` with warnings denied.
- Tests: `cargo test --workspace`, in the dev and release profiles, with DynamoDB Local.
- Coverage: line coverage stays at or above 95%, measured with `cargo llvm-cov`.
- Mutation testing: no mutant of a line the pull request changes survives `cargo mutants`.
- Dependency audit: `cargo audit --deny warnings`, and again with `--file fuzz/Cargo.lock`, since the fuzz crate keeps its own lockfile.
- Dependency graph: `cargo deny --locked check bans licenses sources`, under the rules in `deny.toml`.
- Fuzzing: every target under `fuzz/` for 30 seconds, with `scripts/fuzz.sh`.
- CodeQL, for the Rust code, Author's scripts and templates, and the workflows.
- Sign-off: every commit is signed off by its author, as [License](#license) describes. The `DCO` check verifies it on every pull request; only Dependabot's own commits, on pull requests it opened, are exempt.

Enable the hooks once per clone:

```sh
git config core.hooksPath .githooks
```

The prepare-commit-msg hook signs off each commit, and the commit-msg hook requires a `Fixes #N` line naming the issue the change implements, or `Fixes N/A` when there is none. The `Issue` check holds each pull request's description to the same rule. The pre-commit and pre-push hooks start DynamoDB Local in podman with `scripts/dynamodb.sh`, and the pre-push hook needs `cargo-llvm-cov`, `cargo-audit` and `cargo-deny`. Mutation testing runs in CI, or locally on Linux in podman with `scripts/linux.sh mutants`, which like CI tests only the lines changed since the branch left `origin/main`. Install cargo-mutants into the container's tools volume once with `scripts/linux.sh install --locked --root /tools cargo-mutants@27.1.0`.

## Tests

Tests come with the change, written first where you can. New behaviour gets tests of that behaviour, and a bug fix gets a test that fails without the fix. Each crate's own tests cover its own code, because each mutant runs only its crate's tests. A pull request that adds functionality without tests won't merge.

## Code

- No `unsafe`: the workspace forbids it.
- Time comes from `bounded-clock`'s `TimeSource` and `Clock`, never `SystemTime` directly, so tests can control it.
- Never commit a real key, token or client secret. Tests generate their keys and certificates at run time, and `scripts/rauthy.sh` writes its development secrets to the Git-ignored `.rauthy` folder.
- Cryptography goes through the existing libraries (`rustls`, `aes-siv`, `openidconnect`). Don't implement a primitive.
- A new dependency needs a reason in the pull request. Prefer well-maintained crates with few dependencies of their own.
- Author's htmx is vendored as published, `htmx.min.js` 2.0.11 in `crates/sungma-author/static`. To update it, replace the file with the release's `dist/htmx.min.js` unchanged and give the version in the pull request.
- A change in how Author looks or reads follows [ACCESSIBILITY.md](ACCESSIBILITY.md).
- A change a user can see updates the [README](README.md) or the [specs](docs/specs). Its pull request title becomes its line in the release notes on [GitHub Releases](https://github.com/dzong-labs/Sungma/releases), so write the title for a user.

## License

Sungma is licensed under [Apache-2.0](LICENSE). By sending a pull request you agree that your contribution is licensed under the same terms, as section 5 of the license says.

Each commit must be signed off under the [Developer Certificate of Origin](https://developercertificate.org): a `Signed-off-by` line with your name and email certifies that you have the right to submit the change under the project's license. `git commit -s` adds the line, and so does the prepare-commit-msg hook in `.githooks`. A commit without it fails the `DCO` check.

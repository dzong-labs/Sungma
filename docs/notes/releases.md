---
title: A release is a signed tag on main, built and signed by the release workflow
type: note
summary: The maintainer pushes a signed version tag on a main commit; the release workflow builds the binaries and the image from a clean tree, signs each with a keyless GitHub artifact attestation, and puts them on a draft release that the maintainer reviews and publishes. A published version is never changed.
status: evolving
created: 2026-12-02
---

# A release is a signed tag on main, built and signed by the release workflow

No release is built on a developer's machine. The maintainer tags a commit on `main`, and `.github/workflows/release.yml` builds, signs and publishes it. A tag ruleset, "release tags", lets only repository admins create, move or delete a `v*` tag, so no other account, token or app can start a release. [GOVERNANCE.md](../../GOVERNANCE.md) assigns the job to the maintainer, and [SECURITY.md](../../SECURITY.md#verifying-a-release) tells users how to verify what ships.

## Cutting a release

1. Pull `main` and tag the commit to release with a signed, annotated tag, then push the tag:

   ```sh
   git switch main && git pull
   git tag -s v0.1.0 -m "Sungma 0.1.0"
   git push origin v0.1.0
   ```

2. The release workflow runs on the tag. When it finishes, a draft release holds the binaries and their `SHA256SUMS`, with notes GitHub generated from the merged pull requests.
3. Edit the draft's notes for people who run Sungma: what changed, and how to move existing namespace and fact documents across any breaking change. Then publish it.

Sungma follows [Semantic Versioning](https://semver.org). Before 1.0, a change that breaks the documents or the API bumps the minor version, `0.1.0` to `0.2.0`; anything else bumps the patch version.

## What the workflow does

Three jobs run on the tag, each with only the permissions it needs. The `main` job refuses the tag unless its commit is on `main`; the other two run only if it passes.

The `binary` job:

1. Refuses a tag that already has a release, draft or published.
2. Builds `sungma-check`, `sungma-read`, `sungma-write` and `sungma-author` with `scripts/release-build.sh`: locked dependencies, paths remapped, no build cache. It is the same build that `scripts/reproducible.sh` checks weekly, so anyone can rebuild the tagged commit and get the same bytes.
3. Names each binary `<name>-x86_64-linux` and writes `SHA256SUMS`.
4. Signs them all with a GitHub artifact attestation, and keeps the signed bundle as `sungma.intoto.jsonl`.
5. Creates a draft release with the binaries, `SHA256SUMS` and the bundle.

The `image` job:

1. Refuses an image tag that already exists in the registry.
2. Builds the `Containerfile`, which holds all four binaries, and pushes `ghcr.io/dzong-labs/sungma:<tag>`.
3. Signs the image's digest with a GitHub artifact attestation, stored beside the image in the registry.

## How signing works

An artifact attestation is a Sigstore signature over a provenance statement: which repository, workflow, commit and run built the file. The workflow gets a short-lived certificate for its own identity from GitHub's Sigstore instance, signs with it, and discards it. No long-lived signing key exists, so there is none to store, rotate, leak or hand to a successor.

A user checks a file with `gh attestation verify`, pinned to this repository and the release workflow, as SECURITY.md shows. The check fails unless the file was built and signed by `release.yml` in `dzong-labs/Sungma`.

The tag is signed separately, by the maintainer's own key, so `git tag -v` and GitHub's "Verified" badge show who cut the release. That key signs only the tag, never the artifacts.

## One-time setup

- A signing key for tags. With SSH: `git config --global gpg.format ssh` and `git config --global user.signingkey ~/.ssh/id_ed25519.pub`, and the public key added to GitHub as a signing key.
- After the first release, make the `sungma` package on GHCR public. GHCR creates a new package private.

## If a run fails

A version's files are signed once. If the `binary` job fails after creating the draft, delete the draft release, which is never public, then run the failed jobs again. A re-run builds the tagged commit, `release.yml` included, so if the cause was in the repository, merge the fix, delete the draft release and the tag, and tag again. A published release, or an image tag already in the registry, stays as it is; a fix ships as a new version.

A run that fails after signing but before creating the draft leaves an attestation with no release, so that version's files are signed twice when the job runs again.

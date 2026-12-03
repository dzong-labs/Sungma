# Governance

Sungma has one maintainer, Mark Lauter ([@marklauter](https://github.com/marklauter)), who makes the project's decisions. This file says how decisions are made, who holds which role, and how the project continues if the maintainer can't.

## How decisions are made

- A bug report or a concrete request is an [issue](https://github.com/dzong-labs/Sungma/issues). A question, or an idea that isn't a request yet, is a [discussion](https://github.com/dzong-labs/Sungma/discussions).
- A design change is agreed in its issue before code is written, as [CONTRIBUTING.md](CONTRIBUTING.md) asks. The maintainer decides, giving the reasons in the issue. Settled designs are written down in [docs/specs](docs/specs) and [docs/notes](docs/notes).
- Every change reaches `main` through a pull request that passes CI's required checks. The maintainer decides whether it merges.
- The [roadmap](docs/roadmap.md) records what is planned for the next year and what is not planned. The maintainer changes it as plans change.

## Roles

- **Maintainer:** Mark Lauter. Reviews and merges pull requests, sets the roadmap, triages issues and discussions, receives and handles vulnerability reports as [SECURITY.md](SECURITY.md) describes, handles accessibility reports as [ACCESSIBILITY.md](ACCESSIBILITY.md) describes, enforces the [code of conduct](CODE_OF_CONDUCT.md), and publishes releases. Holds admin access to the repository as an owner of the dzong-labs organization.
- **Contributor:** anyone who opens an issue, a discussion or a pull request, following [CONTRIBUTING.md](CONTRIBUTING.md) and the code of conduct.

A contributor with a record of accepted changes can be invited to become a maintainer. With a second maintainer, pull requests will need an approving review from a maintainer other than their author.

## Releasing

The maintainer cuts a release by pushing a version tag, such as `v0.1.0`, signed with `git tag -s`. The [release workflow](.github/workflows/release.yml) builds the binaries and the container image, signs each with an artifact attestation, and puts the binaries and their `SHA256SUMS` on a draft GitHub release. The maintainer reviews the draft's notes and publishes it. [SECURITY.md](SECURITY.md#verifying-a-release) says how to verify a release. [docs/notes/releases.md](docs/notes/releases.md) explains how a release is cut, built and signed.

## Continuity

What the project has, and still needs, to continue if the maintainer dies, is incapacitated, or stops working on it:

- **The organization owns the repository.** Sungma belongs to the dzong-labs GitHub organization, not to a personal account. Any owner of the organization can give another person admin access to the repository, and with it the right to merge, release and appoint maintainers.
- **A second owner, still needed.** The organization has one owner today, the maintainer. GitHub's successor setting covers only a personal account's repositories, so until the organization has a second owner, no one else can take over its settings.
- **No private signing keys.** Nothing the project publishes depends on a key only the maintainer holds: releases are signed by the release workflow with keyless attestations. CI builds and checks every change, and needs only the repository.
- **Everything is in the repository.** The code, CI workflows, docs, specs, roadmap and release history are public on GitHub, so anyone can fork the project and continue it.

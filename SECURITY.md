# Security

Sungma decides who may do what, so a flaw in it can let a subject reach a resource it shouldn't, or keep out one that should. Please report one privately.

## Reporting a vulnerability

Report it through GitHub's private vulnerability reporting: [Report a vulnerability](https://github.com/dzong-labs/Sungma/security/advisories/new). Only the maintainers see the report.

Don't open a public issue, pull request or discussion for a vulnerability.

A useful report says:

- what an attacker can do, such as get an `allowed` verdict that the facts and namespaces don't support, read facts outside a request, change facts or namespaces through a request that should be refused, or crash a service;
- the version or commit, and the namespace and fact documents that show the flaw;
- the steps or a test that reproduces it.

## What happens next

- An answer within 14 days, saying whether we confirm the flaw.
- For a confirmed critical flaw, a fix released within 7 days of confirming it. It comes before all other work.
- For a confirmed flaw rated medium or higher, a fix released within 60 days of the report, usually much sooner.
- A GitHub security advisory and a CVE for each confirmed flaw, published with the fix. The release notes on [GitHub Releases](https://github.com/dzong-labs/Sungma/releases) name it.
- Credit in the advisory, unless you'd rather not be named.

Please give us until the fix is released before you disclose the flaw publicly.

## Verifying a release

Each release is built and signed by the [release workflow](.github/workflows/release.yml), never on a developer's machine. The binaries on the [GitHub release](https://github.com/dzong-labs/Sungma/releases), `sungma-check`, `sungma-read`, `sungma-write` and `sungma-author`, and the container image at `ghcr.io/dzong-labs/sungma`, each carry a GitHub artifact attestation: a Sigstore signature, made with a short-lived certificate for that workflow, binding the file to the commit and workflow run that built it. There is no long-lived signing key to obtain or trust; the signature is checked against GitHub's public Sigstore trust root.

With the [GitHub CLI](https://cli.github.com), for each binary you download:

```sh
gh attestation verify sungma-check-x86_64-linux --repo dzong-labs/Sungma   --signer-workflow dzong-labs/Sungma/.github/workflows/release.yml
gh attestation verify SHA256SUMS --repo dzong-labs/Sungma   --signer-workflow dzong-labs/Sungma/.github/workflows/release.yml
gh attestation verify oci://ghcr.io/dzong-labs/sungma:<tag> --repo dzong-labs/Sungma   --signer-workflow dzong-labs/Sungma/.github/workflows/release.yml
sha256sum -c SHA256SUMS
```

Each release also carries the signed provenance itself, `sungma.intoto.jsonl`, so a binary can be verified without asking GitHub for the attestation:

```sh
gh attestation verify sungma-check-x86_64-linux --bundle sungma.intoto.jsonl   --repo dzong-labs/Sungma --signer-workflow dzong-labs/Sungma/.github/workflows/release.yml
```

Each fails unless the file was built and signed by this repository's release workflow, from a tagged commit on `main`. A version is signed once: the workflow refuses to change a published release or to move an existing image tag. The release binaries are reproducible: `scripts/reproducible.sh` rebuilds them bit for bit from the tagged commit.

## Supported versions

Sungma is a proof of concept before 1.0. Only the latest release gets security fixes.

## Scope

In scope: the binaries and the crates in this repository, the container image built from the [Containerfile](Containerfile), and the scripts under [scripts](scripts) where they would mislead someone who copies them.

Check, Read and Write don't yet authenticate their callers ([roadmap](docs/roadmap.md) item 19), and the binaries store facts only in memory or in DynamoDB Local. Run them only where trusted clients alone can reach them. A report that an unauthenticated caller can reach them describes that known gap. A way around authentication once item 19 ships is in scope.

Out of scope: flaws in an identity provider such as Rauthy, in DynamoDB, or in a dependency that Sungma uses as documented. Report those to their own projects. Tell us too if Sungma needs a change because of one.

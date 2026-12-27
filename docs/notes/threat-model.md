---
title: Each input to Sungma is trusted only as far as its source
type: note
summary: Check, Read and Write trust every caller that can reach them until they authenticate callers, so they belong on a private network; browsers and time servers are untrusted, the identity provider is trusted only to sign users in, and the table and the host are trusted.
status: evolving
created: 2026-12-02
---

# Each input to Sungma is trusted only as far as its source

Sungma takes input from six sources. Each is trusted only as far as the table says. The [assurance case](assurance-case.md) argues from this model that Sungma's security requirements hold. A review asks of each change whether it lets a source control more than its row allows.

| Source | Trust | What it may control |
| --- | --- | --- |
| Client application | Full, until callers are authenticated | Requests to Check, Read and Write: subjectset names, identities, revision tokens, fact writes, namespace documents, and the `x-caller` and `x-request-id` headers. |
| Browser | None | Requests to Author: its session cookie, the sign-in callback's `code` and `state`, and htmx's headers. |
| Identity provider | Only to sign users in | Its discovery document, its keys and the tokens it issues, so who signs in to Author. |
| Time servers | Only within the bounds a majority agrees on | NTP and NTS replies to the revision clock. |
| Table | Full | Facts, namespace versions and names. Whoever writes the table directly controls every decision. |
| Host | Full | Environment variables, seed files, Author's client secret, and which table and identity provider Sungma uses. |

## Client applications

Check, Read and Write don't authenticate their callers yet. [Roadmap](../roadmap.md) item 19 adds it, and [Check takes a caller token and a subject token](check-takes-a-caller-token-and-a-subject-token.md) sets out the design. Until then any client that reaches them can check, read and write anything, and `x-caller` is whatever the client says. They listen on `127.0.0.1` by default and must be reachable only from trusted client applications on a private network.

What a client can't do, even now, is make a service misbehave with malformed input:

- A request body is JSON of at most 2 MiB, with unknown fields refused. A name is refused past its limit: 256 bytes for a namespace, 64 for a relation, 512 for a resource id or an identity.
- A namespace document is refused past 4 MiB, 500 relations, 4,096 bytes of rewrite expression or 100 levels of rewrite nesting. A namespace whose rewrites form a cycle or name an undeclared relation is refused.
- A check that passes through more than 100 subjectsets without repeating one fails, rather than running on.
- A write of more than 100 rows is refused before anything is written, and a write commits whole or not at all.
- An error quotes at most 64 bytes of the input, with control and bidirectional characters escaped, so a response or a log can't be made to show something else.

The model itself can still grant more than its author meant. These are open: [#249](https://github.com/dzong-labs/Sungma/issues/249), an exclusion whose right side is empty excludes no one; [#250](https://github.com/dzong-labs/Sungma/issues/250), a constraint limits a relation's facts, not its closure; [#252](https://github.com/dzong-labs/Sungma/issues/252), a reference to another namespace trusts whoever writes it.

## Browsers

Author is the only service a browser talks to. It is a backend-for-frontend: the identity provider's tokens stay on the server, and the browser holds only a session cookie, `__Host-sungma`, which is `Secure`, `HttpOnly` and `SameSite=Lax`.

- Sign-in is the authorization code flow with PKCE, a random `state` and a random `nonce`. A callback whose `state` doesn't match a pending sign-in is refused, and each pending sign-in is used once.
- The session id changes at sign-in, so a session fixed before sign-in is useless after it.
- A request that changes state must come from htmx, with `HX-Request: true`, which a cross-site form can't send.
- A session lasts an hour without use, and a session that only holds pending sign-ins lasts ten minutes.

Author sets no Content-Security-Policy or framing headers of its own yet.

## The identity provider

The host names one identity provider, as [Sungma is single-tenant](sungma-is-single-tenant.md) describes. Author verifies its ID tokens' signature, issuer, audience, expiry and nonce, and accepts only the asymmetric algorithms the provider advertises, so a token signed with a shared secret is refused. A refreshed ID token must name the same subject, or the session ends. Author's requests to the provider go over the TLS the issuer URL names, with no redirects, and time out after 10 seconds.

## Time servers

Revisions come from the revision clock, built in bounded-clock; [the clock spec](../specs/clock.md) says how Sungma uses it. bounded-clock's `NtpClock` asks several servers and keeps only the range a majority shares, so a minority of wrong or hostile servers can't move it. Over NTS, the key exchange is TLS 1.3, verified against Mozilla's root certificates or a pinned certificate authority. Every reply must be authenticated with AES-SIV and echo the request's random identifier. The binaries today run on the development clock, a counter, so no server's reply reaches a revision they stamp.

## The table

The table is trusted: whoever can write it directly decides every check. Today the binaries use a table in memory or DynamoDB Local, with fixed local credentials, and access to DynamoDB itself is left to the deployment.

## The host

The environment, the seed files and Author's client secret, `SUNGMA_AUTHOR_CLIENT_SECRET`, are trusted. Anyone who controls them controls Sungma.

## Errors and logs

The binaries print only their listen address and startup notices. Errors name the input and the field, never a token or a secret, and the types that hold tokens or keys don't print them.

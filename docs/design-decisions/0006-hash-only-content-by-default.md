# ADR 0006: Hash-only content by default

Status: Accepted
Date: 2026-12-18

## Context

An agent's prompts, tool arguments and responses routinely contain secrets, personal data and customer information. A regression tool that stores them becomes a second place where they can leak, and traces are shared: they are committed to repositories, attached to tickets and uploaded as CI artefacts.

Ballast does not need the content. Its questions are about counts, costs, destinations and operations. It does need to tell when two calls are the same call (to find duplicate mutations) and when two runs saw the same input.

## Decision

By default, Ballast stores no raw content. Prompts, arguments, responses and answers are replaced by SHA-256 digests (`sha256:` and 64 hex digits) of a canonical JSON form, so equal content gives an equal digest. This is the `hash` mode.

Two other modes exist, set in a scenario:

- `drop` stores nothing, not even a digest.
- `retain` stores tool-call arguments after redaction, with built-in patterns (AWS key identifiers, bearer tokens, private keys, secret assignments, email addresses and API-key shapes) and any patterns the user adds. Each match becomes `[REDACTED:name]`, and the trace records how many values were redacted and which rules matched.

Only arguments can be retained. Prompts, responses and answers are never stored. The OpenTelemetry importer reads no content at all. MCP server endpoints in a trace must not contain credentials.

## Consequences

- A trace is safe to share by default, because it holds no content to leak.
- Duplicate detection works in the default mode through argument digests.
- A digest is not encryption. In `retain` mode the digest is of the original content, so a short or guessable secret could be recovered from it by guessing. Users who care should choose `drop`.
- In `drop` mode, calls to the same tool on the same resource cannot be told apart by their arguments, so duplicate detection becomes coarser.
- Pattern redaction misses secrets that do not look like the patterns. It reduces risk and does not remove it.
- Reports cannot show what a prompt or a response said. Debugging a regression means going back to the agent's own logs.

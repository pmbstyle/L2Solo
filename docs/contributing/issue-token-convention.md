# Issue-token convention (Closes vs Tracked in)

This repository tracks issues on the fork `TON14/L2Solo` while pull requests target
`pmbstyle/L2Solo`. To keep landing predictable, issue references in PR bodies and
commit messages follow one explicit convention.

## Why

Landing a pull request used to close every fork issue mentioned anywhere in the PR body
or commit messages, including follow-up issues that were only being tracked. Now:

- `land` closes **only** fork issues that carry an explicit closing token
  (`Closes` / `Fixes` / `Resolves`).
- `Tracked in` references and plain mentions **never** close an issue.

## Vocabulary

| Token | Meaning | Closed by `land`? |
| --- | --- | --- |
| `Closes TON14/L2Solo#N` (also `Fixes` / `Resolves`) | The issue is genuinely completed by this PR. | Yes |
| `Tracked in TON14/L2Solo#N` | Follow-up, tracked work, or the tracking/umbrella issue. | No |
| Plain mention `TON14/L2Solo#N` | Context only. | No |

A tracking issue may legitimately appear as `Tracked in TON14/L2Solo#N` in commit bodies
**and** as `Closes TON14/L2Solo#N` in the PR body. The same issue may not be marked
`Closes` **and** `Tracked in` inside the PR body or a follow-up section.

## Rules enforced by the guard

The CI PR issue-token guard (`scripts/check-pr-issue-tokens.js`, run by the
`issue-token-guard` job in `pr-checks.yml`) and the local `pre-pr`/land hygiene script
(`scripts/l2dev-git-hygiene.js`) enforce:

1. **Every commit body** must contain at least one
   `Tracked in TON14/L2Solo#N` or `Closes TON14/L2Solo#N` reference. Commit subjects stay
   clean imperative (no issue tags, no bare refs).
2. **Every fork issue reference in the PR body** must be classified as
   `Closes TON14/L2Solo#N` or `Tracked in TON14/L2Solo#N`. Follow-up bullets must use
   `Tracked in`, not plain mentions.
3. **Closing tokens** must use a qualified fork reference:
   - `Closes TON14/L2Solo#N` / `Fixes TON14/L2Solo#N` / `Resolves TON14/L2Solo#N` (or the
     full issue URL) are accepted;
   - `Closes #N` (unqualified) and any bare `#N` are rejected;
   - closing references to non-fork repositories are rejected.
4. **Closing tokens must not appear near follow-up wording** (follow-up / follow up /
   remaining / stays open / remains open / deferred / clean-core handoff / not fixed /
   not implemented / TODO) or inside a `Follow-ups` / `Remaining open` / `Tracked in`
   section or bullet.
5. **No conflict:** an issue marked `Closes` in the PR body must not also be marked
   `Tracked in` in the PR body, or referenced from a follow-up section.
6. `Tracked in` and plain mentions never enter the close set, so landing a PR cannot
   auto-close follow-up issues.

## What landing does

`./l2dev.sh land <pr>` parses the PR body and PR commits, prints the **close set** and
the **tracked-only / plain-mention sets**, and closes only issues in the close set. If no
closing tokens are present, no issues are closed.

## Examples

Good PR body (tracking issue closed, follow-ups tracked):

```markdown
## Summary

Reference and CI hygiene update.

Closes TON14/L2Solo#382

## Follow-ups

- Clean-core runtime handoff: Tracked in TON14/L2Solo#291.
- Additional evidence: Tracked in TON14/L2Solo#383.
```

Good commits:

```text
Update reference statuses

Tracked in TON14/L2Solo#382.
```

Bad (closing token near follow-up wording):

```text
Closes TON14/L2Solo#291 (clean-core follow-up)
```

Bad (unqualified closing token and bare reference):

```text
Closes #291; see #382.
```

Bad (follow-up mention that is not classified):

```markdown
## Follow-ups

- Runtime work remains in TON14/L2Solo#291.
```

## Local and CI checks

- Local pre-PR: `./l2dev.sh pr ...` / `./l2dev.sh pre-pr` validates the title, body and
  commits with the same shared parser (`scripts/pr-issue-tokens.js`) and prints the close
  set vs tracked-only set.
- Guard selftest: `node scripts/check-pr-issue-tokens.js --selftest`.
- CI: `pr-checks.yml` → `issue-token-guard` reads the PR body from the `pull_request`
  event payload and PR commits from the GitHub API (`pull-requests: read`, works for fork
  PRs with shallow checkouts).

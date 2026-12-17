# Issue-token convention (Closes vs Tracked in)

This repository tracks issues on the fork `TON14/L2Solo` while pull requests target
`pmbstyle/L2Solo`. To keep landing predictable, issue references in PR titles, PR bodies and
commit messages follow one explicit convention.

## Why

Landing a pull request used to close every fork issue mentioned anywhere in the PR body
or commit messages, including follow-up issues that were only being tracked. Now:

- `land` closes **only** fork issues that carry an explicit imperative closing token
  (`Closes` / `Fixes` / `Resolves`) at the start of a clause, and only when the
  token is not negated/future/conditional or in a follow-up context.
- `Tracked in` references and plain mentions **never** close an issue.
- Closing keywords in ordinary prose ('does not fix ...', 'will fix ... later', 'cannot
  close ...', 'not closing ...') are rejected and never become closing refs.
- Refs inside Markdown fenced code blocks, blockquote lines and inline code spans are
  examples/quotations, not tokens: they are ignored for closing/tracked/plain and bare-ref
  checks.

## Vocabulary

| Token | Meaning | Closed by `land`? |
| --- | --- | --- |
| `Closes TON14/L2Solo#N` (also `Fixes` / `Resolves`) at clause start | The issue is genuinely completed by this PR. | Yes |
| `Tracked in TON14/L2Solo#N` | Follow-up, tracked work, or the tracking/umbrella issue. | No |
| Plain mention `TON14/L2Solo#N` | Context only. | No |

A tracking issue may legitimately appear as `Tracked in TON14/L2Solo#N` in commit bodies
**and** as `Closes TON14/L2Solo#N` in the PR body. The same issue may not be marked
`Closes` **and** `Tracked in` inside the PR body or a follow-up section.

## Rules enforced by the guard

The CI PR issue-token guard (`scripts/check-pr-issue-tokens.js`, run by the lightweight
`issue-token-guard.yml` workflow, which also triggers on PR body edits) and the local `./l2dev.sh pr` pre-PR audit /
`./l2dev.sh land` behaviour enforce:

1. **Every commit body** must contain at least one
   `Tracked in TON14/L2Solo#N` or `Closes TON14/L2Solo#N` reference. Commit subjects stay
   clean imperative (no issue tags, no bare refs).
2. **PR titles stay clean:** bare `#N` and fork issue tags/tokens in the PR title are rejected.
3. **Every fork issue reference in the PR body** must be classified as
   `Closes TON14/L2Solo#N` or `Tracked in TON14/L2Solo#N`. Follow-up bullets must use
   `Tracked in`, not plain mentions.
4. **Closing tokens are context-aware and imperative:**
   - the closing keyword (`Closes` / `Fixes` / `Resolves` and inflections) must start
     its clause/sentence/list item: only whitespace, a list marker (`-`, `*`, `+`, `1.`) or a
     heading marker may precede it (write `Closes TON14/L2Solo#N` on its own line/bullet);
   - it must not be preceded in its clause by negation/future/conditional/modality words
     (not, n't, never, no, cannot, can't, won't, would, will, should, could, may, might, if,
     unless, when, until, before, after, to, does/do/did not, is/are not, remaining,
     follow-up/follow up, later, future, still, remains, deferred, pending, tracked, open),
     nor followed by future/conditional wording such as 'later' or 'if ...';
   - it must use a qualified fork reference: `Closes TON14/L2Solo#N` / `Fixes
     TON14/L2Solo#N` / `Resolves TON14/L2Solo#N` (or the full issue URL);
     `Closes #N` (unqualified) and any bare `#N` are rejected; closing references to
     non-fork repositories are rejected;
   - it must not appear near follow-up/negation wording (follow-up / follow up / remaining /
     stays open / remains open / deferred / clean-core / not fixed / not implemented /
     TODO / later / future / will / would / should / could / cannot / never) or inside a
     `Follow-ups` / `Remaining open` / `Tracked in` section or bullet. Such a closing is
     **excluded from the close set** and flagged as an error.
5. **No conflict:** an issue marked `Closes` in the PR body must not also be marked
   `Tracked in` in the PR body, or referenced from a follow-up section.
6. **PR body edits are guarded:** the guard workflow triggers on pull_request `opened`,
   `synchronize`, `reopened` and `edited` (plus `workflow_dispatch`), so editing the PR body
   re-runs only the lightweight guard and not the Rust test suite. The job itself runs only
   for pull_request events.
7. **Markdown examples are ignored:** fenced code blocks (backtick or tilde), blockquote
   lines (`>`) and inline code spans are masked before parsing, so refs/closing tokens/bare
   `#N` inside them are neither tokens nor errors. Output refs from real tokens only.
8. `Tracked in` and plain mentions never enter the close set, so landing a PR cannot
   auto-close follow-up issues.

## What landing and pre-PR validation do

`./l2dev.sh pr ...` runs the pre-PR audit (title, body and commits) before opening a PR.
`./l2dev.sh land <pr>` parses the PR body and PR commits, prints the **close set** and the
**tracked-only / plain-mention / rejected-closing sets**, and closes only issues in the close
set. The pre-PR audit and `land` use the same parser and therefore agree on the close set.

If the PR body/commits contain closing-token convention errors (a closing token in a
follow-up context, a negated/future/non-imperative closing keyword, an unqualified closing
token, a same-issue Closes+Tracked conflict, or an invalid title), `land` **refuses to close
any issues** and exits non-zero until the PR metadata is fixed. If no valid imperative closing
tokens are present, no issues are closed.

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

Bad (closing keyword in prose / negation / future):

```text
This PR does not fix TON14/L2Solo#291.
We will fix TON14/L2Solo#291 later.
We cannot close TON14/L2Solo#291.
```

Bad (closing token in a follow-up section; ignored for the close set, but an error):

```markdown
## Follow-ups

- Closes TON14/L2Solo#291 (remaining runtime handoff).
```

Bad (closing token near follow-up wording):

```text
Closes TON14/L2Solo#291 (clean-core follow-up)
```

Bad (unqualified closing token and bare reference):

```text
Closes #291; see #382.
```

Good (ignored Markdown examples; only the real closing token counts):

```markdown
Example: `Closes TON14/L2Solo#291` and `#291`.

> Closes TON14/L2Solo#292

Closes TON14/L2Solo#382
```

Bad (follow-up mention that is not classified):

```markdown
## Follow-ups

- Runtime work remains in TON14/L2Solo#291.
```

## Local and CI checks

- Local pre-PR: `./l2dev.sh pr ...` validates the PR title, body and commits with the shared
  parser (`scripts/pr-issue-tokens.js`) and prints the close set vs tracked-only set; it
  fails before opening a PR if the convention is violated.
- Guard selftest: `node scripts/check-pr-issue-tokens.js --selftest` (covers negated/future
  prose, follow-up-section closing exclusion, Markdown masking, title validation and
  close-set expectations).
- CI: `issue-token-guard.yml` (separate lightweight workflow, not `pr-checks.yml`) reads the
  PR title/body from the `pull_request` event payload and PR commits from the GitHub API
  (`pull-requests: read`, works for fork PRs with shallow checkouts). It triggers on
  `opened`, `synchronize`, `reopened` and `edited`; body edits re-run only this guard, not
  the Rust test suite.

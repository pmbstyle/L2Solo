'use strict';

// Issue-token convention used by the local l2dev hygiene tooling and the CI PR
// issue-token guard (scripts/check-pr-issue-tokens.js).
//
// Convention (fork issues live on TON14/L2Solo):
//   - Closes/Fixes/Resolves TON14/L2Solo#N  => completed issue; land closes it.
//   - Tracked in TON14/L2Solo#N             => follow-up / tracked issue; NEVER closed.
//   - Tracked in / plain mentions never close; land closes ONLY explicit closing refs.
//   - Closing tokens must be imperative at the start of a clause/sentence/list item
//     (e.g. a line starting with 'Closes TON14/L2Solo#N' or '- Fixes TON14/L2Solo#N'),
//     and must not be negated/future/conditional or near follow-up wording. Prose such
//     as 'does not fix ...', 'will fix ... later', 'cannot close ...', 'not closing ...'
//     is rejected and never becomes a closing ref.
//   - Markdown fenced code blocks (backtick or tilde), blockquote lines and inline code
//     spans are masked before parsing, so example commands/refs inside them are not tokens
//     and never produce closing/tracked/plain refs or bare-#N errors.
//   - Every fork issue reference in the PR body must be classified as Closes or Tracked in;
//     every commit body must contain at least one Closes or Tracked in ref. PR titles must
//     stay clean imperative without bare #N or fork issue tags.
//   - A tracking issue may appear as 'Tracked in TON14/L2Solo#N' in commit bodies and
//     as 'Closes TON14/L2Solo#N' in the PR body (same issue across commit/PR body is
//     allowed). The same issue as Closes in the PR body plus Tracked in in the PR body
//     or a follow-up section is a conflict. A closing token inside a follow-up section or
//     follow-up wording is rejected and excluded from the close set.
//   - Bare #N and unqualified closing tokens ('Closes #N') are rejected; closing refs to
//     non-fork repos are rejected.

const DEFAULT_FORK_REPO = 'TON14/L2Solo';

const FOLLOW_UP_HEADING_RE = /follow[- ]?ups?|remaining|tracked\s+in|tracked\b|open\s+(?:items|issues)|clean[- ]core|handoff|not\s+fixed|deferred/i;
const FOLLOW_UP_WORDING_RE = /\b(?:follow[- ]?ups?|follow\s+up|remaining|remains?|stays?\s+open|still\s+open|open\s+items?|deferred|clean[- ]core|not\s+(?:yet\s+)?(?:fixed|implemented|addressed|resolved|closing)|TODO|tracked\s+separately|future\s+work|future|later|eventually|cannot|can't|won't|never|will|would|should|could|may|might)\b/i;
const NEGATION_FUTURE_RE = /\b(?:not|never|no|cannot|can't|can’t|won't|won’t|wouldn't|shouldn't|couldn't|doesn't|don't|didn't|isn't|aren't|wasn't|weren't|will|would|should|could|may|might|must|can|if|unless|when|until|before|after|to|remaining|remains?|later|future|still|deferred|pending|tracked|open|follow[- ]?ups?|follow\s+up|todo)\b/i;
const SUFFIX_FUTURE_RE = /\b(?:not|never|cannot|can't|won't|will|would|should|could|may|might|later|future|eventually|if|unless|when|until|before|after|pending|deferred|remaining|follow[- ]?ups?|follow\s+up|todo)\b/i;
const CLAUSE_PREFIX_OK_RE = /^\s*(?:(?:[-*+]|\d+[.)])\s+)?(?:#{1,6}\s+)?$/;

function escapeRegExp(str) {
  return String(str).replace(/[.*+?^{}()|[\]\\$]/g, '\\$&');
}

function normalizeRepo(repo) {
  return String(repo || DEFAULT_FORK_REPO).trim();
}

function repoMatches(repo, forkRepo) {
  return String(repo || '').toLowerCase() === String(forkRepo || '').toLowerCase();
}

function atomSource() {
  return '(?:https?:\\/\\/github\\.com\\/[A-Za-z0-9_.-]+\\/[A-Za-z0-9_.-]+\\/issues\\/\\d+\\/?|[A-Za-z0-9_.-]+\\/[A-Za-z0-9_.-]+#\\d+|#\\d+)';
}

function makePatterns(forkRepo) {
  const atom = atomSource();
  const list = atom + '(?:\\s*(?:,|and|&)\\s*' + atom + ')*';
  return {
    atom: new RegExp(atom, 'gi'),
    closing: new RegExp('\\b(close[sd]?|fix(?:es|ed)?|resolve[sd]?)\\b\\s*:?\\s*(' + list + ')', 'gi'),
    tracked: new RegExp('\\btracked\\s+in\\b\\s*:?\\s*(' + list + ')', 'gi'),
    forkRef: new RegExp('\\b' + escapeRegExp(forkRepo) + '#(\\d+)\\b|https?:\\/\\/github\\.com\\/' + escapeRegExp(forkRepo) + '\\/issues\\/(\\d+)\\/?', 'gi')
  };
}

function parseAtom(atom) {
  let m = atom.match(/^https?:\/\/github\.com\/([^/]+)\/([^/]+)\/issues\/(\d+)\/?$/);
  if (m) return { repo: m[1] + '/' + m[2], issue: Number(m[3]), qualified: true, atom };
  m = atom.match(/^([^#]+)#(\d+)$/);
  if (m) return { repo: m[1], issue: Number(m[2]), qualified: true, atom };
  m = atom.match(/^#(\d+)$/);
  if (m) return { repo: null, issue: Number(m[1]), qualified: false, atom };
  return null;
}

function lineIndexAt(text, index) {
  let line = 1;
  for (let i = 0; i < index && i < text.length; i += 1) {
    if (text.charCodeAt(i) === 10) line += 1;
  }
  return line;
}

// Mask inline code spans on one line, preserving length and non-code text.
function maskInlineCode(line) {
  let out = '';
  let i = 0;
  while (i < line.length) {
    if (line[i] === String.fromCharCode(96)) {
      let j = i;
      while (j < line.length && line[j] === line[i]) j += 1;
      const ticks = line.slice(i, j);
      const close = line.indexOf(ticks, j);
      if (close !== -1) {
        out += ' '.repeat(close + ticks.length - i);
        i = close + ticks.length;
        continue;
      }
      out += ' '.repeat(j - i);
      i = j;
      continue;
    }
    out += line[i];
    i += 1;
  }
  return out;
}

// Mask Markdown fenced code blocks, blockquote lines and inline code spans before
// token parsing. Non-newline content is replaced with spaces so line numbers stay
// aligned with the original text; fenced/blockquoted/inline-code refs are ignored
// for closing/tracked/plain/bare scans.
function maskMarkdown(text) {
  const lines = String(text || '').split(/\r?\n/);
  const out = [];
  let fenceChar = null;
  for (const line of lines) {
    if (fenceChar) {
      out.push('');
      const closeRe = new RegExp('^\\s*' + (fenceChar === String.fromCharCode(96) ? String.fromCharCode(96) : '~') + '{3,}\\s*$');
      if (closeRe.test(line)) fenceChar = null;
      continue;
    }
    const open = line.match(new RegExp('^\\s*(' + String.fromCharCode(96) + '{3,}|~{3,})(.*)$'));
    if (open) {
      const ticks = open[1];
      const rest = open[2] || '';
      out.push('');
      if (rest.indexOf(ticks) === -1) fenceChar = ticks[0];
      continue;
    }
    if (/^\s*>/.test(line)) {
      out.push('');
      continue;
    }
    out.push(maskInlineCode(line));
  }
  return out.join('\n');
}

// Clause bounds around a closing keyword: sentence/clause start and end. A closing
// keyword must start its clause (only whitespace, a list marker or a heading marker
// before it); prose before it means it is not an imperative closing token.
function clauseBounds(text, keywordStart, listEnd) {
  let start = 0;
  for (let i = keywordStart - 1; i >= 0; i -= 1) {
    const ch = text[i];
    if (ch === '\n' || ch === '.' || ch === ';' || ch === '!' || ch === '?' || ch === ':') {
      start = i + 1;
      break;
    }
  }
  let end = text.length;
  for (let i = listEnd; i < text.length; i += 1) {
    const ch = text[i];
    if (ch === '\n' || ch === '.' || ch === ';' || ch === '!' || ch === '?') {
      end = i;
      break;
    }
  }
  return { start, end };
}

// Compute follow-up section/block context for every line.
// Markdown list items and blank-line-separated paragraphs are separate blocks so a
// closing bullet is not conflated with a sibling follow-up bullet in the same list.
function computeContext(text, isPrBody) {
  const lines = text.split(/\r?\n/);
  const sectionFollow = new Array(lines.length).fill(false);
  if (isPrBody) {
    const stack = [];
    for (let i = 0; i < lines.length; i += 1) {
      const h = lines[i].match(/^(#{1,6})\s+(.*)$/);
      if (h) {
        const level = h[1].length;
        while (stack.length > 0 && stack[stack.length - 1].level >= level) stack.pop();
        stack.push({ level, follow: FOLLOW_UP_HEADING_RE.test(h[2]) });
      }
      sectionFollow[i] = stack.some((s) => s.follow);
    }
  }
  const blockOfLine = [];
  let blockId = -1;
  let prevBlank = true;
  for (let i = 0; i < lines.length; i += 1) {
    const isBlank = lines[i].trim() === '';
    const isListStart = /^\s*(?:[-*+]|\d+[.)])\s+/.test(lines[i]);
    if (isBlank) {
      blockId += 1; // blank-line block
      prevBlank = true;
      blockOfLine.push(blockId);
      continue;
    }
    if (prevBlank || isListStart) blockId += 1;
    prevBlank = false;
    blockOfLine.push(blockId);
  }
  const blockLines = new Map();
  for (let i = 0; i < lines.length; i += 1) {
    if (!blockLines.has(blockOfLine[i])) blockLines.set(blockOfLine[i], []);
    blockLines.get(blockOfLine[i]).push(i);
  }
  const blockFollow = new Map();
  for (const [id, idxs] of blockLines.entries()) {
    const follow = idxs.some((i) => sectionFollow[i] || FOLLOW_UP_WORDING_RE.test(lines[i]));
    blockFollow.set(id, follow);
  }
  return { lines, sectionFollow, blockOfLine, blockFollow };
}

function parseTokens(text, opts = {}) {
  const forkRepo = normalizeRepo(opts.forkRepo);
  const source = opts.source || 'text';
  const isPrBody = opts.isPrBody === true;
  const patterns = makePatterns(forkRepo);
  const originalText = String(text || '');
  const originalLines = originalText.split(/\r?\n/);
  const masked = maskMarkdown(originalText);
  const ctx = computeContext(masked, isPrBody);
  const result = {
    source,
    isPrBody,
    masked,
    closeRefs: [],
    trackedRefs: [],
    plainRefs: [],
    bareRefs: [],
    followUpRefs: [],
    rejectedClosingRefs: [],
    errors: [],
    closingErrors: [],
    warnings: []
  };
  const consumed = [];
  const overlaps = (start, end) => consumed.some(([a, b]) => start < b && end > a);
  const snippetAt = (lineIdx) => String(originalLines[lineIdx] || '').trim().slice(0, 160);

  const addTokenRefs = (kind, keyword, listText, listStart, matchIndex, matchEnd) => {
    const line = lineIndexAt(masked, matchIndex);
    const lineIdx = line - 1;
    const lineText = ctx.lines[lineIdx] || '';
    const snippet = snippetAt(lineIdx);
    const blockId = ctx.blockOfLine[lineIdx];
    const blockFollow = ctx.blockFollow.get(blockId) === true;
    const sectionFollow = ctx.sectionFollow[lineIdx] === true;
    const keywordFollow = FOLLOW_UP_WORDING_RE.test(lineText);
    const nearFollow = keywordFollow || blockFollow || sectionFollow;
    const atoms = [];
    patterns.atom.lastIndex = 0;
    let am;
    while ((am = patterns.atom.exec(listText)) !== null) {
      atoms.push({ raw: am[0], index: am.index });
    }
    if (atoms.length === 0) return;
    // Consume the keyword ref-list atoms so plain scans do not double-report them.
    for (const a of atoms) consumed.push([listStart + a.index, listStart + a.index + a.raw.length]);
    const parsedAtoms = atoms.map((a) => ({ a, parsed: parseAtom(a.raw) })).filter((x) => x.parsed);
    if (kind === 'closing') {
      const issueList = parsedAtoms.map((x) => (x.parsed.repo ? x.parsed.repo + '#' + x.parsed.issue : '#' + x.parsed.issue)).join(', ');
      const bounds = clauseBounds(masked, matchIndex, matchEnd);
      const beforeClause = masked.slice(bounds.start, matchIndex);
      const afterClause = masked.slice(matchEnd, bounds.end);
      let invalidReason = null;
      if (nearFollow) {
        invalidReason = 'appears in follow-up context (' + (sectionFollow ? 'follow-up section' : 'follow-up wording') + ')';
      } else if (NEGATION_FUTURE_RE.test(beforeClause)) {
        invalidReason = 'is negated/future/conditional within its clause (prefix: "' + beforeClause.trim().slice(-60) + '")';
      } else if (!CLAUSE_PREFIX_OK_RE.test(beforeClause)) {
        invalidReason = 'must start its clause/sentence/list item (prefix: "' + beforeClause.trim().slice(-60) + '")';
      } else if (SUFFIX_FUTURE_RE.test(afterClause)) {
        invalidReason = 'has future/conditional/follow-up wording in its clause (suffix: "' + afterClause.trim().slice(0, 60) + '")';
      }
      if (invalidReason) {
        const msg = source + ':' + line + ': closing keyword "' + keyword + '" for ' + issueList + ' ' + invalidReason + '; not treated as a closing token: ' + snippet;
        result.errors.push(msg);
        result.closingErrors.push(msg);
        for (const x of parsedAtoms) {
          result.rejectedClosingRefs.push({ issue: x.parsed.issue, repo: x.parsed.repo, atom: x.a.raw, keyword, source, line, reason: invalidReason, snippet });
        }
        return;
      }
    }
    for (const x of parsedAtoms) {
      const { a, parsed } = x;
      const ref = {
        issue: parsed.issue,
        repo: parsed.repo,
        atom: a.raw,
        kind,
        keyword,
        source,
        line,
        snippet
      };
      if (!parsed.qualified) {
        result.bareRefs.push({ source, line, token: a.raw, snippet });
        const msg = source + ':' + line + ': ' + kind + ' token uses bare ' + a.raw + '; use ' + forkRepo + '#' + parsed.issue;
        result.errors.push(msg);
        if (kind === 'closing') result.closingErrors.push(msg);
        continue;
      }
      if (!repoMatches(parsed.repo, forkRepo)) {
        const msg = source + ':' + line + ': ' + kind + ' ref ' + a.raw + ' targets non-fork repo ' + parsed.repo + '; use ' + forkRepo + '#' + parsed.issue;
        result.errors.push(msg);
        if (kind === 'closing') result.closingErrors.push(msg);
        continue;
      }
      if (kind === 'closing') {
        result.closeRefs.push(ref);
      } else {
        result.trackedRefs.push(ref);
      }
    }
  };

  // Closing clauses first, then tracked clauses; skip any tracked match that overlaps a closing clause.
  const matches = [];
  for (const m of masked.matchAll(patterns.closing)) {
    const listText = m[2];
    const listStart = m.index + m[0].length - listText.length;
    matches.push({ kind: 'closing', m, listText, listStart, start: m.index, end: m.index + m[0].length });
  }
  for (const m of masked.matchAll(patterns.tracked)) {
    const listText = m[1];
    const listStart = m.index + m[0].length - listText.length;
    if (matches.some((x) => x.start < m.index + m[0].length && x.end > m.index)) continue;
    matches.push({ kind: 'tracked', m, listText, listStart, start: m.index, end: m.index + m[0].length });
  }
  matches.sort((a, b) => a.start - b.start);
  for (const x of matches) {
    addTokenRefs(x.kind, x.m[1], x.listText, x.listStart, x.start, x.end);
  }

  // Plain fork-issue references (not consumed by a Closes/Tracked in clause), on masked text.
  patterns.forkRef.lastIndex = 0;
  let fm;
  while ((fm = patterns.forkRef.exec(masked)) !== null) {
    const start = fm.index;
    const end = start + fm[0].length;
    if (overlaps(start, end)) continue;
    const issue = Number(fm[1] || fm[2]);
    const line = lineIndexAt(masked, start);
    const lineIdx = line - 1;
    const blockId = ctx.blockOfLine[lineIdx];
    const nearFollow = ctx.sectionFollow[lineIdx] === true || ctx.blockFollow.get(blockId) === true;
    const ref = { issue, source, line, snippet: snippetAt(lineIdx), followUp: nearFollow };
    result.plainRefs.push(ref);
    if (nearFollow) result.followUpRefs.push(ref);
  }

  // Bare #N references anywhere outside URLs / owner/repo#N tokens, on masked text.
  const stripped = masked
    .replace(/https?:\/\/[^\s)]+/g, ' ')
    .replace(/[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+#\d+\b/g, ' ');
  const bareRe = /(?<![A-Za-z0-9_#])#\d+\b/g;
  let bm;
  while ((bm = bareRe.exec(stripped)) !== null) {
    const prefix = stripped.slice(0, bm.index);
    const line = prefix.split('\n').length;
    const lineText = stripped.split(/\r?\n/)[line - 1] || '';
    if (result.bareRefs.some((b) => b.source === source && b.token === bm[0] && b.line === line)) continue;
    result.bareRefs.push({ source, line, token: bm[0], snippet: lineText.trim().slice(0, 160) });
  }
  const reported = new Set();
  for (const b of result.bareRefs) {
    const key = b.source + ':' + b.line + ':' + b.token;
    if (reported.has(key)) continue;
    reported.add(key);
    if (!result.errors.some((e) => e.includes('bare ' + b.token))) {
      result.errors.push(source + ':' + b.line + ': bare issue ref ' + b.token + '; use ' + forkRepo + '#N (never bare #N)');
    }
  }
  return result;
}

function analyzeTitle(title, forkRepo) {
  const errors = [];
  const text = String(title || '');
  if (!text.trim()) return { errors, analysis: null };
  const a = parseTokens(text, { forkRepo, source: 'pr-title', isPrBody: false });
  if (a.bareRefs.length > 0) {
    errors.push('pr-title: bare issue ref(s) are not allowed in PR title: ' + [...new Set(a.bareRefs.map((b) => b.token))].join(', '));
  }
  if (a.closeRefs.length || a.trackedRefs.length || a.plainRefs.length || a.rejectedClosingRefs.length || a.closingErrors.length) {
    errors.push('pr-title: PR title must stay clean imperative without fork issue tags/tokens (classify issues in the PR body)');
  }
  return { errors, analysis: a };
}

function flattenCommits(raw) {
  if (Array.isArray(raw)) return raw.flatMap(flattenCommits);
  if (raw && Array.isArray(raw.commits)) return raw.commits.flatMap(flattenCommits);
  return raw && typeof raw === 'object' ? [raw] : [];
}

function normalizeCommits(raw) {
  const arr = flattenCommits(raw);
  return arr.map((c) => {
    const sha = String(c.oid || c.sha || c.fullSha || '').slice(0, 9) || '(commit)';
    let headline = c.messageHeadline;
    let body = c.messageBody;
    if (headline === undefined && body === undefined) {
      const msg = (c.commit && c.commit.message) || c.message || '';
      const idx = msg.indexOf('\n');
      headline = idx === -1 ? msg : msg.slice(0, idx);
      body = idx === -1 ? '' : msg.slice(idx + 1);
    }
    if (c.subject !== undefined || c.body !== undefined) {
      headline = c.subject !== undefined ? c.subject : headline;
      body = c.body !== undefined ? c.body : body;
    }
    return { sha, subject: String(headline || ''), body: String(body || '') };
  });
}

function analyzePullRequest(input = {}) {
  const forkRepo = normalizeRepo(input.forkRepo);
  const body = String(input.body || '');
  const title = String(input.title || '');
  const commits = normalizeCommits(input.commits || []);
  const titleResult = analyzeTitle(title, forkRepo);
  const bodyAnalysis = parseTokens(body, { forkRepo, source: 'pr-body', isPrBody: true });
  const commitAnalyses = commits.map((c) => {
    const subjectAnalysis = parseTokens(c.subject, { forkRepo, source: 'commit ' + c.sha + ' subject', isPrBody: false });
    const bodyAnalysisForCommit = parseTokens(c.body, { forkRepo, source: 'commit ' + c.sha, isPrBody: false });
    return { commit: c, subject: subjectAnalysis, body: bodyAnalysisForCommit };
  });
  const errors = [];
  const closingErrors = [];
  const warnings = [];
  for (const e of titleResult.errors) {
    errors.push(e);
    closingErrors.push(e);
  }
  errors.push(...bodyAnalysis.errors);
  closingErrors.push(...bodyAnalysis.closingErrors);
  for (const a of commitAnalyses) {
    errors.push(...a.subject.errors);
    errors.push(...a.body.errors);
    closingErrors.push(...a.body.closingErrors);
    if (a.subject.closeRefs.length || a.subject.trackedRefs.length || a.subject.plainRefs.length || a.subject.bareRefs.length || a.subject.rejectedClosingRefs.length) {
      errors.push('commit ' + a.commit.sha + ': subject must stay clean imperative without issue tags/bare refs; put Closes/Tracked in refs in the commit body');
    }
    if (a.subject.closeRefs.length || a.subject.trackedRefs.length) {
      errors.push('commit ' + a.commit.sha + ': issue tokens belong in the commit body, not the subject');
    }
    if (a.commit.body.trim() && a.body.closeRefs.length === 0 && a.body.trackedRefs.length === 0) {
      errors.push('commit ' + a.commit.sha + " body must contain at least one 'Tracked in " + forkRepo + "#N' or 'Closes " + forkRepo + "#N' ref");
    }
    if (!a.commit.body.trim() && a.subject.closeRefs.length === 0 && a.subject.trackedRefs.length === 0) {
      errors.push('commit ' + a.commit.sha + " body must contain at least one 'Tracked in " + forkRepo + "#N' or 'Closes " + forkRepo + "#N' ref");
    }
  }

  // PR body: every fork issue reference must be classified explicitly.
  for (const p of bodyAnalysis.plainRefs) {
    if (p.followUp) {
      errors.push('pr-body:' + p.line + ': follow-up mention ' + forkRepo + '#' + p.issue + " is unclassified; use 'Tracked in " + forkRepo + '#' + p.issue + "' (plain mentions never close)");
    } else {
      errors.push('pr-body:' + p.line + ': unclassified fork issue mention ' + forkRepo + '#' + p.issue + "; classify as 'Closes " + forkRepo + '#' + p.issue + "' (completed) or 'Tracked in " + forkRepo + '#' + p.issue + "' (follow-up/tracked)");
    }
  }
  for (const a of commitAnalyses) {
    for (const p of a.body.plainRefs) {
      if (p.followUp) {
        errors.push('commit ' + a.commit.sha + ':' + p.line + ': follow-up mention ' + forkRepo + '#' + p.issue + " is unclassified; use 'Tracked in " + forkRepo + '#' + p.issue + "'");
      } else {
        warnings.push('commit ' + a.commit.sha + ':' + p.line + ': plain fork issue mention ' + forkRepo + '#' + p.issue + ' (use Tracked in/Closes to classify; it will not be auto-closed)');
      }
    }
  }
  if (body.trim() && bodyAnalysis.closeRefs.length === 0 && bodyAnalysis.trackedRefs.length === 0) {
    warnings.push('pr-body: no Closes/Tracked in fork issue reference found; every PR should classify its tracking/follow-up issues');
  }

  // Aggregate sets.
  const allCloseRefs = [...bodyAnalysis.closeRefs, ...commitAnalyses.flatMap((a) => a.body.closeRefs)];
  const allTrackedRefs = [...bodyAnalysis.trackedRefs, ...commitAnalyses.flatMap((a) => a.body.trackedRefs)];
  const closeSet = [...new Set(allCloseRefs.map((r) => r.issue))].sort((a, b) => a - b);
  const trackedSet = [...new Set(allTrackedRefs.map((r) => r.issue))].sort((a, b) => a - b);
  const bodyTrackedSet = [...new Set(bodyAnalysis.trackedRefs.map((r) => r.issue))];
  const followUpBodySet = [...new Set(bodyAnalysis.followUpRefs.map((r) => r.issue))];
  const trackedOnlySet = [...new Set([...bodyTrackedSet, ...followUpBodySet])].sort((a, b) => a - b);
  const closeSetLookup = new Set(closeSet);
  const conflict = closeSet.filter((n) => trackedOnlySet.includes(n));
  if (conflict.length > 0) {
    const msg = 'same issue(s) marked Closes and Tracked in/follow-up in the PR body or follow-up section: ' + conflict.map((n) => forkRepo + '#' + n).join(', ') + " (use Closes only for completed issues; Tracked in for follow-ups)";
    errors.push(msg);
    closingErrors.push(msg);
  }
  const trackedOnly = trackedOnlySet.filter((n) => !closeSetLookup.has(n));

  const byIssue = {};
  for (const ref of allCloseRefs) {
    if (!byIssue[ref.issue]) byIssue[ref.issue] = { closeSources: [], trackedSources: [] };
    byIssue[ref.issue].closeSources.push(ref.source);
  }
  for (const ref of allTrackedRefs) {
    if (!byIssue[ref.issue]) byIssue[ref.issue] = { closeSources: [], trackedSources: [] };
    byIssue[ref.issue].trackedSources.push(ref.source);
  }

  return {
    forkRepo,
    title,
    titleErrors: titleResult.errors,
    closeSet,
    trackedSet,
    trackedOnly,
    trackedOnlySet,
    followUpBodySet: followUpBodySet.sort((a, b) => a - b),
    plainIssues: [...new Set(bodyAnalysis.plainRefs.map((r) => r.issue))].sort((a, b) => a - b),
    rejectedClosingIssues: [...new Set([
      ...bodyAnalysis.rejectedClosingRefs.map((r) => r.issue),
      ...commitAnalyses.flatMap((a) => a.body.rejectedClosingRefs.map((r) => r.issue))
    ])].sort((a, b) => a - b),
    closingErrors: [...new Set(closingErrors)],
    byIssue,
    body: bodyAnalysis,
    commits: commitAnalyses,
    errors: [...new Set(errors)],
    warnings: [...new Set(warnings)]
  };
}

function extractClosingIssues(text, forkRepo) {
  const a = parseTokens(String(text || ''), { forkRepo: normalizeRepo(forkRepo), source: 'text' });
  return [...new Set(a.closeRefs.map((r) => r.issue))].sort((x, y) => x - y);
}

function extractTrackedIssues(text, forkRepo) {
  const a = parseTokens(String(text || ''), { forkRepo: normalizeRepo(forkRepo), source: 'text' });
  return [...new Set(a.trackedRefs.map((r) => r.issue))].sort((x, y) => x - y);
}

module.exports = {
  DEFAULT_FORK_REPO,
  FOLLOW_UP_HEADING_RE,
  FOLLOW_UP_WORDING_RE,
  NEGATION_FUTURE_RE,
  SUFFIX_FUTURE_RE,
  maskMarkdown,
  parseTokens,
  analyzeTitle,
  normalizeCommits,
  analyzePullRequest,
  extractClosingIssues,
  extractTrackedIssues
};

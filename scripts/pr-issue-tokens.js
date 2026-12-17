'use strict';

// Issue-token convention used by the local l2dev hygiene tooling and the CI PR
// issue-token guard (scripts/check-pr-issue-tokens.js).
//
// Convention (fork issues live on TON14/L2Solo):
//   - Closes/Fixes/Resolves TON14/L2Solo#N  => completed issue; land closes it.
//   - Tracked in TON14/L2Solo#N             => follow-up / tracked issue; NEVER closed.
//   - Tracked in / plain mentions never close; land closes ONLY explicit closing refs.
//   - Every fork issue reference in the PR body must be classified as Closes or
//     Tracked in; every commit body must contain at least one Closes or Tracked in ref.
//   - A tracking issue may appear as 'Tracked in TON14/L2Solo#N' in commit bodies and
//     as 'Closes TON14/L2Solo#N' in the PR body (same issue across commit/PR body is
//     allowed). The same issue as Closes in the PR body plus Tracked in in the PR body
//     or a follow-up section is a conflict.
//   - Closing tokens near follow-up wording or inside a Follow-ups/Remaining open/
//     Tracked in section are rejected; bare #N and unqualified closing tokens
//     ('Closes #N') are rejected; closing refs to non-fork repos are rejected.

const DEFAULT_FORK_REPO = 'TON14/L2Solo';

const FOLLOW_UP_HEADING_RE = /follow[- ]?ups?|remaining|tracked\s+in|tracked\b|open\s+(?:items|issues)|clean[- ]core|handoff|not\s+fixed|deferred/i;
const FOLLOW_UP_WORDING_RE = /\b(?:follow[- ]?ups?|follow\s+up|remaining|remains?\s+(?:open|pending|unfixed|a\s+follow|separate)|stays?\s+open|still\s+open|open\s+items?|deferred|clean[- ]core\s+(?:handoff|follow[- ]?up)|not\s+(?:yet\s+)?(?:fixed|implemented|addressed|resolved)|TODO|tracked\s+separately|future\s+work)\b/i;

function escapeRegExp(str) {
  return String(str).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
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
  const blockHasRef = new Map();
  for (const [id, idxs] of blockLines.entries()) {
    const follow = idxs.some((i) => sectionFollow[i] || FOLLOW_UP_WORDING_RE.test(lines[i]));
    blockFollow.set(id, follow);
  }
  return { lines, sectionFollow, blockOfLine, blockFollow, blockHasRef };
}

function parseTokens(text, opts = {}) {
  const forkRepo = normalizeRepo(opts.forkRepo);
  const source = opts.source || 'text';
  const isPrBody = opts.isPrBody === true;
  const patterns = makePatterns(forkRepo);
  const ctx = computeContext(text, isPrBody);
  const result = {
    source,
    isPrBody,
    closeRefs: [],
    trackedRefs: [],
    plainRefs: [],
    bareRefs: [],
    followUpRefs: [],
    errors: [],
    warnings: []
  };
  const consumed = [];
  const overlaps = (start, end) => consumed.some(([a, b]) => start < b && end > a);

  const addTokenRefs = (kind, keyword, listText, listStart, matchIndex) => {
    const line = lineIndexAt(text, matchIndex);
    const lineIdx = line - 1;
    const lineText = ctx.lines[lineIdx] || '';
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
    // Consume the keyword ref-list atoms.
    for (const a of atoms) consumed.push([listStart + a.index, listStart + a.index + a.raw.length]);
    for (const a of atoms) {
      const parsed = parseAtom(a.raw);
      if (!parsed) continue;
      const ref = {
        issue: parsed.issue,
        repo: parsed.repo,
        atom: a.raw,
        kind,
        keyword,
        source,
        line,
        snippet: lineText.trim().slice(0, 160)
      };
      if (!parsed.qualified) {
        result.bareRefs.push({ source, line, token: a.raw, snippet: lineText.trim().slice(0, 160) });
        result.errors.push(source + ':' + line + ': ' + kind + ' token uses bare ' + a.raw + '; use ' + forkRepo + '#' + parsed.issue);
        continue;
      }
      if (!repoMatches(parsed.repo, forkRepo)) {
        result.errors.push(source + ':' + line + ': ' + kind + ' ref ' + a.raw + ' targets non-fork repo ' + parsed.repo + '; use ' + forkRepo + '#' + parsed.issue);
        continue;
      }
      if (kind === 'closing') {
        result.closeRefs.push(ref);
        if (nearFollow) {
          result.errors.push(source + ':' + line + ': closing token for ' + forkRepo + '#' + parsed.issue + ' appears in follow-up context (' + (sectionFollow ? 'follow-up section' : 'follow-up wording') + '): ' + lineText.trim().slice(0, 160));
        }
      } else {
        result.trackedRefs.push(ref);
      }
    }
  };

  // Closing clauses first, then tracked clauses; skip any tracked match that overlaps a closing clause.
  const matches = [];
  for (const m of text.matchAll(patterns.closing)) {
    const listText = m[2];
    const listStart = m.index + m[0].length - listText.length;
    matches.push({ kind: 'closing', m, listText, listStart, start: m.index, end: m.index + m[0].length });
  }
  for (const m of text.matchAll(patterns.tracked)) {
    const listText = m[1];
    const listStart = m.index + m[0].length - listText.length;
    if (matches.some((x) => x.start < m.index + m[0].length && x.end > m.index)) continue;
    matches.push({ kind: 'tracked', m, listText, listStart, start: m.index, end: m.index + m[0].length });
  }
  matches.sort((a, b) => a.start - b.start);
  for (const x of matches) {
    addTokenRefs(x.kind, x.m[1], x.listText, x.listStart, x.start);
  }

  // Plain fork-issue references (not consumed by a Closes/Tracked in clause).
  patterns.forkRef.lastIndex = 0;
  let fm;
  while ((fm = patterns.forkRef.exec(text)) !== null) {
    const start = fm.index;
    const end = start + fm[0].length;
    if (overlaps(start, end)) continue;
    const issue = Number(fm[1] || fm[2]);
    const line = lineIndexAt(text, start);
    const lineIdx = line - 1;
    const lineText = ctx.lines[lineIdx] || '';
    const blockId = ctx.blockOfLine[lineIdx];
    const nearFollow = ctx.sectionFollow[lineIdx] === true || ctx.blockFollow.get(blockId) === true;
    const ref = { issue, source, line, snippet: lineText.trim().slice(0, 160), followUp: nearFollow };
    result.plainRefs.push(ref);
    if (nearFollow) result.followUpRefs.push(ref);
  }

  // Bare #N references anywhere outside URLs / owner/repo#N tokens.
  const stripped = text
    .replace(/https?:\/\/[^\s)]+/g, ' ')
    .replace(/[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+#\d+\b/g, ' ');
  const bareRe = /(?<![A-Za-z0-9_#])#\d+\b/g;
  let bm;
  while ((bm = bareRe.exec(stripped)) !== null) {
    // Approximate original line by locating the token in the original text is unreliable
    // after stripping, so report against the stripped line context.
    const prefix = stripped.slice(0, bm.index);
    const line = prefix.split('\n').length;
    const strippedLine = stripped.split(/\r?\n/)[line - 1] || '';
    if (result.bareRefs.some((b) => b.source === source && b.token === bm[0] && b.line === line)) continue;
    result.bareRefs.push({ source, line, token: bm[0], snippet: strippedLine.trim().slice(0, 160) });
  }
  // Emit bare-ref errors for bare tokens not already reported through a token clause.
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
  const commits = normalizeCommits(input.commits || []);
  const bodyAnalysis = parseTokens(body, { forkRepo, source: 'pr-body', isPrBody: true });
  const commitAnalyses = commits.map((c) => {
    const subjectAnalysis = parseTokens(c.subject, { forkRepo, source: 'commit ' + c.sha + ' subject', isPrBody: false });
    const bodyAnalysisForCommit = parseTokens(c.body, { forkRepo, source: 'commit ' + c.sha, isPrBody: false });
    return { commit: c, subject: subjectAnalysis, body: bodyAnalysisForCommit };
  });
  const errors = [];
  const warnings = [];
  errors.push(...bodyAnalysis.errors);
  for (const a of commitAnalyses) {
    errors.push(...a.subject.errors);
    errors.push(...a.body.errors);
    if (a.subject.closeRefs.length || a.subject.trackedRefs.length || a.subject.plainRefs.length || a.subject.bareRefs.length) {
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
    errors.push('same issue(s) marked Closes and Tracked in/follow-up in the PR body or follow-up section: ' + conflict.map((n) => forkRepo + '#' + n).join(', ') + " (use Closes only for completed issues; Tracked in for follow-ups)");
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
    closeSet,
    trackedSet,
    trackedOnly,
    trackedOnlySet,
    followUpBodySet: followUpBodySet.sort((a, b) => a - b),
    plainIssues: [...new Set(bodyAnalysis.plainRefs.map((r) => r.issue))].sort((a, b) => a - b),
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
  parseTokens,
  normalizeCommits,
  analyzePullRequest,
  extractClosingIssues,
  extractTrackedIssues
};

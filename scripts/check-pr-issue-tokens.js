#!/usr/bin/env node
'use strict';

// CI/local PR issue-token guard.
//
// Enforces the fork issue-token convention on the PR title, PR body and PR commits:
//   - Closes/Fixes/Resolves TON14/L2Solo#N => completed issue; land closes ONLY these.
//   - Tracked in TON14/L2Solo#N => follow-up/tracked issue; never auto-closed.
//   - Closing tokens must be imperative at clause start and not negated/future/
//     conditional or near follow-up wording; closing tokens in follow-up sections are
//     excluded from the close set and flagged as errors.
//   - Every fork issue reference in the PR body must be classified as Closes or
//     Tracked in; every commit body must contain at least one Closes/Tracked in ref.
//   - Markdown fenced code blocks, blockquote lines and inline code spans are ignored
//     (masked before parsing), so example refs there are neither tokens nor bare-ref errors.
//   - PR titles must stay clean imperative: bare #N and fork issue tags/tokens fail.
//   - Bare #N, unqualified closing tokens and non-fork closing refs fail; same issue
//     Closes + Tracked in/follow-up in the PR body fails.
//   - A tracking issue may be Tracked in in commit bodies and Closes in the PR body.
//
// Usage:
//   node scripts/check-pr-issue-tokens.js --event-file "$GITHUB_EVENT_PATH" --commits-file pr-commits.json
//   node scripts/check-pr-issue-tokens.js --title "..." --body-file body.md --commits-file commits.json
//   node scripts/check-pr-issue-tokens.js --selftest
const fs = require('node:fs');
const { analyzePullRequest, DEFAULT_FORK_REPO } = require('./pr-issue-tokens');

function parseArgs(argv) {
  const opts = { forkRepo: process.env.PR_ISSUE_FORK_REPO || DEFAULT_FORK_REPO, json: false, selftest: false, quiet: false };
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if (a === '--selftest') opts.selftest = true;
    else if (a === '--json') opts.json = true;
    else if (a === '--quiet') opts.quiet = true;
    else if (a === '--help' || a === '-h') opts.help = true;
    else if (['--body-file', '--body', '--commits-file', '--event-file', '--repo', '--title'].includes(a)) {
      const v = argv[i + 1];
      if (v === undefined) throw new Error('missing value for ' + a);
      // --repo is the CLI alias for the fork repo whose issue tokens are validated.
      const key = a === '--repo' ? 'forkRepo' : a.slice(2).replace(/-([a-z])/g, (_, c) => c.toUpperCase());
      opts[key] = v;
      i += 1;
    } else {
      throw new Error('unknown argument: ' + a);
    }
  }
  return opts;
}

function loadInputs(opts) {
  let body = opts.body || '';
  let commitsRaw = [];
  if (opts.eventFile) {
    const event = JSON.parse(fs.readFileSync(opts.eventFile, 'utf8'));
    const pr = event.pull_request || event;
    if (pr.body !== undefined) body = pr.body || '';
    if (opts.title === undefined && pr.title !== undefined) opts.title = pr.title;
  }
  if (opts.bodyFile) body = fs.readFileSync(opts.bodyFile, 'utf8');
  if (opts.commitsFile) commitsRaw = JSON.parse(fs.readFileSync(opts.commitsFile, 'utf8'));
  return { body, commitsRaw, title: opts.title !== undefined ? opts.title : '' };
}

function lineList(forkRepo, label, issues) {
  return label + ': ' + (issues.length ? issues.map((n) => forkRepo + '#' + n).join(', ') : '(none)');
}

function printReport(analysis, opts) {
  const f = analysis.forkRepo;
  const out = [];
  out.push('PR issue-token guard (' + f + '): ' + (analysis.title ? 'title="' + analysis.title + '" ' : '') + 'commits=' + analysis.commits.length + ' bodyChars=' + (analysis.bodySourceLength || 0));
  out.push('  ' + lineList(f, 'Close set (land closes only these)', analysis.closeSet));
  out.push('  ' + lineList(f, 'Tracked in (never auto-closed)', analysis.trackedSet));
  out.push('  ' + lineList(f, 'Tracked-only (not closed)', analysis.trackedOnly));
  out.push('  ' + lineList(f, 'Unclassified follow-up mentions', analysis.followUpBodySet.filter((n) => !analysis.trackedSet.includes(n))));
  if (analysis.rejectedClosingIssues.length) out.push('  ' + lineList(f, 'Rejected closing tokens (not in close set)', analysis.rejectedClosingIssues));
  for (const w of analysis.warnings) out.push('  WARN: ' + w);
  for (const e of analysis.errors) out.push('  FAIL: ' + e);
  out.push(analysis.errors.length ? 'RESULT: FAIL (' + analysis.errors.length + ' error(s))' : 'RESULT: PASS (all fork issue tokens classified; close set: ' + (analysis.closeSet.map((n) => f + '#' + n).join(', ') || 'none') + ')');
  if (!opts.quiet) console.log(out.join('\n'));
}

function selftest() {
  const f = 'TON14/L2Solo';
  const cases = [
    {
      name: 'good: Closes tracking issue in PR body + Tracked in commits + Tracked in follow-ups',
      expectPass: true,
      expectClose: [382],
      input: {
        title: 'Close C4 reference statuses and harden CI',
        body: [
          '## Summary',
          '',
          'Reference and CI hygiene update.',
          '',
          'Closes ' + f + '#382',
          '',
          '## Follow-ups',
          '',
          '- Clean-core runtime handoff: Tracked in ' + f + '#291.',
          '- Conversation refresh: Tracked in ' + f + '#383.'
        ].join('\n'),
        commits: [
          { sha: 'aaaaaaaaa', subject: 'Update reference statuses', body: 'Tracked in ' + f + '#382\n\nDetail.' },
          { sha: 'bbbbbbbbb', subject: 'Add CI guard', body: 'Tracked in ' + f + '#382, ' + f + '#383.' }
        ]
      }
    },
    {
      name: 'good: ordinary closing token at line/bullet start with prose after',
      expectPass: true,
      expectClose: [382, 383],
      input: {
        title: 'Clean title',
        body: '## Summary\n\n- Fixes ' + f + '#382\n- Closes ' + f + '#383',
        commits: [{ sha: 'ababababa', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: negated closing "does not fix"',
      expectPass: false,
      expectClose: [],
      input: {
        title: 'Clean title',
        body: 'This PR does not fix ' + f + '#291.',
        commits: [{ sha: 'bbbbbbbbb', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: future closing "will fix ... later"',
      expectPass: false,
      expectClose: [],
      input: {
        title: 'Clean title',
        body: 'We will fix ' + f + '#291 later.',
        commits: [{ sha: 'ccccccccc', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: "cannot close"',
      expectPass: false,
      expectClose: [],
      input: {
        title: 'Clean title',
        body: 'We cannot close ' + f + '#291 in this change.',
        commits: [{ sha: 'cccccccc1', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: "not closing"',
      expectPass: false,
      expectClose: [],
      input: {
        title: 'Clean title',
        body: 'We are not closing ' + f + '#291 here.',
        commits: [{ sha: 'cccccccc2', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: closing keyword mid-sentence (non-imperative)',
      expectPass: false,
      expectClose: [],
      input: {
        title: 'Clean title',
        body: 'This PR closes ' + f + '#291.',
        commits: [{ sha: 'cccccccc3', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'good: fenced code block/blockquote/inline code refs are ignored',
      expectPass: true,
      expectClose: [382],
      input: {
        title: 'Clean title',
        body: [
          '## Summary',
          '',
          'Example commands:',
          '',
          '\x60\x60\x60text',
          'Closes ' + f + '#291',
          '#' + '291',
          '\x60\x60\x60',
          '',
          '> Closes ' + f + '#292',
          '',
          'Inline example \x60Closes ' + f + '#293\x60 and \x60#294\x60.',
          '',
          'Closes ' + f + '#382'
        ].join('\n'),
        commits: [{ sha: 'ddddddddd', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'good: tilde fenced block with bare ref is ignored',
      expectPass: true,
      expectClose: [382],
      input: {
        title: 'Clean title',
        body: '~~~\nSee ' + f + '#291 and #291\n~~~\n\nCloses ' + f + '#382',
        commits: [{ sha: 'dddddddd1', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'good: completed issue closed only in commit and tracked in another',
      expectPass: true,
      expectClose: [400],
      input: {
        title: 'Clean title',
        body: 'Closes ' + f + '#400.\n\nFollow-ups: Tracked in ' + f + '#401.',
        commits: [{ sha: 'eeeeeeeee', subject: 'Fix thing', body: 'Closes ' + f + '#400\nTracked in ' + f + '#401' }]
      }
    },
    {
      name: 'bad: closing token near follow-up wording',
      expectPass: false,
      expectClose: [],
      input: {
        title: 'Clean title',
        body: 'Closes ' + f + '#382 (clean-core follow-up).',
        commits: [{ sha: 'fffffffff', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: closing token inside Follow-ups section is excluded from close set',
      expectPass: false,
      expectClose: [],
      input: {
        title: 'Clean title',
        body: '## Follow-ups\n\n- Closes ' + f + '#291 (remaining runtime handoff).',
        commits: [{ sha: '111111111', subject: 'Work', body: 'Tracked in ' + f + '#291' }]
      }
    },
    {
      name: 'agreement: valid Closes #382 + follow-up-section Closes #291 => close set only #382, error flagged',
      expectPass: false,
      expectClose: [382],
      input: {
        title: 'Clean title',
        body: 'Closes ' + f + '#382\n\n## Follow-ups\n\n- Closes ' + f + '#291 (runtime handoff remains open).',
        commits: [{ sha: '121212121', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: bare #N',
      expectPass: false,
      expectClose: [382],
      input: {
        title: 'Clean title',
        body: 'Closes ' + f + '#382; see #291.',
        commits: [{ sha: '131313131', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: unqualified closing token Closes #N',
      expectPass: false,
      expectClose: [],
      input: {
        title: 'Clean title',
        body: 'Closes #382',
        commits: [{ sha: '141414141', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: same issue Closes + Tracked in inside PR body',
      expectPass: false,
      expectClose: [382],
      input: {
        title: 'Clean title',
        body: 'Closes ' + f + '#382\n\nTracked in ' + f + '#382',
        commits: [{ sha: '151515151', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: same issue closed in PR body and in follow-up section',
      expectPass: false,
      expectClose: [291],
      input: {
        title: 'Clean title',
        body: 'Closes ' + f + '#291\n\n## Follow-ups\n\n- Tracked in ' + f + '#291',
        commits: [{ sha: '161616161', subject: 'Work', body: 'Tracked in ' + f + '#291' }]
      }
    },
    {
      name: 'bad: non-fork closing ref',
      expectPass: false,
      expectClose: [],
      input: {
        title: 'Clean title',
        body: 'Closes pmbstyle/L2Solo#382',
        commits: [{ sha: '171717171', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: unclassified fork mention in PR body',
      expectPass: false,
      expectClose: [],
      input: {
        title: 'Clean title',
        body: 'Runtime issue ' + f + '#291 remains open.',
        commits: [{ sha: '181818181', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: follow-up bullet mentions issue without Tracked in',
      expectPass: false,
      expectClose: [382],
      input: {
        title: 'Clean title',
        body: 'Closes ' + f + '#382\n\n## Follow-ups\n\n- Runtime follow-up remains in ' + f + '#291.',
        commits: [{ sha: '191919191', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: commit missing issue ref',
      expectPass: false,
      expectClose: [382],
      input: {
        title: 'Clean title',
        body: 'Closes ' + f + '#382',
        commits: [{ sha: '202020202', subject: 'Work without ref', body: 'Just a body.' }]
      }
    },
    {
      name: 'bad: commit subject contains issue tag',
      expectPass: false,
      expectClose: [382],
      input: {
        title: 'Clean title',
        body: 'Closes ' + f + '#382',
        commits: [{ sha: '212121212', subject: 'Work ' + f + '#382', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: PR title contains bare #N',
      expectPass: false,
      expectClose: [382],
      input: {
        title: 'Fix #291 handling',
        body: 'Closes ' + f + '#382',
        commits: [{ sha: '222222222', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: PR title contains fork issue tag',
      expectPass: false,
      expectClose: [382],
      input: {
        title: 'Handle ' + f + '#291 regression',
        body: 'Closes ' + f + '#382',
        commits: [{ sha: '232323232', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: negated closing token in commit body',
      expectPass: false,
      expectClose: [],
      input: {
        title: 'Clean title',
        body: 'Tracked in ' + f + '#382.',
        commits: [{ sha: '242424242', subject: 'Work', body: 'We will not close ' + f + '#291 here.\nTracked in ' + f + '#382' }]
      }
    }
  ];
  let failed = 0;
  for (const c of cases) {
    const title = c.input.title !== undefined ? c.input.title : 'Clean PR title';
    const analysis = analyzePullRequest({ title, body: c.input.body, commits: c.input.commits, forkRepo: f });
    const passed = analysis.errors.length === 0;
    let ok = passed === c.expectPass;
    const closeOk = c.expectClose === undefined || JSON.stringify(analysis.closeSet) === JSON.stringify(c.expectClose);
    if (!ok || !closeOk) failed += 1;
    ok = ok && closeOk;
    console.log((ok ? 'PASS' : 'FAIL') + ' [' + c.name + '] errors=' + analysis.errors.length + ' close=' + JSON.stringify(analysis.closeSet) + ' tracked=' + JSON.stringify(analysis.trackedSet));
    if (!ok) {
      if (passed !== c.expectPass) console.log('  expected ' + (c.expectPass ? 'pass' : 'fail') + '; errors: ' + (analysis.errors.slice(0, 4).join(' | ') || '(none)'));
      if (!closeOk) console.log('  expected close=' + JSON.stringify(c.expectClose) + ', got ' + JSON.stringify(analysis.closeSet));
    } else if (!c.expectPass && analysis.rejectedClosingIssues.length) {
      console.log('  rejected closing issues: ' + JSON.stringify(analysis.rejectedClosingIssues));
    }
  }
  if (failed) {
    console.error('SELFTEST FAILED: ' + failed + ' case(s)');
    process.exit(1);
  }
  console.log('SELFTEST PASSED: ' + cases.length + ' issue-token cases');
}

function main() {
  let opts;
  try {
    opts = parseArgs(process.argv.slice(2));
  } catch (err) {
    console.error(err.message);
    process.exit(2);
  }
  if (opts.help) {
    console.log('usage: check-pr-issue-tokens.js [--event-file PATH] [--body-file PATH] [--body TEXT] [--commits-file PATH] [--title TEXT] [--repo OWNER/NAME] [--selftest] [--json]');
    return;
  }
  if (opts.selftest) {
    selftest();
    return;
  }
  let inputs;
  try {
    inputs = loadInputs(opts);
  } catch (err) {
    console.error('ERROR: cannot load PR inputs: ' + err.message);
    process.exit(2);
  }
  const analysis = analyzePullRequest({ title: inputs.title, body: inputs.body, commits: inputs.commitsRaw, forkRepo: opts.forkRepo });
  analysis.bodySourceLength = inputs.body.length;
  if (opts.json) {
    console.log(JSON.stringify({
      forkRepo: analysis.forkRepo,
      title: analysis.title,
      titleErrors: analysis.titleErrors,
      closeSet: analysis.closeSet,
      trackedSet: analysis.trackedSet,
      trackedOnly: analysis.trackedOnly,
      followUpBodySet: analysis.followUpBodySet,
      plainIssues: analysis.plainIssues,
      rejectedClosingIssues: analysis.rejectedClosingIssues,
      closingErrors: analysis.closingErrors,
      errors: analysis.errors,
      warnings: analysis.warnings
    }, null, 2));
  } else {
    printReport(analysis, opts);
  }
  process.exit(analysis.errors.length > 0 ? 1 : 0);
}

main();

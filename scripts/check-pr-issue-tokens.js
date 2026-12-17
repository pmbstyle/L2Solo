#!/usr/bin/env node
'use strict';

// CI/local PR issue-token guard.
//
// Enforces the fork issue-token convention on the PR body and PR commits:
//   - Closes/Fixes/Resolves TON14/L2Solo#N => completed issue; land closes ONLY these.
//   - Tracked in TON14/L2Solo#N => follow-up/tracked issue; never auto-closed.
//   - Every fork issue reference in the PR body must be classified as Closes or
//     Tracked in; every commit body must contain at least one Closes/Tracked in ref.
//   - Closing tokens near follow-up wording or inside a Follow-ups/Remaining open/
//     Tracked in section fail; bare #N, unqualified closing tokens and non-fork
//     closing refs fail; same issue Closes + Tracked in/follow-up in the PR body fails.
//   - A tracking issue may be Tracked in in commit bodies and Closes in the PR body.
//
// Usage:
//   node scripts/check-pr-issue-tokens.js --event-file "$GITHUB_EVENT_PATH" --commits-file pr-commits.json
//   node scripts/check-pr-issue-tokens.js --body-file body.md --commits-file commits.json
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
      opts[a.slice(2).replace(/-([a-z])/g, (_, c) => c.toUpperCase())] = v;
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
  return { body, commitsRaw };
}

function lineList(forkRepo, label, issues) {
  return label + ': ' + (issues.length ? issues.map((n) => forkRepo + '#' + n).join(', ') : '(none)');
}

function printReport(analysis, opts) {
  const f = analysis.forkRepo;
  const out = [];
  out.push('PR issue-token guard (' + f + '): ' + (opts.title ? 'title="' + opts.title + '" ' : '') + 'commits=' + analysis.commits.length + ' bodyChars=' + (analysis.bodySourceLength || 0));
  out.push('  ' + lineList(f, 'Close set (land closes only these)', analysis.closeSet));
  out.push('  ' + lineList(f, 'Tracked in (never auto-closed)', analysis.trackedSet));
  out.push('  ' + lineList(f, 'Tracked-only (not closed)', analysis.trackedOnly));
  out.push('  ' + lineList(f, 'Unclassified follow-up mentions', analysis.followUpBodySet.filter((n) => !analysis.trackedSet.includes(n))));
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
      input: {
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
      name: 'good: completed issue closed only in commit and tracked in another',
      expectPass: true,
      input: {
        body: 'Closes ' + f + '#400.\n\nFollow-ups: Tracked in ' + f + '#401.',
        commits: [{ sha: 'ccccccccc', subject: 'Fix thing', body: 'Closes ' + f + '#400\nTracked in ' + f + '#401' }]
      }
    },
    {
      name: 'bad: closing token near follow-up wording',
      expectPass: false,
      input: {
        body: 'Closes ' + f + '#382 (clean-core follow-up).',
        commits: [{ sha: 'ddddddddd', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: closing token inside Follow-ups section',
      expectPass: false,
      input: {
        body: '## Follow-ups\n\n- Closes ' + f + '#291 (remaining runtime handoff).',
        commits: [{ sha: 'eeeeeeeee', subject: 'Work', body: 'Tracked in ' + f + '#291' }]
      }
    },
    {
      name: 'bad: bare #N',
      expectPass: false,
      input: {
        body: 'Closes ' + f + '#382; see #291.',
        commits: [{ sha: 'fffffffff', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: unqualified closing token Closes #N',
      expectPass: false,
      input: {
        body: 'Closes #382',
        commits: [{ sha: '111111111', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: same issue Closes + Tracked in inside PR body',
      expectPass: false,
      input: {
        body: 'Closes ' + f + '#382\n\nTracked in ' + f + '#382',
        commits: [{ sha: '222222222', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: same issue closed in PR body and in follow-up section',
      expectPass: false,
      input: {
        body: 'Closes ' + f + '#291\n\n## Follow-ups\n\n- Tracked in ' + f + '#291',
        commits: [{ sha: '333333333', subject: 'Work', body: 'Tracked in ' + f + '#291' }]
      }
    },
    {
      name: 'bad: non-fork closing ref',
      expectPass: false,
      input: {
        body: 'Closes pmbstyle/L2Solo#382',
        commits: [{ sha: '444444444', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: unclassified fork mention in PR body',
      expectPass: false,
      input: {
        body: 'Runtime issue ' + f + '#291 remains open.',
        commits: [{ sha: '555555555', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: follow-up bullet mentions issue without Tracked in',
      expectPass: false,
      input: {
        body: 'Closes ' + f + '#382\n\n## Follow-ups\n\n- Runtime follow-up remains in ' + f + '#291.',
        commits: [{ sha: '666666666', subject: 'Work', body: 'Tracked in ' + f + '#382' }]
      }
    },
    {
      name: 'bad: commit missing issue ref',
      expectPass: false,
      input: {
        body: 'Closes ' + f + '#382',
        commits: [{ sha: '777777777', subject: 'Work without ref', body: 'Just a body.' }]
      }
    },
    {
      name: 'bad: commit subject contains issue tag',
      expectPass: false,
      input: {
        body: 'Closes ' + f + '#382',
        commits: [{ sha: '888888888', subject: 'Work ' + f + '#382', body: 'Tracked in ' + f + '#382' }]
      }
    }
  ];
  let failed = 0;
  for (const c of cases) {
    const analysis = analyzePullRequest({ body: c.input.body, commits: c.input.commits, forkRepo: f });
    const passed = analysis.errors.length === 0;
    const ok = passed === c.expectPass;
    if (!ok) failed += 1;
    console.log((ok ? 'PASS' : 'FAIL') + ' [' + c.name + '] errors=' + analysis.errors.length + ' close=' + JSON.stringify(analysis.closeSet) + ' tracked=' + JSON.stringify(analysis.trackedSet));
    if (!ok) {
      console.log('  expected ' + (c.expectPass ? 'pass' : 'fail') + '; errors: ' + (analysis.errors.slice(0, 4).join(' | ') || '(none)'));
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
    console.log('usage: check-pr-issue-tokens.js [--event-file PATH] [--body-file PATH] [--body TEXT] [--commits-file PATH] [--repo OWNER/NAME] [--selftest] [--json]');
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
  const analysis = analyzePullRequest({ body: inputs.body, commits: inputs.commitsRaw, forkRepo: opts.forkRepo });
  analysis.bodySourceLength = inputs.body.length;
  if (opts.json) {
    console.log(JSON.stringify({ forkRepo: analysis.forkRepo, closeSet: analysis.closeSet, trackedSet: analysis.trackedSet, trackedOnly: analysis.trackedOnly, followUpBodySet: analysis.followUpBodySet, plainIssues: analysis.plainIssues, errors: analysis.errors, warnings: analysis.warnings }, null, 2));
  } else {
    printReport(analysis, opts);
  }
  process.exit(analysis.errors.length > 0 ? 1 : 0);
}

main();

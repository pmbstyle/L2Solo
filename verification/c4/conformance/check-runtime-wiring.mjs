#!/usr/bin/env node
// Static runtime-wiring gate for C4 conformance blocking rules.
//
// Reads verification/c4/conformance/runtime-wiring.json and verifies:
//   1. Exact 1-to-1 coverage of verification/c4/conformance/blocking-rules.json
//      (every blocking rule classified as runtime-wired, core-only, or data-only;
//      no unknown, duplicate, or out-of-order entries).
//   2. Every declared rule exists in verification/c4/rule-registry.json when present.
//   3. For every "runtime-wired" rule:
//      - at least one call entry targets a non-test file under crates/l2-server/src/
//      - every call entry's file exists, is not under tests/, does not have an
//        inner `#![cfg(...test...)]` attribute, and is not declared via
//        `#[cfg(...test...)] mod <name>;` (including `#[path = "..."]`)
//      - every call entry's symbol appears as an actual CALL SITE (`sym(...)`,
//        `sym::<...>(...)`, or `sym!(...)`) — NOT a `fn sym` definition, NOT a
//        `use` import, NOT a struct/pattern field, NOT a type annotation, and
//        NOT a comment, string, or `#[cfg(test)]` block.
//        (Entries may opt in to `"kind": "const"` only for UPPER_SNAKE_CASE
//        constants used in executable code outside `const`/`static` declarations.)
//
// Modes:
//   --check (default)  verify runtime-wiring.json against the workspace
//   --selftest         run positive/negative parser and checker self-tests
//   --summary          print JSON summary counts only (still validates)
//
// Pure Node.js, zero cargo calls. Exit codes: 0 ok, 1 violation, 2 config/io error.

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../..');
const DEFAULT_WIRING = path.join(HERE, 'runtime-wiring.json');
const DEFAULT_BLOCKING = path.join(HERE, 'blocking-rules.json');
const DEFAULT_REGISTRY = path.join(REPO_ROOT, 'verification/c4/rule-registry.json');

const ALLOWED_STATUSES = new Set(['runtime-wired', 'core-only', 'data-only']);
const ALLOWED_KINDS = new Set(['call', 'const']);
const IDENT_RE = /^[A-Za-z_][A-Za-z0-9_]*$/;
const UPPER_CONST_RE = /^[A-Z][A-Z0-9_]+$/;

function die(msg, code = 2) {
  console.error('ERROR: ' + msg);
  process.exit(code);
}

/**
 * Strip Rust comments (//, /* ... *\/ nested) and string/char/raw-string literals
 * by replacing stripped bytes with spaces while preserving newlines, so
 * `cleaned.length === src.length` and every character offset matches `src`.
 */
export function stripCommentsAndStrings(src) {
  const n = src.length;
  const out = new Array(n);
  let i = 0;

  while (i < n) {
    const ch = src[i];
    const next = i + 1 < n ? src[i + 1] : '';

    // Line comment
    if (ch === '/' && next === '/') {
      out[i] = ' ';
      out[i + 1] = ' ';
      i += 2;
      while (i < n && src[i] !== '\n') {
        out[i] = ' ';
        i += 1;
      }
      continue;
    }

    // Nested block comment
    if (ch === '/' && next === '*') {
      out[i] = ' ';
      out[i + 1] = ' ';
      i += 2;
      let depth = 1;
      while (i < n && depth > 0) {
        if (src[i] === '/' && src[i + 1] === '*') {
          out[i] = ' ';
          out[i + 1] = ' ';
          depth += 1;
          i += 2;
        } else if (src[i] === '*' && src[i + 1] === '/') {
          out[i] = ' ';
          out[i + 1] = ' ';
          depth -= 1;
          i += 2;
        } else {
          out[i] = src[i] === '\n' ? '\n' : ' ';
          i += 1;
        }
      }
      continue;
    }

    // Raw string / raw byte string: r#"..."#, br#"..."#, cr#"..."#
    const isRawStart =
      (ch === 'r' && (next === '"' || next === '#')) ||
      ((ch === 'b' || ch === 'c') && next === 'r' && (src[i + 2] === '"' || src[i + 2] === '#'));
    if (isRawStart && (i === 0 || !/[A-Za-z0-9_]/.test(src[i - 1]))) {
      let j = ch === 'r' ? i + 1 : i + 2;
      let hashes = 0;
      while (j < n && src[j] === '#') {
        hashes += 1;
        j += 1;
      }
      if (src[j] === '"') {
        for (let k = i; k <= j; k += 1) out[k] = ' ';
        j += 1;
        const closer = '"' + '#'.repeat(hashes);
        while (j < n) {
          if (src.startsWith(closer, j)) {
            for (let k = 0; k < closer.length; k += 1) out[j + k] = ' ';
            j += closer.length;
            break;
          }
          out[j] = src[j] === '\n' ? '\n' : ' ';
          j += 1;
        }
        i = j;
        continue;
      }
    }

    // Normal string / byte string / c-string: "...", b"...", c"..."
    const isStrStart =
      ch === '"' ||
      ((ch === 'b' || ch === 'c') && next === '"' && (i === 0 || !/[A-Za-z0-9_]/.test(src[i - 1])));
    if (isStrStart) {
      out[i] = ' ';
      let j = i + 1;
      if (ch !== '"') {
        out[j] = ' ';
        j += 1;
      }
      while (j < n) {
        if (src[j] === '\\') {
          out[j] = ' ';
          if (j + 1 < n) out[j + 1] = src[j + 1] === '\n' ? '\n' : ' ';
          j += 2;
          continue;
        }
        if (src[j] === '"') {
          out[j] = ' ';
          j += 1;
          break;
        }
        out[j] = src[j] === '\n' ? '\n' : ' ';
        j += 1;
      }
      i = j;
      continue;
    }

    // Char literal / byte char literal (avoid confusing lifetimes like 'a: i32)
    const isByteChar = ch === 'b' && next === "'" && (i === 0 || !/[A-Za-z0-9_]/.test(src[i - 1]));
    if (ch === "'" || isByteChar) {
      const start = isByteChar ? i + 1 : i;
      if (start + 2 < n && src[start + 1] === '\\') {
        let j = start + 2;
        while (j < n && src[j] !== "'" && src[j] !== '\n' && j - start < 12) j += 1;
        if (j < n && src[j] === "'") {
          for (let k = i; k <= j; k += 1) out[k] = ' ';
          i = j + 1;
          continue;
        }
      } else if (start + 2 < n && src[start + 2] === "'") {
        for (let k = i; k <= start + 2; k += 1) out[k] = ' ';
        i = start + 3;
        continue;
      }
    }

    out[i] = ch;
    i += 1;
  }

  return out.join('');
}

/**
 * Return true if a cfg(...) expression selects test builds:
 *   test, all(test, ...), any(test, ...), etc.
 * Returns false for `not(test)`.
 */
function cfgExprIncludesTest(expr) {
  const s = expr.replace(/\s+/g, '');
  if (s === 'test') return true;
  if (/^not\(/.test(s)) return false;
  if (s.startsWith('all(') && s.endsWith(')')) {
    return splitTopLevelArgs(s.slice(4, -1)).some((a) => cfgExprIncludesTest(a));
  }
  if (s.startsWith('any(') && s.endsWith(')')) {
    const args = splitTopLevelArgs(s.slice(4, -1));
    return args.length > 0 && args.every((a) => cfgExprIncludesTest(a));
  }
  return false;
}

function splitTopLevelArgs(s) {
  const parts = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < s.length; i += 1) {
    if (s[i] === '(') depth += 1;
    else if (s[i] === ')') depth = Math.max(0, depth - 1);
    else if (s[i] === ',' && depth === 0) {
      parts.push(s.slice(start, i));
      start = i + 1;
    }
  }
  if (start <= s.length) parts.push(s.slice(start));
  return parts;
}

/**
 * Detect whether a Rust file has a top-level (brace depth 0) crate/module
 * `#![cfg(...test...)]` inner attribute. Ignores inner attributes nested inside
 * inline `mod tests { #![cfg(test)] ... }` blocks.
 */
export function hasInnerCfgTest(rawSrc) {
  const cleaned = stripCommentsAndStrings(rawSrc);
  const re = /#\s*!\s*\[\s*cfg\s*\(/g;
  let depthBrace = 0;
  let cursor = 0;
  let m;
  while ((m = re.exec(cleaned)) !== null) {
    for (let k = cursor; k < m.index; k += 1) {
      if (cleaned[k] === '{') depthBrace += 1;
      else if (cleaned[k] === '}') depthBrace = Math.max(0, depthBrace - 1);
    }
    cursor = m.index;
    if (depthBrace !== 0) continue;
    let j = m.index + m[0].length;
    let depth = 1;
    while (j < cleaned.length && depth > 0) {
      if (cleaned[j] === '(') depth += 1;
      else if (cleaned[j] === ')') depth -= 1;
      j += 1;
    }
    const expr = cleaned.slice(m.index + m[0].length, j - 1);
    if (cfgExprIncludesTest(expr)) return true;
  }
  return false;
}

/**
 * Extract `#[path = "..."]` string value from raw attributes between rawSrc[start..end].
 */
function extractPathAttr(rawSlice) {
  const m = rawSlice.match(/#\s*\[\s*path\s*=\s*"([^"]+)"\s*\]/);
  return m ? m[1] : null;
}

/**
 * Find the end offset of a balanced `[...]` attribute starting at `openBracket`.
 */
function skipAttr(src, openBracket) {
  let depth = 0;
  let j = openBracket;
  while (j < src.length) {
    if (src[j] === '[') depth += 1;
    else if (src[j] === ']') {
      depth -= 1;
      if (depth === 0) return j + 1;
    }
    j += 1;
  }
  return src.length;
}

/**
 * Strip `#[cfg(...test...)]` items (inline `mod tests { ... }`, `fn foo() -> [u8; 4] { ... }`,
 * or external `mod tests;`) and collect external `mod <name>;` entries (with optional
 * `#[path = "..."]` override).
 */
export function stripCfgTest(cleanedSrc, rawSrcForPaths = null) {
  const cfgTestMods = [];
  const cfgRe = /#\s*\[\s*cfg\s*\(/g;
  let out = '';
  let cursor = 0;

  while (true) {
    cfgRe.lastIndex = cursor;
    const match = cfgRe.exec(cleanedSrc);
    if (!match) {
      out += cleanedSrc.slice(cursor);
      break;
    }
    // Parse balanced cfg(...) expression.
    let p = match.index + match[0].length;
    let pDepth = 1;
    while (p < cleanedSrc.length && pDepth > 0) {
      if (cleanedSrc[p] === '(') pDepth += 1;
      else if (cleanedSrc[p] === ')') pDepth -= 1;
      p += 1;
    }
    const expr = cleanedSrc.slice(match.index + match[0].length, p - 1);
    if (!cfgExprIncludesTest(expr)) {
      out += cleanedSrc.slice(cursor, p);
      cursor = p;
      continue;
    }

    // Advance past closing `]` of this #[cfg(...)] attribute.
    let j = p;
    const n = cleanedSrc.length;
    while (j < n && cleanedSrc[j] !== ']') j += 1;
    if (j < n) j += 1;

    out += cleanedSrc.slice(cursor, match.index);

    // Skip whitespace and any following attributes (e.g. #[allow(...)], #[path = "..."]).
    const attrStart = match.index;
    while (j < n) {
      while (j < n && /\s/.test(cleanedSrc[j])) j += 1;
      if (cleanedSrc[j] === '#') {
        let k = j + 1;
        while (k < n && /\s/.test(cleanedSrc[k])) k += 1;
        if (cleanedSrc[k] === '[') {
          j = skipAttr(cleanedSrc, k);
          continue;
        }
      }
      break;
    }
    const attrEnd = j;

    // Check for `mod <name>;` (possibly with visibility prefix `pub(...)`).
    const tailSlice = cleanedSrc.slice(j, Math.min(n, j + 200));
    const modDecl = tailSlice.match(/^(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;/);
    if (modDecl) {
      const pathOverride = rawSrcForPaths ? extractPathAttr(rawSrcForPaths.slice(attrStart, attrEnd)) : null;
      cfgTestMods.push({ name: modDecl[1], path: pathOverride });
      cursor = j + modDecl[0].length;
      continue;
    }

    // Otherwise skip the item body tracking (), [], and {} depth so array
    // return types like `-> [u8; 4] { ... }` never terminate skipping early.
    let depthParen = 0;
    let depthBracket = 0;
    let foundEnd = false;
    while (j < n) {
      const c = cleanedSrc[j];
      if (c === '(') depthParen += 1;
      else if (c === ')') depthParen = Math.max(0, depthParen - 1);
      else if (c === '[') depthBracket += 1;
      else if (c === ']') depthBracket = Math.max(0, depthBracket - 1);
      else if (c === ';' && depthParen === 0 && depthBracket === 0) {
        cursor = j + 1;
        foundEnd = true;
        break;
      } else if (c === '{' && depthParen === 0 && depthBracket === 0) {
        let brace = 0;
        while (j < n) {
          if (cleanedSrc[j] === '{') brace += 1;
          else if (cleanedSrc[j] === '}') {
            brace -= 1;
            if (brace === 0) {
              j += 1;
              break;
            }
          }
          j += 1;
        }
        cursor = j;
        foundEnd = true;
        break;
      }
      j += 1;
    }
    if (!foundEnd) {
      cursor = n;
      break;
    }
    out += ' ';
  }

  return { code: out, cfgTestMods };
}

/**
 * Strip `use ...;` statements (including `pub use ...;` and `pub(in ...) use ...;`,
 * with no fixed lookahead cap) and multiline grouped imports.
 */
const USE_PREFIX_RE = /^(?:pub(?:\s*\([^)]*\))?\s+)?use\b/;

export function stripUseStatements(code) {
  const n = code.length;
  let out = '';
  let i = 0;

  while (i < n) {
    const prev = i === 0 ? '\n' : code[i - 1];
    const atBoundary = prev === '\n' || prev === ';' || prev === '{' || prev === '}' || prev === ' ' || prev === '\t';
    if (atBoundary) {
      const ch = code[i];
      if (ch === 'u' || ch === 'p') {
        const m = USE_PREFIX_RE.exec(code.slice(i));
        if (m) {
          const before = i > 0 ? code[i - 1] : '';
          if (!before || !/[A-Za-z0-9_:]/.test(before)) {
            let j = i + m[0].length;
            let depth = 0;
            while (j < n) {
              if (code[j] === '{') depth += 1;
              else if (code[j] === '}') depth = Math.max(0, depth - 1);
              else if (code[j] === ';' && depth === 0) {
                j += 1;
                break;
              }
              j += 1;
            }
            out += ' ';
            i = j;
            continue;
          }
        }
      }
    }
    out += code[i];
    i += 1;
  }
  return out;
}

export function extractExecutableCode(rawSrc) {
  if (hasInnerCfgTest(rawSrc)) {
    return { executable: '', cfgTestMods: [], innerCfgTest: true };
  }
  const noComments = stripCommentsAndStrings(rawSrc);
  const { code: noTests, cfgTestMods } = stripCfgTest(noComments, null);
  const executable = stripUseStatements(noTests);
  return { executable, cfgTestMods, innerCfgTest: false };
}

function collectRsFiles(dir, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) collectRsFiles(full, out);
    else if (entry.isFile() && entry.name.endsWith('.rs')) out.push(full);
  }
  return out;
}

/**
 * Collect external `#[cfg(...test...)] mod <name>;` declarations from a cleaned source,
 * including those nested inside inline `mod foo { ... }` blocks, with raw `#[path = "..."]`
 * lookups.
 */
function findCfgTestModDecls(rawSrc) {
  const decls = [];
  const cleaned = stripCommentsAndStrings(rawSrc);
  // Match raw path attr separately via a simple scan on rawSrc for `#[cfg(` near `mod`.
  const re = /#\s*\[\s*cfg\s*\(/g;
  let m;
  while ((m = re.exec(cleaned)) !== null) {
    let p = m.index + m[0].length;
    let d = 1;
    while (p < cleaned.length && d > 0) {
      if (cleaned[p] === '(') d += 1;
      else if (cleaned[p] === ')') d -= 1;
      p += 1;
    }
    if (!cfgExprIncludesTest(cleaned.slice(m.index + m[0].length, p - 1))) continue;
    let j = p;
    while (j < cleaned.length && cleaned[j] !== ']') j += 1;
    if (j < cleaned.length) j += 1;
    const attrsEnd = (() => {
      let cur = j;
      while (cur < cleaned.length) {
        while (cur < cleaned.length && /\s/.test(cleaned[cur])) cur += 1;
        if (cleaned[cur] === '#') {
          let k = cur + 1;
          while (k < cleaned.length && /\s/.test(cleaned[k])) k += 1;
          if (cleaned[k] === '[') {
            cur = skipAttr(cleaned, k);
            continue;
          }
        }
        break;
      }
      return cur;
    })();
    const modDecl = cleaned
      .slice(attrsEnd, Math.min(cleaned.length, attrsEnd + 200))
      .match(/^(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;/);
    if (modDecl) {
      // `stripCommentsAndStrings` preserves exact character offsets, so
      // `rawSrc.slice(m.index, attrsEnd)` matches the exact attribute block.
      const pathOverride = extractPathAttr(rawSrc.slice(m.index, attrsEnd));
      decls.push({ name: modDecl[1], path: pathOverride });
    }
  }
  return decls;
}

function discoverCfgTestFiles(repoRoot) {
  const excluded = new Set();
  const cratesDir = path.join(repoRoot, 'crates');
  for (const rsFile of collectRsFiles(cratesDir)) {
    const raw = fs.readFileSync(rsFile, 'utf8');
    const relSelf = path.relative(repoRoot, rsFile).replaceAll('\\', '/');
    if (hasInnerCfgTest(raw)) {
      excluded.add(relSelf);
      continue;
    }
    if (!/cfg\s*\(/.test(raw)) continue;
    const decls = findCfgTestModDecls(raw);
    if (decls.length === 0) continue;
    const dir = path.dirname(rsFile);
    const stem = path.basename(rsFile, '.rs');
    const searchDirs = stem === 'mod' || stem === 'lib' || stem === 'main' ? [dir] : [dir, path.join(dir, stem)];
    for (const decl of decls) {
      if (decl.path) {
        for (const base of searchDirs) {
          const candidate = path.resolve(base, decl.path);
          if (fs.existsSync(candidate)) {
            excluded.add(path.relative(repoRoot, candidate).replaceAll('\\', '/'));
          }
        }
      }
      for (const base of searchDirs) {
        for (const candidate of [path.join(base, `${decl.name}.rs`), path.join(base, decl.name, 'mod.rs')]) {
          if (fs.existsSync(candidate)) {
            excluded.add(path.relative(repoRoot, candidate).replaceAll('\\', '/'));
          }
        }
      }
    }
  }
  return excluded;
}

function isUnderTestsDir(relPath) {
  return relPath.split('/').includes('tests');
}

/**
 * Verify that `symbol` appears as a real CALL SITE in stripped executable Rust code:
 *   sym(...), sym::<...>(...), or sym!(...)
 * Explicitly rejects:
 *   - function/method definitions (`fn sym(...)`, `fn sym<T>(...)`)
 *   - bare identifiers (struct fields, enum variants, type annotations, patterns)
 */
export function hasCallSite(code, symbol) {
  // Match `sym` followed by optional turbofish `::<...>` (non-nested/1-level) and `(` or `!(`.
  const callRe = new RegExp(`(?<![A-Za-z0-9_])${symbol}(?:\\s*::\\s*<(?:[^<>]|<[^<>]*>)*>)?\\s*(?:\\(|!\\s*\\()`, 'g');
  let m;
  while ((m = callRe.exec(code)) !== null) {
    // Reject `fn sym(` definitions (look behind across whitespace for `fn` keyword).
    const before = code.slice(Math.max(0, m.index - 24), m.index);
    if (/\bfn\s+$/.test(before)) continue;
    // Reject `struct`/`enum`/`type`/`trait` edge cases (defensive).
    if (/\b(?:struct|enum|type|trait|mod)\s+$/.test(before)) continue;
    return true;
  }
  return false;
}

/**
 * Verify that an UPPER_SNAKE_CASE constant is referenced outside its own declaration
 * (`const SYM:` / `static SYM:`).
 */
export function hasConstUse(code, symbol) {
  if (!UPPER_CONST_RE.test(symbol)) return false;
  const re = new RegExp(`(?<![A-Za-z0-9_])${symbol}(?![A-Za-z0-9_])`, 'g');
  let m;
  while ((m = re.exec(code)) !== null) {
    const before = code.slice(Math.max(0, m.index - 24), m.index);
    if (/\b(?:const|static(?:\s+mut)?)\s+$/.test(before)) continue;
    return true;
  }
  return false;
}

/**
 * Pure validator reusable by CLI and tests.
 */
export function verifyRuntimeWiring({ repoRoot, wiringDoc, blockingIds, registryIds = null }) {
  const violations = [];
  const counts = { total: 0, runtimeWired: 0, coreOnly: 0, dataOnly: 0 };

  if (!wiringDoc || typeof wiringDoc !== 'object' || Array.isArray(wiringDoc)) {
    return { ok: false, counts, violations: ['runtime-wiring.json must be a JSON object'] };
  }
  if (wiringDoc.schemaVersion !== 1) {
    violations.push('runtime-wiring.json schemaVersion must be 1');
  }
  if (!wiringDoc.rules || typeof wiringDoc.rules !== 'object' || Array.isArray(wiringDoc.rules)) {
    return { ok: false, counts, violations: [...violations, 'runtime-wiring.json missing rules object'] };
  }

  const ruleKeys = Object.keys(wiringDoc.rules);
  const sortedKeys = [...ruleKeys].sort();
  for (let i = 0; i < ruleKeys.length; i += 1) {
    if (ruleKeys[i] !== sortedKeys[i]) {
      violations.push('runtime-wiring.json rules keys must be sorted alphabetically');
      break;
    }
  }

  const blockingSet = new Set(blockingIds);
  const wiringSet = new Set(ruleKeys);

  for (const id of blockingIds) {
    if (!wiringSet.has(id)) {
      violations.push(`blocking rule missing from runtime-wiring.json: ${id}`);
    }
  }
  for (const id of ruleKeys) {
    if (!blockingSet.has(id)) {
      violations.push(`runtime-wiring.json rule is not in blocking-rules.json: ${id}`);
    }
    if (registryIds && !registryIds.has(id)) {
      violations.push(`runtime-wiring.json rule missing from rule-registry.json: ${id}`);
    }
  }

  const cfgTestFiles = discoverCfgTestFiles(repoRoot);
  const fileCache = new Map();

  function loadExecutable(relFile) {
    if (fileCache.has(relFile)) return fileCache.get(relFile);
    const full = path.join(repoRoot, relFile);
    if (!fs.existsSync(full) || !fs.statSync(full).isFile()) {
      fileCache.set(relFile, null);
      return null;
    }
    const { executable } = extractExecutableCode(fs.readFileSync(full, 'utf8'));
    fileCache.set(relFile, executable);
    return executable;
  }

  for (const id of sortedKeys) {
    const entry = wiringDoc.rules[id];
    counts.total += 1;
    if (!entry || typeof entry !== 'object' || Array.isArray(entry)) {
      violations.push(`${id}: entry must be a JSON object`);
      continue;
    }
    if (!ALLOWED_STATUSES.has(entry.status)) {
      violations.push(`${id}: invalid status "${entry.status}" (expected runtime-wired|core-only|data-only)`);
      continue;
    }

    if (entry.status === 'runtime-wired') {
      counts.runtimeWired += 1;
      if (!Array.isArray(entry.calls) || entry.calls.length === 0) {
        violations.push(`${id}: runtime-wired entry must declare non-empty calls[]`);
        continue;
      }
      let hasServerCall = false;
      for (const call of entry.calls) {
        if (!call || typeof call !== 'object') {
          violations.push(`${id}: call entry must be an object { file, symbol }`);
          continue;
        }
        const relFile = typeof call.file === 'string' ? call.file.replaceAll('\\', '/') : '';
        const symbol = typeof call.symbol === 'string' ? call.symbol.trim() : '';
        const kind = call.kind === undefined ? 'call' : call.kind;
        if (!ALLOWED_KINDS.has(kind)) {
          violations.push(`${id}: invalid call kind "${kind}" (expected call|const)`);
          continue;
        }
        if (!relFile || !relFile.endsWith('.rs')) {
          violations.push(`${id}: call entry file must be a .rs path (got "${relFile}")`);
          continue;
        }
        if (relFile.startsWith('/') || relFile.includes('..')) {
          violations.push(`${id}: call entry file must be repo-relative without '..' ("${relFile}")`);
          continue;
        }
        if (!IDENT_RE.test(symbol)) {
          violations.push(`${id}: call entry symbol must be a Rust identifier (got "${symbol}")`);
          continue;
        }
        if (isUnderTestsDir(relFile)) {
          violations.push(`${id}: call entry points into tests/ directory ("${relFile}")`);
          continue;
        }
        if (cfgTestFiles.has(relFile)) {
          violations.push(`${id}: call entry points into #[cfg(test)] / #![cfg(test)] module file ("${relFile}")`);
          continue;
        }
        if (relFile.startsWith('crates/l2-server/src/')) {
          hasServerCall = true;
        }
        const code = loadExecutable(relFile);
        if (code === null) {
          violations.push(`${id}: call entry file not found ("${relFile}")`);
          continue;
        }
        const ok = kind === 'const' ? hasConstUse(code, symbol) : hasCallSite(code, symbol);
        if (!ok) {
          violations.push(
            kind === 'const'
              ? `${id}: constant "${symbol}" not referenced in non-test executable code of "${relFile}"`
              : `${id}: call site "${symbol}(...)" not found in non-test executable code of "${relFile}"`,
          );
        }
      }
      if (!hasServerCall) {
        violations.push(`${id}: runtime-wired entry must include at least one call under crates/l2-server/src/`);
      }
    } else if (entry.status === 'core-only') {
      counts.coreOnly += 1;
      if (typeof entry.reason !== 'string' || !entry.reason.trim()) {
        violations.push(`${id}: core-only entry requires a non-empty reason`);
      }
    } else if (entry.status === 'data-only') {
      counts.dataOnly += 1;
      if (typeof entry.reason !== 'string' || !entry.reason.trim()) {
        violations.push(`${id}: data-only entry requires a non-empty reason`);
      }
    }
  }

  return { ok: violations.length === 0, counts, violations };
}

function runSelftest() {
  const tmpBase = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-wiring-selftest-'));
  const fail = (msg) => {
    fs.rmSync(tmpBase, { recursive: true, force: true });
    console.error('SELFTEST FAIL: ' + msg);
    process.exit(1);
  };
  try {
    const serverDir = path.join(tmpBase, 'crates/l2-server/src');
    const testsDir = path.join(tmpBase, 'crates/l2-server/tests');
    fs.mkdirSync(serverDir, { recursive: true });
    fs.mkdirSync(testsDir, { recursive: true });
    fs.writeFileSync(
      path.join(serverDir, 'lib.rs'),
      [
        'use l2_core::{only_imported, multiline_a,',
        '    multiline_b};',
        'pub use l2_core::reexported_only;',
        'pub(in crate::some::very::long::module::path::name) use l2_core::long_pub_in_use;',
        'pub const MAX_LIMIT_USED: i64 = 100;',
        'pub const MAX_LIMIT_DECL_ONLY: i64 = 200;',
        'pub fn def_only_stub() {}',
        'pub struct Holder { pub field_only_sym: bool }',
        '// comment_only_sym()',
        '/* block_comment_sym() /* nested */ */',
        '#[cfg( test )]',
        'mod external_tests;',
        '#[cfg(all(test, unix))]',
        '#[path = "custom_path_t.rs"]',
        'mod renamed_tests;',
        '/* ' + 'x'.repeat(700) + ' */',
        '#[cfg(test)]',
        '#[path = "far_comment_path_t.rs"]',
        'mod far_comment_tests;',
        '#[cfg(any(test, unix))]',
        'pub fn unix_or_test() { unix_or_test_sym(); }',
        '#[cfg(test)]',
        'fn array_ret_test() -> [u8; 4] { leaked_ret_arr(); [0; 4] }',
        '#[cfg(all(test, not(feature = "x")))]',
        'fn cfg_all_test() { leaked_cfg_all(); }',
        'pub fn run(h: Holder) -> bool {',
        '    let _url = "https://example.com/string_literal_sym()";',
        '    let _raw = r#"raw_literal_sym()"#;',
        '    let _c = MAX_LIMIT_USED;',
        '    let _f = h.field_only_sym;',
        '    real_call_sym(1);',
        '    turbofish_sym::<i32>(2);',
        '    h.field_only_sym',
        '}',
        'mod inner_test_file;',
        'mod nested_inner_attr_mod {',
        '    #![cfg(test)]',
        '    fn nested_t() { nested_inner_attr_sym(); }',
        '}',
        '#[cfg(test)]',
        'mod tests {',
        '    fn t() { test_only_sym(); }',
        '}',
      ].join('\n'),
    );
    fs.writeFileSync(
      path.join(serverDir, 'external_tests.rs'),
      'pub fn helper() { external_test_sym(); }\n',
    );
    fs.writeFileSync(
      path.join(serverDir, 'custom_path_t.rs'),
      'pub fn helper() { custom_path_sym(); }\n',
    );
    fs.writeFileSync(
      path.join(serverDir, 'far_comment_path_t.rs'),
      'pub fn helper() { far_comment_path_sym(); }\n',
    );
    fs.writeFileSync(
      path.join(serverDir, 'inner_test_file.rs'),
      '#![cfg(test)]\npub fn inner() { inner_cfg_test_sym(); }\n',
    );
    fs.writeFileSync(
      path.join(testsDir, 'it.rs'),
      'fn it() { tests_dir_sym(); }\n',
    );

    const check = (label, wiringDoc, expectOk) => {
      const res = verifyRuntimeWiring({
        repoRoot: tmpBase,
        wiringDoc,
        blockingIds: ['rule.a'],
        registryIds: new Set(['rule.a']),
      });
      if (res.ok !== expectOk) {
        fail(`${label}: expected ok=${expectOk}, got ok=${res.ok} violations=${JSON.stringify(res.violations)}`);
      }
    };

    // Positive controls.
    check(
      'positive real call',
      { schemaVersion: 1, rules: { 'rule.a': { status: 'runtime-wired', calls: [{ file: 'crates/l2-server/src/lib.rs', symbol: 'real_call_sym' }] } } },
      true,
    );
    check(
      'positive turbofish call',
      { schemaVersion: 1, rules: { 'rule.a': { status: 'runtime-wired', calls: [{ file: 'crates/l2-server/src/lib.rs', symbol: 'turbofish_sym' }] } } },
      true,
    );
    check(
      'positive cfg(any(test, unix)) kept',
      { schemaVersion: 1, rules: { 'rule.a': { status: 'runtime-wired', calls: [{ file: 'crates/l2-server/src/lib.rs', symbol: 'unix_or_test_sym' }] } } },
      true,
    );
    check(
      'positive nested #![cfg(test)] does not exclude file',
      { schemaVersion: 1, rules: { 'rule.a': { status: 'runtime-wired', calls: [{ file: 'crates/l2-server/src/lib.rs', symbol: 'real_call_sym' }] } } },
      true,
    );
    check(
      'positive const use',
      { schemaVersion: 1, rules: { 'rule.a': { status: 'runtime-wired', calls: [{ file: 'crates/l2-server/src/lib.rs', symbol: 'MAX_LIMIT_USED', kind: 'const' }] } } },
      true,
    );
    check(
      'positive core-only with reason',
      { schemaVersion: 1, rules: { 'rule.a': { status: 'core-only', reason: 'not wired yet' } } },
      true,
    );

    // Negative controls.
    for (const [label, file, sym, kind] of [
      ['use-only single import', 'crates/l2-server/src/lib.rs', 'only_imported', undefined],
      ['use-only multiline import', 'crates/l2-server/src/lib.rs', 'multiline_b', undefined],
      ['pub use reexport only', 'crates/l2-server/src/lib.rs', 'reexported_only', undefined],
      ['long pub(in ...) use', 'crates/l2-server/src/lib.rs', 'long_pub_in_use', undefined],
      ['fn definition only', 'crates/l2-server/src/lib.rs', 'def_only_stub', undefined],
      ['field access only', 'crates/l2-server/src/lib.rs', 'field_only_sym', undefined],
      ['const declaration only', 'crates/l2-server/src/lib.rs', 'MAX_LIMIT_DECL_ONLY', 'const'],
      ['line comment only', 'crates/l2-server/src/lib.rs', 'comment_only_sym', undefined],
      ['nested block comment only', 'crates/l2-server/src/lib.rs', 'block_comment_sym', undefined],
      ['string literal only', 'crates/l2-server/src/lib.rs', 'string_literal_sym', undefined],
      ['raw string literal only', 'crates/l2-server/src/lib.rs', 'raw_literal_sym', undefined],
      ['inline cfg(test) only', 'crates/l2-server/src/lib.rs', 'test_only_sym', undefined],
      ['cfg(test) fn returning [u8; 4]', 'crates/l2-server/src/lib.rs', 'leaked_ret_arr', undefined],
      ['cfg(all(test, ...)) fn', 'crates/l2-server/src/lib.rs', 'leaked_cfg_all', undefined],
      ['external #[cfg( test )] mod file', 'crates/l2-server/src/external_tests.rs', 'external_test_sym', undefined],
      ['external #[path = "..."] cfg(test) file', 'crates/l2-server/src/custom_path_t.rs', 'custom_path_sym', undefined],
      ['external #[path = "..."] after 700-byte comment', 'crates/l2-server/src/far_comment_path_t.rs', 'far_comment_path_sym', undefined],
      ['inner #![cfg(test)] file', 'crates/l2-server/src/inner_test_file.rs', 'inner_cfg_test_sym', undefined],
      ['tests/ directory file', 'crates/l2-server/tests/it.rs', 'tests_dir_sym', undefined],
    ]) {
      const call = kind ? { file, symbol: sym, kind } : { file, symbol: sym };
      check(
        label,
        { schemaVersion: 1, rules: { 'rule.a': { status: 'runtime-wired', calls: [call] } } },
        false,
      );
    }
    check(
      'core-only missing reason',
      { schemaVersion: 1, rules: { 'rule.a': { status: 'core-only' } } },
      false,
    );
    console.log('SELFTEST OK: runtime-wiring parser and gate (6 positive, 20 negative controls)');
  } finally {
    fs.rmSync(tmpBase, { recursive: true, force: true });
  }
}

function readJson(file, label) {
  if (!fs.existsSync(file)) die(`missing ${label}: ${file}`);
  try {
    return JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch (err) {
    die(`cannot parse ${label}: ${err.message}`);
  }
}

function main() {
  const args = process.argv.slice(2);
  let mode = 'check';
  let wiringPath = DEFAULT_WIRING;
  let blockingPath = DEFAULT_BLOCKING;
  let registryPath = DEFAULT_REGISTRY;

  for (let i = 0; i < args.length; i += 1) {
    const a = args[i];
    if (a === '--check') mode = 'check';
    else if (a === '--selftest') mode = 'selftest';
    else if (a === '--summary') mode = 'summary';
    else if (a === '--wiring' && args[i + 1]) wiringPath = path.resolve(args[++i]);
    else if (a === '--blocking' && args[i + 1]) blockingPath = path.resolve(args[++i]);
    else if (a === '--registry' && args[i + 1]) registryPath = path.resolve(args[++i]);
    else if (a === '--help' || a === '-h') {
      console.log('Usage: node verification/c4/conformance/check-runtime-wiring.mjs [--check|--selftest|--summary]');
      process.exit(0);
    } else {
      die(`unknown argument: ${a}`);
    }
  }

  if (mode === 'selftest') {
    runSelftest();
    return;
  }

  const wiringDoc = readJson(wiringPath, 'runtime-wiring.json');
  const blockingDoc = readJson(blockingPath, 'blocking-rules.json');
  if (!blockingDoc || typeof blockingDoc !== 'object' || blockingDoc.schemaVersion !== 1) {
    die('blocking-rules.json schemaVersion must be 1');
  }
  if (!Array.isArray(blockingDoc.rules)) {
    die('blocking-rules.json missing rules[]');
  }
  const blockingIds = [...new Set(blockingDoc.rules)].sort();
  let registryIds = null;
  if (fs.existsSync(registryPath)) {
    const reg = readJson(registryPath, 'rule-registry.json');
    if (Array.isArray(reg.rules)) {
      registryIds = new Set(reg.rules.map((r) => r.id || r.ruleId).filter(Boolean));
    }
  }

  const res = verifyRuntimeWiring({ repoRoot: REPO_ROOT, wiringDoc, blockingIds, registryIds });
  if (mode === 'summary') {
    console.log(JSON.stringify(res));
    process.exit(res.ok ? 0 : 1);
  }
  if (!res.ok) {
    console.error(`RUNTIME WIRING: FAIL (${res.violations.length} violation(s))`);
    for (const v of res.violations) console.error('  - ' + v);
    process.exit(1);
  }
  const c = res.counts;
  console.log(
    `RUNTIME WIRING: PASS (${c.total} blocking rule(s): runtime-wired=${c.runtimeWired}, core-only=${c.coreOnly}, data-only=${c.dataOnly})`,
  );
}

const isDirect = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isDirect) main();

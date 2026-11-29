#!/usr/bin/env node
// Runs every gate in sequence and prints one summary table. Exit status 1 when a gate fails.
//
// usage: node scripts/gates.mjs [--skip NAME,...] [--only NAME,...] [--verbose]        (npm run gates -- ...)
//
//   test        npm test (the unit, regression, community-module and worker tests)
//   examples    tlaplus/Examples models recorded at 5 s or less: result and state counts as in the manifests
//   statechart  the pstack statechart corpus with everystate standing in for Java: byte-identical output
//   workers     -workers 4 against -workers 1 on the Examples models, every level searched in parallel
//   pcal        `everystate pcal` against the Java PlusCal translator (needs java and tla2tools.jar)
//   tlc         TLC's own test models against the results of Java TLC recorded in test/tlc/tlc-cache.json;
//               the models that do not pass must be exactly those of test/tlc/expected-nonpass.txt
//               (about six minutes; java is needed only for a model missing from the cache)
//
// The reference material is read from $EVERYSTATE_REFS (default refs/; scripts/fetch-refs.sh fetches it).
// The binary is target/release/everystate, or EVERYSTATE_CMD. The output of each gate is kept in a log
// file whose path is printed; --verbose also shows it while the gate runs.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { REPO, REFS, EXAMPLES, TLAPLUS, TLC_TEST_MODELS, STATECHART_SCRIPTS, TLA2TOOLS_JAR, EVERYSTATE_BIN } from './refs.mjs';

const args = process.argv.slice(2);
const list = n => { const i = args.indexOf(n); return i >= 0 ? (args[i + 1] ?? '').split(',').filter(Boolean) : []; };
const skip = list('--skip'), only = list('--only'), verbose = args.includes('--verbose');
const bin = process.env.EVERYSTATE_CMD ?? EVERYSTATE_BIN;
const node = process.execPath, gate = f => path.join(REPO, 'scripts/gates', f);
const TLC_CACHE = path.join(REPO, 'test/tlc/tlc-cache.json'), TLC_EXPECTED = path.join(REPO, 'test/tlc/expected-nonpass.txt');
const last = (out, re) => { const m = [...out.matchAll(re)]; return m.length ? m.at(-1) : null; };

// test/tlc/expected-nonpass.txt: one model per line, "VERDICT path/to/Model.cfg". "A|B" allows either
// verdict (PASS among them for a model that sits on the time limit).
function tlcVerdict(out) {
  const expected = new Map(), got = new Map();
  for (const l of fs.readFileSync(TLC_EXPECTED, 'utf8').split('\n')) {
    const m = /^([A-Z|]+)\s+(\S+)$/.exec(l.trim());
    if (m) expected.set(m[2], m[1].split('|'));
  }
  for (const m of out.matchAll(/^(KIND|COUNT|NAME|TRACE|TIMEOUT)\s+(\S+)$/gm)) got.set(m[2], m[1]);
  const t = last(out, /^(\{.*\}) of (\d+)$/gm);
  if (!t) return { ok: false, result: 'no tally line' };
  const tally = JSON.parse(t[1]), problems = [];
  for (const [k, v] of got) if (!expected.get(k)?.includes(v)) problems.push(`${k}: ${v}, expected ${expected.get(k)?.join('|') ?? 'PASS'}`);
  for (const [k, v] of expected) if (!got.has(k) && !v.includes('PASS')) problems.push(`${k}: PASS, expected ${v.join('|')}`);
  return { ok: problems.length === 0, result: `${tally.PASS ?? 0} pass of ${t[2]}, ${got.size} not passing${tally.SKIP ? `, ${tally.SKIP} skipped (TLC times out)` : ''}`, problems };
}

// name, what it needs under EVERYSTATE_REFS, the command, and how to read its output
const GATES = [
  { name: 'test', needs: [], cmd: ['npm', ['test'], REPO], expect: 'no failing test',
    read: (out, code) => { const p = last(out, /^# pass (\d+)$/gm), f = last(out, /^# fail (\d+)$/gm); return { ok: code === 0, result: p ? `${p[1]} pass, ${f?.[1] ?? '?'} fail; exit ${code}` : `exit ${code}` }; } },
  { name: 'examples', needs: [EXAMPLES], cmd: [node, [gate('conformance.mjs'), EXAMPLES, '--max-runtime', '5', '--timeout', '120'], EXAMPLES], expect: '122 of 122',
    read: out => { const t = last(out, /^(\{.*\}) of (\d+)$/gm); if (!t) return { ok: false, result: 'no tally line' }; const n = JSON.parse(t[1]).PASS ?? 0; return { ok: n === 122 && t[2] === '122', result: `${n} of ${t[2]}` }; } },
  { name: 'statechart', needs: [STATECHART_SCRIPTS], cmd: [node, [gate('statechart-corpus.mjs'), STATECHART_SCRIPTS], REPO], expect: '33 of 33',
    read: out => { const t = last(out, /^\{"pass":(\d+),"fail":(\d+)\}$/gm); return t ? { ok: t[1] === '33' && t[2] === '0', result: `${t[1]} of ${+t[1] + +t[2]}` } : { ok: false, result: 'no tally line' }; } },
  { name: 'workers', needs: [EXAMPLES], cmd: [node, [gate('workers-check.mjs'), EXAMPLES, '--workers', '4', '--eager', '--chunk', '1'], EXAMPLES], expect: 'SAME 122 of 122',
    read: out => { const t = last(out, /^workers .*: (\{.*\}) of (\d+)$/gm); if (!t) return { ok: false, result: 'no tally line' }; const n = JSON.parse(t[1]).SAME ?? 0; return { ok: n === 122 && t[2] === '122', result: `SAME ${n} of ${t[2]}` }; } },
  { name: 'pcal', needs: [TLAPLUS, EXAMPLES, TLA2TOOLS_JAR], cmd: [node, [gate('pcal-corpus.mjs')], REPO], expect: '276 of 276',
    read: out => { const t = last(out, /^PASS (\d+) of (\d+)$/gm); return t ? { ok: t[1] === '276' && t[2] === '276', result: `${t[1]} of ${t[2]}` } : { ok: false, result: 'no tally line' }; } },
  // one job: the memory-hungry models must not run side by side (diff-tlc.mjs caps each everystate process)
  { name: 'tlc', needs: [TLC_TEST_MODELS], cmd: [node, [gate('diff-tlc.mjs'), TLC_TEST_MODELS, '--cache', TLC_CACHE, '--jobs', '1'], REPO], expect: 'non-pass list as in test/tlc/expected-nonpass.txt',
    read: tlcVerdict },
];

const unknown = [...skip, ...only].filter(n => !GATES.some(g => g.name === n));
if (unknown.length) { console.error(`unknown gate: ${unknown.join(', ')} (gates: ${GATES.map(g => g.name).join(', ')})`); process.exit(2); }
if (!fs.existsSync(bin)) { console.error(`${bin} does not exist: run cargo build --release (or set EVERYSTATE_CMD)`); process.exit(2); }
const env = { ...process.env, EVERYSTATE_REFS: REFS, EVERYSTATE_CMD: bin, EVERYSTATE_JAVA_CMD: process.env.EVERYSTATE_JAVA_CMD ?? `${bin} java` };
const logDir = fs.mkdtempSync(path.join(os.tmpdir(), 'everystate-gates-'));

function run([cmd, argv, cwd], log) {
  return new Promise(res => {
    const p = spawn(cmd, argv, { cwd, env, stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '';
    const sink = fs.createWriteStream(log);
    p.stdout.on('data', d => { out += d; sink.write(d); if (verbose) process.stderr.write(d); });
    p.stderr.on('data', d => { sink.write(d); if (verbose) process.stderr.write(d); });
    p.on('error', e => { sink.end(); res({ out, code: -1, error: e.message }); });
    p.on('close', code => { sink.end(); res({ out, code }); });
  });
}

const rows = [];
for (const g of GATES) {
  if (skip.includes(g.name) || (only.length && !only.includes(g.name))) { rows.push([g.name, 'skipped', '', g.expect, '']); continue; }
  const missing = g.needs.filter(p => !fs.existsSync(p));
  if (missing.length) { rows.push([g.name, 'FAIL', `missing ${missing.join(', ')} (scripts/fetch-refs.sh)`, g.expect, '']); continue; }
  const log = path.join(logDir, g.name + '.log'), t0 = Date.now();
  process.stderr.write(`${g.name} ... `);
  const r = await run(g.cmd, log);
  const v = r.error ? { ok: false, result: r.error } : g.read(r.out, r.code);
  const secs = ((Date.now() - t0) / 1000).toFixed(0) + ' s';
  process.stderr.write(`${v.ok ? 'ok' : 'FAIL'} (${v.result}; ${secs}; ${log})\n`);
  for (const p of v.problems ?? []) process.stderr.write(`  ${p}\n`);
  rows.push([g.name, v.ok ? 'ok' : 'FAIL', v.result, g.expect, secs]);
}

const head = ['gate', 'status', 'result', 'expected', 'time'];
const width = head.map((h, i) => Math.max(h.length, ...rows.map(r => r[i].length)));
const line = r => '| ' + r.map((c, i) => c.padEnd(width[i])).join(' | ') + ' |';
console.log(`\neverystate gates: ${bin}, reference material in ${REFS}\n`);
console.log([line(head), '|' + width.map(w => '-'.repeat(w + 2)).join('|') + '|', ...rows.map(line)].join('\n'));
const failed = rows.filter(r => r[1] === 'FAIL').map(r => r[0]);
console.log(failed.length ? `\nFAILED: ${failed.join(', ')}` : `\nall gates that ran passed${rows.some(r => r[1] === 'skipped') ? ` (skipped: ${rows.filter(r => r[1] === 'skipped').map(r => r[0]).join(', ')})` : ''}`);
process.exit(failed.length ? 1 : 0);

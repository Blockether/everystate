// Periodic liveness checking (TLC's -lncheck, issue 32). By default the temporal properties are checked
// on the partial state graph during the search (the first time when 65536 states have been expanded, then
// at every fourfold growth) and on the complete graph at the end; `-lncheck final` checks at the end only.
//
// The exit statuses and the state counts of the complete runs are the ones Java TLC 2026.11.06 gives
// (`java -cp tla2tools.jar tlc2.TLC -workers 1 [-lncheck final] LnShallow.tla`). TLC's own periodic check
// runs by the clock (3 s after the start, then every minute), so the counts of a run that it stops early
// differ from run to run; what is compared there is the verdict.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const here = import.meta.dirname;
const bin = path.resolve(here, '../target/release/everystate');
const [K, M] = [5, 9]; // 2 * 10^5 states
const cfg = (prop: string, k = K, m = M) => `CONSTANTS K = ${k}\nM = ${m}\nSPECIFICATION Spec\nPROPERTY ${prop}\n`;
function run(spec: string, cfgText: string, args: string[] = [], env: Record<string, string> = {}) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'everystate-lncheck-'));
  fs.copyFileSync(path.join(here, 'liveness', spec + '.tla'), path.join(dir, spec + '.tla'));
  fs.writeFileSync(path.join(dir, spec + '.cfg'), cfgText);
  const r = spawnSync(bin, [...args, spec + '.tla'], { cwd: dir, encoding: 'utf8', env: { ...process.env, ...env }, maxBuffer: 1 << 28 });
  fs.rmSync(dir, { recursive: true, force: true });
  return r;
}
const counts = (out: string) => {
  const g = /^(\d+) states generated, (\d+) distinct states found, (\d+) states left on queue\.$/m.exec(out);
  return g ? { generated: +g[1], distinct: +g[2], queue: +g[3] } : null;
};
const checks = (out: string) => [...out.matchAll(/^Checking temporal properties for the (current|complete) state space with (\d+) total distinct states/gm)].map(m => `${m[1]} ${m[2]}`);
const scrub = (s: string) => s.replace(/^Parsing file .*$/gm, 'Parsing file F').replace(/\d{4}-\d\d-\d\d \d\d:\d\d:\d\d/g, 'T').replace(/Finished in [^\n]*/g, 'Finished in D').replace(/with \d+ workers? on \d+ cores/g, 'with N workers');
// several worker threads from the first level on, one state per unit of work
const PAR = { EVERYSTATE_PAR_MIN: '1', EVERYSTATE_PAR_CHUNK: '1' };

// TLC, -lncheck final: exit 13, "1100001 states generated, 200000 distinct states found, 0 states left on queue."
const FULL = { generated: 1100001, distinct: 200000, queue: 0 };

/** The counterexample of LnShallow's `Stable == <>[](x = 1)` must be a behaviour of Spec that violates it. */
function assertLasso(r: { status: string; trace: { state: { x: string; c: string } }[]; loopTo: number }, k: number, m: number) {
  assert.equal(r.status, 'liveness');
  const st = r.trace.map(t => ({ x: +t.state.x, c: (JSON.parse(t.state.c.replace('<<', '[').replace('>>', ']')) as number[]) }));
  assert.deepEqual(st[0], { x: 0, c: Array(k).fill(0) }, 'starts in the initial state');
  const step = (a: typeof st[0], b: typeof st[0]) => {
    const d = b.c.map((v, i) => v - a.c[i]);
    const flip = b.x === 1 - a.x && d.every(v => v === 0);
    const inc = b.x === a.x && d.filter(v => v !== 0).length === 1 && d.reduce((p, v) => p + v, 0) === 1 && b.c.every(v => v <= m);
    assert.ok(flip || inc, `not a step of Next: ${JSON.stringify(a)} -> ${JSON.stringify(b)}`);
  };
  for (let i = 1; i < st.length; i++) step(st[i - 1], st[i]);
  assert.ok(r.loopTo >= 0 && r.loopTo < st.length - 1, 'the behaviour ends in a cycle of Next steps (WF_vars(Next) rules out stuttering)');
  step(st[st.length - 1], st[r.loopTo]);
  assert.ok(st.slice(r.loopTo).some(s => s.x !== 1), 'x = 1 does not hold for ever on the cycle');
}

test('a shallow liveness violation in a large state space stops the search early', () => {
  const r = run('LnShallow', cfg('Stable'));
  assert.equal(r.status, 13, r.stdout.slice(-2000));
  assert.deepEqual(checks(r.stdout), ['current 65536']);
  assert.match(r.stdout, /Error: Temporal properties were violated\./);
  assert.match(r.stdout, /^Back to state \d+: <Flip line/m);
  assert.match(r.stdout, /^Finished checking temporal properties in /m);
  const c = counts(r.stdout)!;
  assert.ok(c.distinct < FULL.distinct / 2 && c.queue > 0 && c.distinct - c.queue === 65536, JSON.stringify(c));
  // the same run again, and with several workers: the same output, line for line
  assert.equal(scrub(run('LnShallow', cfg('Stable')).stdout), scrub(r.stdout));
  for (const w of ['2', '4']) {
    const p = run('LnShallow', cfg('Stable'), ['-workers', w], PAR);
    assert.equal(p.status, 13);
    assert.equal(scrub(p.stdout), scrub(r.stdout), `-workers ${w}`);
  }
});

test('-lncheck final finds it on the complete graph, with the counts of TLC', () => {
  for (const args of [['-lncheck', 'final'], ['-lncheck', 'FINAL'], ['-lncheck', 'seqfinal'], ['-lncheck', 'final', '-workers', '3']]) {
    const r = run('LnShallow', cfg('Stable'), args, PAR);
    assert.equal(r.status, 13, args.join(' '));
    assert.deepEqual(checks(r.stdout), ['complete 200000'], args.join(' '));
    assert.deepEqual(counts(r.stdout), FULL, args.join(' '));
  }
});

test('the counterexample of a periodic check is a behaviour of the specification (-json)', () => {
  const early = run('LnShallow', cfg('Stable'), ['-json']);
  assert.equal(early.status, 13);
  const r = JSON.parse(early.stdout.trim().split('\n').pop()!);
  assertLasso(r, K, M);
  assert.equal(r.distinct - r.queue, 65536);
  const par = run('LnShallow', cfg('Stable'), ['-json', '-workers', '4'], PAR);
  assert.equal(par.stdout, early.stdout);
  const full = JSON.parse(run('LnShallow', cfg('Stable'), ['-json', '-lncheck', 'final']).stdout.trim().split('\n').pop()!);
  assertLasso(full, K, M);
  assert.deepEqual({ generated: full.generated, distinct: full.distinct, queue: full.queue }, FULL);
});

test('a model that satisfies its properties: same verdict and counts in both modes', () => {
  // TLC, with and without -lncheck final: exit 0, 1100001 states generated, 200000 distinct states found
  for (const prop of ['Flips', 'Toggle']) {
    const periodic = run('LnShallow', cfg(prop));
    const final = run('LnShallow', cfg(prop), ['-lncheck', 'final']);
    const par = run('LnShallow', cfg(prop), ['-workers', '4'], PAR);
    for (const r of [periodic, final, par]) {
      assert.equal(r.status, 0, prop);
      assert.match(r.stdout, /Model checking completed. No error has been found./);
      assert.deepEqual(counts(r.stdout), FULL, prop);
    }
    assert.deepEqual(checks(periodic.stdout), ['current 65536', 'complete 200000']);
    assert.deepEqual(checks(final.stdout), ['complete 200000']);
    assert.equal(scrub(par.stdout), scrub(periodic.stdout));
    // apart from the lines of the periodic check, the output is that of -lncheck final
    const lines = scrub(periodic.stdout).split('\n');
    const at = lines.findIndex(l => l.startsWith('Checking temporal properties for the current'));
    assert.match(lines[at + 1], /^Finished checking temporal properties in /);
    lines.splice(at, 2);
    assert.equal(lines.join('\n'), scrub(final.stdout));
  }
});

test('-lncheck: off checks nothing, any other word is the default, a missing value is an error (as TLC)', () => {
  const small = cfg('Stable', 2, 2); // TLC: 43 states generated, 18 distinct states found
  const off = run('LnShallow', small, ['-lncheck', 'off']);
  assert.equal(off.status, 0);
  assert.match(off.stdout, /Model checking completed. No error has been found./);
  assert.deepEqual(checks(off.stdout), []);
  assert.deepEqual(counts(off.stdout), { generated: 43, distinct: 18, queue: 0 });
  for (const v of ['default', 'bogus', 'seq']) {
    const r = run('LnShallow', small, ['-lncheck', v]);
    assert.equal(r.status, 13, v);
    assert.deepEqual(checks(r.stdout), ['complete 18'], v);
    assert.deepEqual(counts(r.stdout), { generated: 43, distinct: 18, queue: 0 }, v);
  }
  // the word is not taken for the specification, and the specification not for the word
  const none = spawnSync(bin, ['LnShallow.tla', '-lncheck'], { encoding: 'utf8' });
  assert.equal(none.status, 1);
  assert.equal(none.stdout, 'Error: Error: expect a strategy such as final for -lncheck option.\n');
});

// With the first check after one expanded state there is a check at 1, 4, 16, ... states: the verdicts
// of test/liveness.test.ts (TLC's) must not change, and a passing model keeps its counts.
const HAND: [string, number][] = [['P1', 0], ['P2', 0], ['P3', 13], ['P4', 13], ['P5', 0], ['P6', 13], ['P7', 0]];
for (const [prop, status] of HAND) {
  test(`HandFair ${prop} with periodic checks from the first state on`, () => {
    const text = `SPECIFICATION Spec\nCONSTANT K = 2\nPROPERTY ${prop}\nCHECK_DEADLOCK FALSE\n`;
    const r = run('HandFair', text, [], { EVERYSTATE_LNCHECK_FIRST: '1' });
    assert.equal(r.status, status, r.stdout);
    assert.ok(checks(r.stdout).includes('current 1'), r.stdout);
    if (status === 0) assert.deepEqual(counts(r.stdout), { generated: 15, distinct: 6, queue: 0 });
    const par = run('HandFair', text, ['-workers', '3'], { EVERYSTATE_LNCHECK_FIRST: '1', ...PAR });
    assert.equal(scrub(par.stdout), scrub(r.stdout));
    assert.equal(run('HandFair', text, ['-lncheck', 'final'], { EVERYSTATE_LNCHECK_FIRST: '1' }).status, status);
  });
}

test('-tool frames the periodic check like the final one', () => {
  const r = run('LnShallow', cfg('Flips', 3, 3), ['-tool'], { EVERYSTATE_LNCHECK_FIRST: '16' });
  assert.equal(r.status, 0);
  const msgs = [...r.stdout.matchAll(/@!@!@STARTMSG 2192:0 @!@!@\n(Checking temporal properties for the (\w+) state space with (\d+) total)/g)].map(m => `${m[2]} ${m[3]}`);
  assert.deepEqual(msgs, ['current 16', 'current 64', 'complete 128']);
  assert.equal((r.stdout.match(/@!@!@STARTMSG 2267:0 @!@!@\nFinished checking temporal properties in /g) ?? []).length, 3);
});

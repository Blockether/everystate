#!/usr/bin/env node
// Is a liveness counterexample of everystate really one? Java TLC decides. everystate is run on the model
// with -json; the lasso it reports (a finite prefix, then a cycle or stuttering) is written out as a
// specification that has this one behaviour, and TLC checks on it that
//   A. the model's SPECIFICATION holds as a property (initial state, every step, the fairness conditions),
//   B. the model's PROPERTIES do not all hold (TLC reports a violated temporal property).
// usage: node scripts/gates/lasso-check.mjs SPEC.tla CFG [everystate flags ...]      (needs java, tla2tools.jar)
// Prints one line: VALID, INVALID (with what failed), NOLASSO (the run did not end in a liveness
// violation; its status and counts are printed) or UNSUPPORTED. Exit status 0, 1, 2, 2.
// Not handled: SYMMETRY and VIEW (the reported states stand for classes), ALIAS (the reported states are
// not the variables), and what makes a behaviour depend on the run it is part of (TLCGet("level"), random
// choices, Java module overrides): there INVALID says nothing.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { TLA2TOOLS_JAR, TLA_LIBRARY, EVERYSTATE_BIN } from '../refs.mjs';

const [specArg, cfgArg, ...flags] = process.argv.slice(2);
if (!specArg || !cfgArg) { console.error('usage: lasso-check.mjs SPEC.tla CFG [everystate flags ...]'); process.exit(2); }
const spec = path.resolve(specArg), cfgFile = path.resolve(cfgArg), dir = path.dirname(spec), root = path.basename(spec, '.tla');
const bin = process.env.EVERYSTATE_CMD ?? EVERYSTATE_BIN;
const es = spawnSync(bin, [...flags, '-json', '-config', cfgFile, spec], { cwd: dir, encoding: 'utf8', maxBuffer: 1 << 30 });
let r;
try { r = JSON.parse(es.stdout.trim().split('\n').pop()); } catch { console.log(`NOLASSO no JSON result (exit ${es.status})`); process.exit(2); }
const summary = `generated ${r.generated}, distinct ${r.distinct}, queue ${r.queue}, trace of ${r.trace?.length ?? 0} states, ${r.loopTo >= 0 ? `back to state ${r.loopTo + 1}` : 'stuttering'}`;
if (r.status !== 'liveness') { console.log(`NOLASSO status ${r.status}, generated ${r.generated}, distinct ${r.distinct}, queue ${r.queue}`); process.exit(2); }

// the configuration: sections start with a keyword; the CONSTANT sections are kept as they are
const KEYS = ['CONSTANTS', 'CONSTANT', 'SPECIFICATION', 'INIT', 'NEXT', 'INVARIANTS', 'INVARIANT', 'PROPERTIES', 'PROPERTY', 'CONSTRAINTS', 'CONSTRAINT',
  'ACTION_CONSTRAINTS', 'ACTION_CONSTRAINT', 'SYMMETRY', 'VIEW', 'CHECK_DEADLOCK', 'POSTCONDITION', 'ALIAS', '_PERIODIC'];
const cfg = fs.readFileSync(cfgFile, 'utf8').replace(/\(\*[\s\S]*?\*\)/g, '').replace(/\\\*.*$/gm, '');
const sections = [];
for (const m of cfg.matchAll(new RegExp(`(^|\\s)(${KEYS.join('|')})(?=\\s|$)`, 'g'))) sections.push({ key: m[2] === 'ALIAS' ? m[2] : m[2].replace(/S$/, '').replace('PROPERTIE', 'PROPERTY'), at: m.index + m[1].length, body: m.index + m[0].length });
sections.forEach((s, i) => { s.text = cfg.slice(s.body, sections[i + 1]?.at ?? cfg.length); });
const unsupported = ['SYMMETRY', 'VIEW', 'ALIAS'].filter(k => sections.some(s => s.key === k));
if (unsupported.length) { console.log(`UNSUPPORTED the configuration has ${unsupported.join(', ')}; ${summary}`); process.exit(2); }
const words = k => sections.filter(s => s.key === k).flatMap(s => s.text.split(/\s+/).filter(Boolean));
const constants = sections.filter(s => s.key === 'CONSTANT').map(s => s.text.trim()).join('\n');
const props = words('PROPERTY');
const vars = Object.keys(r.trace[0].state);
let orig = words('SPECIFICATION')[0];
let extra = '';
if (!orig) {
  orig = 'LassoOrig';
  extra = `LassoOrig == ${words('INIT')[0]} /\\ [][${words('NEXT')[0]}]_<<${vars.join(', ')}>>\n`;
}
// model values that occur only as values (in a set, or on the right of `=`) are not names in the module:
// they are declared as constants of the same name, which TLC takes for the same model value
const lhs = new Set([...constants.matchAll(/([A-Za-z_]\w*)\s*(=|<-)/g)].map(m => m[1]));
const mvs = [...new Set([...constants.matchAll(/(?:=|\{|,)\s*([A-Za-z_]\w*)(?=\s*(?:,|\}|$|\n))/g)].map(m => m[1]))]
  .filter(v => !lhs.has(v) && !['TRUE', 'FALSE'].includes(v));

const n = r.trace.length, back = r.loopTo >= 0 ? r.loopTo + 1 : n;
const rec = t => '[' + vars.map(v => `${v} |-> ${t.state[v]}`).join(', ') + ']';
const mod = `---- MODULE LassoCheck ----
EXTENDS ${root}, TLC
${mvs.length ? 'CONSTANTS ' + mvs.join(', ') + '\n' : ''}VARIABLE lasso_i
LassoStates == <<\n  ${r.trace.map(rec).join(',\n  ')}\n>>
LassoSucc == <<${[...Array(n).keys()].map(i => i + 1 < n ? i + 2 : back).join(', ')}>>
lasso_vars == <<lasso_i, ${vars.join(', ')}>>
LassoInit == lasso_i = 1 /\\ ${vars.map(v => `${v} = LassoStates[1].${v}`).join(' /\\ ')}
LassoNext == lasso_i' = LassoSucc[lasso_i] /\\ ${vars.map(v => `${v}' = LassoStates[lasso_i'].${v}`).join(' /\\ ')}
LassoSpec == LassoInit /\\ [][LassoNext]_lasso_vars /\\ WF_lasso_vars(LassoNext)
${extra}====
`;
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'everystate-lasso-'));
fs.writeFileSync(path.join(tmp, 'LassoCheck.tla'), mod);
const tlc = (name, properties) => {
  fs.writeFileSync(path.join(tmp, name + '.cfg'), `${constants ? 'CONSTANTS\n' + constants + '\n' : ''}${mvs.map(v => `${v} = ${v}\n`).join('')}SPECIFICATION LassoSpec\nPROPERTIES ${properties.join(' ')}\nCHECK_DEADLOCK FALSE\n`);
  const p = spawnSync('java', ['-XX:+UseParallelGC', `-DTLA-Library=${dir}:${TLA_LIBRARY}`, '-cp', TLA2TOOLS_JAR, 'tlc2.TLC', '-workers', '1', '-lncheck', 'final', '-metadir', path.join(tmp, 'meta-' + name), '-config', name + '.cfg', 'LassoCheck.tla'],
    { cwd: tmp, encoding: 'utf8', env: { ...process.env, JAVA_TOOL_OPTIONS: '' }, maxBuffer: 1 << 28 });
  return { code: p.status, out: p.stdout + p.stderr };
};
const a = tlc('A', [orig]), b = props.length ? tlc('B', props) : { code: -1, out: 'no PROPERTY in the configuration' };
const okA = a.code === 0 && /No error has been found/.test(a.out);
const okB = b.code === 13 && /Temporal propert(y|ies) .* violated|is violated/.test(b.out);
if (okA && okB) {
  fs.rmSync(tmp, { recursive: true, force: true });
  console.log(`VALID ${summary}`);
  process.exit(0);
}
const why = o => o.split('\n').filter(l => /^Error|violated|is false/.test(l)).slice(0, 3).join(' | ').slice(0, 300);
console.log(`INVALID ${summary}; ${okA ? '' : `A (the lasso satisfies ${orig}): TLC exit ${a.code}: ${why(a.out)} `}${okB ? '' : `B (the lasso violates ${props.join(', ')}): TLC exit ${b.code}: ${why(b.out)}`} (kept: ${tmp})`);
process.exit(1);

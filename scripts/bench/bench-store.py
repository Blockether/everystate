#!/usr/bin/env python3
"""The state stores of branch exp/state-store against each other (bench/store.md).

  python3 scripts/bench/bench-store.py --out bench/store.jsonl [--runs 3] [--part stores|iface|chunk|save]
                                       [--only NAME] [--base BINARY] [--plain BINARY]

Every run is one process: wall and CPU seconds and the peak resident set (ru_maxrss of the child, the
figure /usr/bin/time -v prints) come from wait4; the store reports its bytes on disk itself
(EVERYSTATE_STORE_STATS). Runs are appended to --out and not repeated. Before every timed run the script
waits until no other cargo, rustc, everystate, java or `node scripts` process is running.

Parts: stores  mem, bin, json and sqlite on every model, in turn within each round
       live    the same on two models with temporal properties (liveness reads states in any order)
       iface   the branch in memory against --base (a build of origin/main) and --plain (the branch
               built without the sqlite feature), CPU seconds, 5 rounds
       (iface, save and live leave the largest model out)
       chunk   the binary store with chunks of 1 to 64 MB, with and without copying shared variables
       save    EVERYSTATE_STORE_SAVE: write a finished in-memory run in each format and read it back
"""
import json, os, re, subprocess, sys, time

here = os.path.abspath(os.path.join(os.path.dirname(__file__), '../..'))
args = sys.argv[1:]
def opt(n, d=None):
    return args[args.index(n) + 1] if n in args else d
REFS = os.environ.get('EVERYSTATE_REFS', os.path.join(here, 'refs'))
EX, TT, BIG = os.path.join(REFS, 'Examples/specifications'), os.path.join(REFS, 'tla-ts/packages/tla-ts/benchmarks'), os.path.join(here, 'target/store-models')
BIN = os.path.join(here, 'target/release/everystate')            # built with --features sqlite
BASE, PLAIN = opt('--base', os.path.join(here, 'target/everystate-base')), opt('--plain', os.path.join(here, 'target/plain/release/everystate'))
OUT, RUNS, PART, ONLY = opt('--out', os.path.join(here, 'bench/store.jsonl')), int(opt('--runs', 3)), opt('--part', 'stores'), opt('--only', '')
DIR = os.path.join(here, 'target/store')
MODELS = [  # name, directory, cfg, spec
    ('Commit', TT + '/commit', 'Commit.cfg', 'Commit.tla'), ('Philosophers', TT + '/philosophers', 'Philosophers.cfg', 'Philosophers.tla'),
    ('MCBakery', EX + '/Bakery-Boulangerie', 'MCBakery.cfg', 'MCBakery.tla'), ('MCLamportMutex', EX + '/lamport_mutex', 'MCLamportMutex.cfg', 'MCLamportMutex.tla'),
    ('MCbtree', EX + '/btree', 'MCbtree.cfg', 'MCbtree.tla'),
    # larger configurations of the first two, written below
    ('Commit8', BIG, 'Commit8.cfg', 'Commit.tla'), ('Philosophers7', BIG, 'Philosophers7.cfg', 'Philosophers.tla'),
]
BIGGEST = 'Philosophers7'
LIVE = [('EWD998PCal', EX + '/ewd998', 'EWD998PCal.cfg', 'EWD998PCal.tla'), ('CoffeeCan1000Beans', EX + '/CoffeeCan', 'CoffeeCan1000Beans.cfg', 'CoffeeCan.tla')]
os.makedirs(BIG, exist_ok=True)
for d, f in (('commit', 'Commit.tla'), ('philosophers', 'Philosophers.tla')):
    open(os.path.join(BIG, f), 'w').write(open(os.path.join(TT, d, f)).read())
open(BIG + '/Commit8.cfg', 'w').write('SPECIFICATION Spec\nCONSTANT Participants = {p1, p2, p3, p4, p5, p6, p7, p8}\nINVARIANTS TypeOK Consistent\nCHECK_DEADLOCK FALSE\n')
open(BIG + '/Philosophers7.cfg', 'w').write('SPECIFICATION Spec\nCONSTANT Count = 7\nINVARIANTS TypeOK NoSharedFork\nCHECK_DEADLOCK FALSE\n')

def quiet():
    """No process of another job that would disturb a timed run."""
    me = {os.getpid(), os.getppid()}
    while True:
        p = subprocess.run(['pgrep', '-fa', 'cargo|rustc|everystate|java|node scripts'], capture_output=True, text=True).stdout
        others = [l for l in p.splitlines() if int(l.split()[0]) not in me and 'pgrep' not in l and 'bench-store.py' not in l and 'shell-snapshots' not in l]
        if not others:
            return
        sys.stderr.write('waiting, the machine is busy: %s\n' % others[0][:100])
        time.sleep(20)

done = {}
if os.path.exists(OUT):
    for l in open(OUT):
        if l.strip():
            r = json.loads(l); done[r['key']] = r

def run(part, model, variant, i, binary, env):
    key = '|'.join([part, model[0], variant, str(i)])
    if key in done:
        return done[key]
    quiet()
    subprocess.run(['rm', '-rf', DIR]); os.makedirs(DIR)
    e = dict(os.environ, EVERYSTATE_STORE_DIR=DIR, EVERYSTATE_STORE_STATS='1', **env)
    t = time.time()
    with open(DIR + '.out', 'w+') as fo, open(DIR + '.err', 'w+') as fe:
        p = subprocess.Popen([binary, '-workers', '1', '-config', model[2], model[3]], cwd=model[1], env=e, stdout=fo, stderr=fe)
        _, status, ru = os.wait4(p.pid, 0)
        wall = time.time() - t
        p.returncode = status = os.waitstatus_to_exitcode(status)
        fo.seek(0); fe.seek(0)
        out, err = fo.read(), fe.read()
    subprocess.run(['rm', '-rf', DIR, DIR + '.out', DIR + '.err'])
    num = lambda rx, s: (lambda m: int(m[-1]) if m else None)(re.findall(rx, s))
    rec = {'key': key, 'load': os.getloadavg()[0], 'part': part, 'model': model[0], 'variant': variant, 'run': i, 'wall': round(wall, 3), 'rc': status,
           'distinct': num(r'(\d+) distinct states found', out), 'generated': num(r'(\d+) states generated', out)}
    rec.update(cpu=round(ru.ru_utime + ru.ru_stime, 3), rss=round(ru.ru_maxrss / 1024, 1))
    m = re.search(r'store: (.*)', err)
    if m:
        rec['store'] = dict(kv.split('=') for kv in m.group(1).split())
    rec['reads'] = num(r'store at exit: chunks_read=(\d+)', err)
    rec['save'] = [dict(kv.split('=') for kv in l.split()) for l in re.findall(r'save: (.*)', err)]
    open(OUT, 'a').write(json.dumps(rec) + '\n')
    sys.stderr.write('%s %s %s #%d: %.2fs cpu %.2fs %.0f MB distinct=%s %s\n' % (part, model[0], variant, i, wall, rec['cpu'], rec['rss'], rec['distinct'], m.group(1) if m else ''))
    done[key] = rec
    return rec

med = lambda xs: sorted(xs)[len(xs) // 2]
models = [m for m in (LIVE if PART == 'live' else MODELS) if (not ONLY or ONLY == m[0]) and (PART in ('stores', 'chunk') or m[0] != BIGGEST)]
store = lambda k, **kw: dict(EVERYSTATE_STORE=k, **kw)

def rounds(part, variants, runs, models=models):
    for i in range(runs):
        for m in models:
            for name, binary, env in variants:
                run(part, m, name, i, binary, env)
    return {(m[0], v[0]): [done['|'.join([part, m[0], v[0], str(i)])] for i in range(runs)] for m in models for v in variants}

if PART in ('stores', 'live'):
    V = [('mem', BIN, store('mem')), ('bin', BIN, store('bin')), ('json', BIN, store('json')), ('sqlite', BIN, store('sqlite'))]
    if PART == 'live':  # many chunks, so that reading out of order has to fetch them
        V += [('bin, %g MB chunks' % mb, BIN, store('bin', EVERYSTATE_STORE_CHUNK_MB=str(mb))) for mb in (1, 0.1)]
    r = rounds(PART + '2', V, RUNS)
    print('| model | distinct | store | wall s | states/s | slowdown | peak RSS MB | RSS saved | disk MB | bytes/state | chunks read back | counts agree |\n|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---|')
    for m in models:
        base = r[(m[0], 'mem')]
        for v in V:
            x = r[(m[0], v[0])]
            w, rss, d = med([a['wall'] for a in x]), max(a['rss'] for a in x), x[0]['distinct']
            bw, brss = med([a['wall'] for a in base]), max(a['rss'] for a in base)
            disk = int(x[0].get('store', {}).get('disk_bytes', 0))
            same = all((a['distinct'], a['generated'], a['rc']) == (base[0]['distinct'], base[0]['generated'], base[0]['rc']) for a in x)
            print('| %s | %d | %s | %.2f | %d | %s | %.0f | %s | %s | %s | %s | %s |' % (m[0], d, v[0], w, d / w, '%.2fx' % (w / bw) if v[0] != 'mem' else '', rss,
                  '%.0f%%' % (100 * (1 - rss / brss)) if v[0] != 'mem' else '', '%.1f' % (disk / 1e6) if disk else '', '%.0f' % (disk / d) if disk else '', x[0]['reads'] if disk else '', 'yes' if same else 'NO'))
elif PART == 'iface':
    V = [('origin/main', BASE, {}), ('branch, memory', PLAIN, {}), ('branch, memory, sqlite feature built in', BIN, {})]
    r = rounds('iface', V, max(RUNS, 5))
    print('| model | ' + ' | '.join(v[0] + ' cpu s' for v in V) + ' | branch / main | RSS MB main / branch |\n|---|' + '---:|' * (len(V) + 2))
    tot = [0, 0, 0]
    for m in models:
        c = [med([a['cpu'] for a in r[(m[0], v[0])]]) for v in V]
        tot = [a + b for a, b in zip(tot, c)]
        print('| %s | %s | %.3f | %.0f / %.0f |' % (m[0], ' | '.join('%.2f' % x for x in c), c[1] / c[0], max(a['rss'] for a in r[(m[0], V[0][0])]), max(a['rss'] for a in r[(m[0], V[1][0])])))
    print('| **total** | %s | %.3f | |' % (' | '.join('%.2f' % x for x in tot), tot[1] / tot[0]))
elif PART == 'chunk':
    big = [m for m in MODELS if m[0] == (ONLY or BIGGEST)]
    V = [('bin %g MB' % mb, BIN, store('bin', EVERYSTATE_STORE_CHUNK_MB=str(mb))) for mb in (1, 4, 8, 16, 32, 64)]
    V += [('bin 16 MB, no copying from the parent', BIN, store('bin', EVERYSTATE_STORE_CHUNK_MB='16', EVERYSTATE_STORE_DELTA='0'))]
    V += [('sqlite, %g MB per transaction' % mb, BIN, store('sqlite', EVERYSTATE_STORE_CHUNK_MB=str(mb))) for mb in (4,)]
    r = rounds('chunk2', V, RUNS, big)
    print('| %s | wall s | cpu s | peak RSS MB | chunks | chunks read back | s in file I/O | disk MB |\n|---|---:|---:|---:|---:|---:|---:|---:|' % big[0][0])
    for v in V:
        x = r[(big[0][0], v[0])]
        s = x[0]['store']
        print('| %s | %.2f | %.2f | %.0f | %s | %s | %.2f | %.1f |' % (v[0], med([a['wall'] for a in x]), med([a['cpu'] for a in x]), max(a['rss'] for a in x), s['chunks'], s['chunks_read'], med([float(a['store']['io_s']) for a in x]), int(s['disk_bytes']) / 1e6))
elif PART == 'save':
    # one process per format: the first to read a run back pays for the memory, which the next would get for nothing
    V = [('search only', BIN, {})] + [('save ' + k, BIN, dict(EVERYSTATE_STORE_SAVE=k)) for k in ('bin', 'json', 'sqlite')]
    r = rounds('save1', V, RUNS)
    print('| model | distinct | search s | search RSS MB | format | write s | read s | MB | bytes/state | RSS MB with all states read back | read back equal |\n|---|---:|---:|---:|---|---:|---:|---:|---:|---:|---|')
    for m in models:
        for v in V[1:]:
            x = r[(m[0], v[0])]
            s = [a['save'][0] for a in x]
            so = r[(m[0], 'search only')]
            print('| %s | %d | %.2f | %.0f | %s | %.2f | %.2f | %.1f | %.0f | %.0f | %s |' % (m[0], x[0]['distinct'], med([a['wall'] for a in so]), max(a['rss'] for a in so), s[0]['kind'], med([float(a['write_s']) for a in s]), med([float(a['read_s']) for a in s]),
                  int(s[0]['disk_bytes']) / 1e6, int(s[0]['disk_bytes']) / x[0]['distinct'], max(a['rss'] for a in x), 'yes' if all(a['read_back_equal'] == 'true' for a in s) else 'NO'))

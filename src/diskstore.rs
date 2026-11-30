//! State stores on disk. EXPERIMENT (branch exp/state-store): prototypes for measuring, see bench/store.md.
//!
//! `EVERYSTATE_STORE=bin|json|sqlite` selects one for the exhaustive search (one worker), under
//! `EVERYSTATE_STORE_DIR` (default `target/store`), in a directory of its own that is removed at exit
//! unless `EVERYSTATE_STORE_KEEP` is set.
//!
//! All three share `DiskStore`: states are appended as records to a chunk in memory (the tail); a full
//! tail goes to the backend, and a state that is no longer in the tail is read back a chunk at a time.
//!
//! - `bin`: a full tail is one immutable file, `NNNNNN.bin`: the records, then the offset of every
//!   record (u32, little-endian), then the number of records. A record is the parent id + 1, the action
//!   + 1 (both varints) and the state as the parallel search serialises it (`par.rs`).
//! - `json`: the same chunking, `NNNNNN.jsonl`, one record per line: `{"p":parent,"a":action,"s":[...]}`.
//! - `sqlite` (cargo feature `sqlite`): one table `states(id INTEGER PRIMARY KEY, data BLOB)` with the
//!   binary record as the blob; a full tail is inserted in one transaction, reads fetch a range of ids.
//!
//! `manifest.json` (a row of table `meta` for sqlite) lists the chunks and says where the search stopped.
//!
//! Strings and model values are stored by their id in this process's string table (binary) or by their
//! text (JSON), so the files can be read back by the process that wrote them only: a store that
//! outlives the process has to save the string table too, in order (see ARCHITECTURE.md, "String order").
use crate::eval::{StateData, StateRef};
use crate::intern::*;
use crate::par::{get_u, put_u, ser_row, ser_state, var_spans, De};
use crate::store::StateStore;
use crate::value::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq)]
pub enum Codec {
    Bin,
    Json,
}

/// Consecutive records: state `base + i` is `bytes[offs[i]..offs[i + 1]]`. An empty record stands for a
/// state that has no encoding (`DiskStore::odd`).
struct Chunk {
    base: usize,
    offs: Vec<u32>,
    bytes: Vec<u8>,
}
impl Chunk {
    fn new(base: usize) -> Chunk {
        Chunk { base, offs: vec![0], bytes: Vec::new() }
    }
    fn n(&self) -> usize {
        self.offs.len() - 1
    }
    fn has(&self, i: usize) -> bool {
        i >= self.base && i < self.base + self.n()
    }
    fn rec(&self, i: usize) -> &[u8] {
        let k = i - self.base;
        &self.bytes[self.offs[k] as usize..self.offs[k + 1] as usize]
    }
    /// The chunk read from a file.
    fn parse(codec: Codec, base: usize, mut bytes: Vec<u8>) -> Chunk {
        let u32_at = |b: &[u8], p: usize| u32::from_le_bytes(b[p..p + 4].try_into().unwrap());
        let offs = match codec {
            Codec::Bin => {
                let end = bytes.len() - 4;
                let n = u32_at(&bytes, end) as usize;
                let start = end - 4 * (n + 1);
                let offs = (0..=n).map(|k| u32_at(&bytes, start + 4 * k)).collect();
                bytes.truncate(start);
                offs
            }
            Codec::Json => std::iter::once(0).chain(bytes.iter().enumerate().filter(|(_, c)| **c == b'\n').map(|(p, _)| p as u32 + 1)).collect(),
        };
        Chunk { base, offs, bytes }
    }
}

// ---------- records ----------
/// Parent, action and where the state starts in a binary record.
fn bin_link(b: &[u8]) -> (u32, i32, usize) {
    let mut pos = 0;
    let parent = (get_u(b, &mut pos) as u32).wrapping_sub(1);
    let act = get_u(b, &mut pos) as i32 - 1;
    (parent, act, pos)
}

fn jstr(s: &str, o: &mut Vec<u8>) {
    o.push(b'"');
    for &c in s.as_bytes() {
        match c {
            b'"' | b'\\' => o.extend_from_slice(&[b'\\', c]),
            0..=0x1f => o.extend_from_slice(format!("\\u{:04x}", c).as_bytes()),
            _ => o.push(c),
        }
    }
    o.push(b'"');
}
fn jlist<T>(xs: &[T], o: &mut Vec<u8>, mut f: impl FnMut(&T, &mut Vec<u8>) -> bool) -> bool {
    o.push(b'[');
    for (i, x) in xs.iter().enumerate() {
        if i > 0 {
            o.push(b',');
        }
        if !f(x, o) {
            return false;
        }
    }
    o.push(b']');
    true
}
/// Appends `v` as JSON: a boolean, an integer, a string and a tuple are themselves; `{"m":name}` is a
/// model value, `{"r":{field:value}}` a record, `{"f":[[key,value]]}` a function, `{"s":[elements]}` a
/// set, `{"i":[lo,hi]}` an interval, `{"k":kind,"n":[names],"i":integer,"x":[sets]}` any other set that
/// is not enumerated. False when the value has no encoding (as `par::ser_value`).
fn jvalue(v: &Value, o: &mut Vec<u8>) -> bool {
    match v {
        Value::Bool(b) => o.extend_from_slice(if *b { b"true" } else { b"false" }),
        Value::Int(i) => o.extend_from_slice(i.to_string().as_bytes()),
        Value::Str(s) => jstr(&str_of(*s), o),
        Value::Model(s) => {
            o.extend_from_slice(b"{\"m\":");
            jstr(&str_of(*s), o);
            o.push(b'}');
        }
        Value::Tuple(t) => return jlist(&t.e, o, jvalue),
        Value::Record(r) => {
            o.extend_from_slice(b"{\"r\":{");
            for (i, n) in r.names.iter().enumerate() {
                if i > 0 {
                    o.push(b',');
                }
                jstr(&str_of(*n), o);
                o.push(b':');
                if !jvalue(&r.vals[i], o) {
                    return false;
                }
            }
            o.extend_from_slice(b"}}");
        }
        Value::Fcn(f) => {
            o.extend_from_slice(b"{\"f\":[");
            for i in 0..f.dom.len() {
                o.extend_from_slice(if i > 0 { b",[" } else { b"[" });
                if !jvalue(&f.dom[i], o) {
                    return false;
                }
                o.push(b',');
                if !jvalue(&f.vals[i], o) {
                    return false;
                }
                o.push(b']');
            }
            o.extend_from_slice(b"]}");
        }
        Value::Set(s) => return jset(s, o),
        Value::Undef | Value::Closure(_) | Value::DefRef(_) | Value::LazyFcn(_) | Value::Thunk(_) => return false,
    }
    true
}
const INF: [&str; 4] = ["nat", "int", "real", "string"];
fn jset(s: &SetV, o: &mut Vec<u8>) -> bool {
    let sym = |o: &mut Vec<u8>, kind: &str, names: &[StrId], i: i64, xs: &[&Rc<SetV>]| -> bool {
        o.extend_from_slice(format!("{{\"k\":\"{}\",\"n\":", kind).as_bytes());
        jlist(names, o, |n, o| {
            jstr(&str_of(*n), o);
            true
        });
        o.extend_from_slice(format!(",\"i\":{},\"x\":", i).as_bytes());
        let ok = jlist(xs, o, |x, o| jset(x, o));
        o.push(b'}');
        ok
    };
    fn refs(ss: &[Rc<SetV>]) -> Vec<&Rc<SetV>> {
        ss.iter().collect()
    }
    match &s.k {
        SetK::Enum(e) => {
            o.extend_from_slice(b"{\"s\":");
            let ok = jlist(e, o, jvalue);
            o.push(b'}');
            ok
        }
        SetK::Interval(lo, hi) => {
            o.extend_from_slice(format!("{{\"i\":[{},{}]}}", lo, hi).as_bytes());
            true
        }
        SetK::Subset(b) => sym(o, "subset", &[], 0, &[b]),
        SetK::FcnSet(d, r) => sym(o, "fcnset", &[], 0, &[d, r]),
        SetK::RecSet(names, sets) => sym(o, "recset", names, 0, &refs(sets)),
        SetK::Cross(sets) => sym(o, "cross", &[], 0, &refs(sets)),
        SetK::Seq(b) => sym(o, "seq", &[], 0, &[b]),
        SetK::Inf(k) => sym(o, INF[*k as usize], &[], 0, &[]),
        SetK::Any => sym(o, "any", &[], 0, &[]),
        SetK::KSubset(k, b) => sym(o, "ksubset", &[], *k, &[b]),
        SetK::Cup(a, b) => sym(o, "cup", &[], 0, &[a, b]),
        SetK::Cap(a, b) => sym(o, "cap", &[], 0, &[a, b]),
        SetK::Diff(a, b) => sym(o, "diff", &[], 0, &[a, b]),
        SetK::Union(ss) => sym(o, "union", &[], 0, &refs(ss)),
        SetK::Filter(_) => false,
    }
}

/// Reads what `jvalue` wrote (nothing else: no white space, the keys in the order written).
struct JRead<'a> {
    b: &'a [u8],
    p: usize,
    names: &'a mut HashMap<Vec<StrId>, Rc<Vec<StrId>>>,
}
impl JRead<'_> {
    fn eat(&mut self, c: u8) -> bool {
        let hit = self.b[self.p] == c;
        self.p += hit as usize;
        hit
    }
    fn skip(&mut self, s: &str) {
        debug_assert!(self.b[self.p..].starts_with(s.as_bytes()));
        self.p += s.len();
    }
    fn int(&mut self) -> i64 {
        let start = self.p;
        while matches!(self.b[self.p], b'-' | b'0'..=b'9') {
            self.p += 1;
        }
        std::str::from_utf8(&self.b[start..self.p]).unwrap().parse().unwrap()
    }
    fn str(&mut self) -> StrId {
        self.p += 1;
        let start = self.p;
        while !matches!(self.b[self.p], b'"' | b'\\') {
            self.p += 1;
        }
        if self.b[self.p] == b'"' {
            self.p += 1;
            return str_id(std::str::from_utf8(&self.b[start..self.p - 1]).unwrap());
        }
        let mut out = self.b[start..self.p].to_vec();
        loop {
            match self.b[self.p] {
                b'"' => break,
                b'\\' if self.b[self.p + 1] == b'u' => {
                    out.push(u8::from_str_radix(std::str::from_utf8(&self.b[self.p + 2..self.p + 6]).unwrap(), 16).unwrap());
                    self.p += 6;
                }
                b'\\' => {
                    out.push(self.b[self.p + 1]);
                    self.p += 2;
                }
                c => {
                    out.push(c);
                    self.p += 1;
                }
            }
        }
        self.p += 1;
        str_id(std::str::from_utf8(&out).unwrap())
    }
    /// `[x,...]`
    fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> T) -> Vec<T> {
        let mut out = vec![];
        self.p += 1;
        while !self.eat(b']') {
            self.eat(b',');
            out.push(f(self));
        }
        out
    }
    fn share(&mut self, names: Vec<StrId>) -> Rc<Vec<StrId>> {
        self.names.entry(names).or_insert_with_key(|k| Rc::new(k.clone())).clone()
    }
    fn value(&mut self) -> Value {
        match self.b[self.p] {
            b't' => {
                self.p += 4;
                Value::Bool(true)
            }
            b'f' => {
                self.p += 5;
                Value::Bool(false)
            }
            b'"' => Value::Str(self.str()),
            b'[' => {
                let e = self.list(|j| j.value());
                if e.is_empty() { empty_tuple() } else { Value::Tuple(TupleV::rc(e)) }
            }
            b'{' => {
                let v = match self.b[self.p + 2] {
                    b'm' => {
                        self.skip("{\"m\":");
                        Value::Model(self.str())
                    }
                    b'r' => {
                        self.skip("{\"r\":{");
                        let (mut names, mut vals) = (vec![], vec![]);
                        while !self.eat(b'}') {
                            self.eat(b',');
                            names.push(self.str());
                            self.p += 1;
                            vals.push(self.value());
                        }
                        Value::Record(Rc::new(RecordV::new(self.share(names), vals)))
                    }
                    b'f' => {
                        self.skip("{\"f\":");
                        let (mut dom, mut vals) = (vec![], vec![]);
                        self.list(|j| {
                            j.p += 1;
                            dom.push(j.value());
                            j.p += 1;
                            vals.push(j.value());
                            j.p += 1;
                        });
                        Value::Fcn(Rc::new(FcnV::new(Rc::new(dom), vals)))
                    }
                    _ => return Value::Set(self.set()),
                };
                self.p += 1;
                v
            }
            _ => Value::Int(self.int()),
        }
    }
    fn set(&mut self) -> Rc<SetV> {
        let k = match self.b[self.p + 2] {
            b's' => {
                self.skip("{\"s\":");
                SetK::Enum(self.list(|j| j.value()))
            }
            b'i' => {
                self.skip("{\"i\":[");
                let lo = self.int();
                self.p += 1;
                let hi = self.int();
                self.p += 1;
                SetK::Interval(lo, hi)
            }
            _ => {
                self.skip("{\"k\":");
                let kind = str_of(self.str());
                self.skip(",\"n\":");
                let names = self.list(|j| j.str());
                self.skip(",\"i\":");
                let i = self.int();
                self.skip(",\"x\":");
                let mut xs = self.list(|j| j.set()).into_iter();
                let mut x = || xs.next().unwrap();
                match &*kind {
                    "subset" => SetK::Subset(x()),
                    "fcnset" => SetK::FcnSet(x(), x()),
                    "recset" => SetK::RecSet(self.share(names), xs.collect()),
                    "cross" => SetK::Cross(xs.collect()),
                    "seq" => SetK::Seq(x()),
                    "nat" => SetK::Inf(Inf::Nat),
                    "int" => SetK::Inf(Inf::Int),
                    "real" => SetK::Inf(Inf::Real),
                    "string" => SetK::Inf(Inf::String),
                    "any" => SetK::Any,
                    "ksubset" => SetK::KSubset(i, x()),
                    "cup" => SetK::Cup(x(), x()),
                    "cap" => SetK::Cap(x(), x()),
                    "diff" => SetK::Diff(x(), x()),
                    "union" => SetK::Union(xs.collect()),
                    other => panic!("corrupt JSON state (set kind {})", other),
                }
            }
        };
        self.p += 1;
        Rc::new(SetV::new(k))
    }
}
/// Parent, action and where the list of variables starts in a JSON record.
fn json_link(b: &[u8]) -> (u32, i32, usize) {
    let mut j = JRead { b, p: 0, names: &mut HashMap::new() };
    j.skip("{\"p\":");
    let parent = j.int() as u32;
    j.skip(",\"a\":");
    let act = j.int() as i32;
    j.skip(",\"s\":");
    (parent, act, j.p)
}

// ---------- backends ----------
/// What `manifest.json` says besides the list of chunks.
struct Manifest {
    kind: &'static str,
    nvars: usize,
    states: usize,
    head: usize,
    done: bool,
}
impl Manifest {
    fn json(&self, chunks: &str) -> String {
        format!(
            "{{\"format\":\"everystate-states\",\"version\":1,\"everystate\":\"{}\",\"spec\":\"{:016x}\",\"codec\":\"{}\",\"nvars\":{},\"states\":{},\"head\":{},\"done\":{},\"chunks\":[{}]}}\n",
            env!("CARGO_PKG_VERSION"),
            crate::store::SPEC_HASH.load(std::sync::atomic::Ordering::Relaxed),
            self.kind,
            self.nvars,
            self.states,
            self.head,
            self.done,
            chunks
        )
    }
}
/// (nvars, states, the chunks as (first state, states)) of a manifest.
fn read_manifest(text: &str) -> (usize, usize, Vec<(usize, usize)>) {
    use crate::conform::Json;
    let Ok(Json::Obj(m)) = crate::conform::parse_json(text) else { panic!("store: corrupt manifest") };
    let field = |o: &[(String, Json)], k: &str| match o.iter().find(|f| f.0 == k) {
        Some((_, Json::Int(i))) => *i as usize,
        _ => panic!("store: the manifest has no {}", k),
    };
    let mut chunks = vec![];
    if let Some((_, Json::Arr(cs))) = m.iter().find(|f| f.0 == "chunks") {
        for c in cs {
            if let Json::Obj(c) = c {
                chunks.push((field(c, "base"), field(c, "states")));
            }
        }
    }
    (field(&m, "nvars"), field(&m, "states"), chunks)
}

trait Backend {
    /// Makes a full chunk durable.
    fn put(&mut self, c: &Chunk);
    /// The stored states around state `i` (a chunk, or a range of rows). `seq`: the search is reading
    /// in order, so what follows will be asked for next.
    fn load(&mut self, i: usize, seq: bool) -> Chunk;
    fn checkpoint(&mut self, m: &Manifest);
    fn disk_bytes(&self) -> u64;
    fn chunks(&self) -> usize;
}

/// One file per chunk.
struct Files {
    dir: PathBuf,
    codec: Codec,
    /// per chunk: first state, states, bytes of the file
    list: Vec<(usize, usize, u64)>,
    /// the chunk after the one the search is reading, being read by another thread
    ahead: Option<(usize, std::thread::JoinHandle<std::io::Result<Vec<u8>>>)>,
}
impl Files {
    fn path(&self, k: usize) -> PathBuf {
        self.dir.join(format!("{:06}.{}", k, if self.codec == Codec::Bin { "bin" } else { "jsonl" }))
    }
}
impl Backend for Files {
    fn put(&mut self, c: &Chunk) {
        use std::io::Write;
        let path = self.path(self.list.len());
        let mut f = std::fs::File::create(&path).unwrap_or_else(|e| panic!("store: {}: {}", path.display(), e));
        let mut tail = vec![];
        if self.codec == Codec::Bin {
            for o in &c.offs {
                tail.extend_from_slice(&o.to_le_bytes());
            }
            tail.extend_from_slice(&(c.n() as u32).to_le_bytes());
        }
        f.write_all(&c.bytes).and_then(|_| f.write_all(&tail)).unwrap_or_else(|e| panic!("store: {}: {}", path.display(), e));
        self.list.push((c.base, c.n(), (c.bytes.len() + tail.len()) as u64));
    }
    fn load(&mut self, i: usize, seq: bool) -> Chunk {
        let k = self.list.partition_point(|c| c.0 <= i) - 1;
        // (the thread that reads ahead must not fail by itself: at exit the files go away under it)
        let bytes = match self.ahead.take() {
            Some((j, h)) if j == k => h.join().expect("store: read-ahead failed"),
            other => {
                self.ahead = other;
                std::fs::read(self.path(k))
            }
        };
        let bytes = bytes.unwrap_or_else(|e| panic!("store: {}: {}", self.path(k).display(), e));
        if seq && k + 1 < self.list.len() && self.ahead.as_ref().map_or(true, |a| a.0 != k + 1) {
            let p = self.path(k + 1);
            self.ahead = Some((k + 1, std::thread::spawn(move || std::fs::read(p))));
        }
        Chunk::parse(self.codec, self.list[k].0, bytes)
    }
    fn checkpoint(&mut self, m: &Manifest) {
        let chunks: Vec<String> = (0..self.list.len()).map(|k| format!("{{\"file\":\"{}\",\"base\":{},\"states\":{},\"bytes\":{}}}", self.path(k).file_name().unwrap().to_string_lossy(), self.list[k].0, self.list[k].1, self.list[k].2)).collect();
        std::fs::write(self.dir.join("manifest.json"), m.json(&chunks.join(","))).expect("store: cannot write the manifest");
    }
    fn disk_bytes(&self) -> u64 {
        self.list.iter().map(|c| c.2).sum::<u64>() + std::fs::metadata(self.dir.join("manifest.json")).map_or(0, |m| m.len())
    }
    fn chunks(&self) -> usize {
        self.list.len()
    }
}

/// One row per state; rows are read `ROWS` at a time.
#[cfg(feature = "sqlite")]
struct Sqlite {
    db: rusqlite::Connection,
    file: PathBuf,
    batches: usize,
}
#[cfg(feature = "sqlite")]
const ROWS: usize = 4096;
#[cfg(feature = "sqlite")]
impl Sqlite {
    fn open(dir: &Path) -> Sqlite {
        let file = dir.join("states.sqlite");
        let db = rusqlite::Connection::open(&file).expect("store: cannot open the database");
        // as the chunk files: nothing is synced, and a crash before the checkpoint loses the run
        db.execute_batch("PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; PRAGMA locking_mode=EXCLUSIVE; PRAGMA cache_size=-16384; CREATE TABLE IF NOT EXISTS states(id INTEGER PRIMARY KEY, data BLOB NOT NULL); CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);")
            .expect("store: cannot set up the database");
        Sqlite { db, file, batches: 0 }
    }
}
#[cfg(feature = "sqlite")]
impl Backend for Sqlite {
    fn put(&mut self, c: &Chunk) {
        let tx = self.db.transaction().expect("store: sqlite");
        {
            let mut ins = tx.prepare_cached("INSERT INTO states(id, data) VALUES (?1, ?2)").expect("store: sqlite");
            for i in c.base..c.base + c.n() {
                ins.execute(rusqlite::params![i as i64, c.rec(i)]).expect("store: sqlite insert");
            }
        }
        tx.commit().expect("store: sqlite commit");
        self.batches += 1;
    }
    fn load(&mut self, i: usize, seq: bool) -> Chunk {
        // in queue order a range of rows, out of order the one row
        let mut c = Chunk::new(if seq { i - i % ROWS } else { i });
        let mut sel = self.db.prepare_cached("SELECT data FROM states WHERE id >= ?1 AND id < ?2 ORDER BY id").expect("store: sqlite");
        let mut rows = sel.query(rusqlite::params![c.base as i64, (c.base + if seq { ROWS } else { 1 }) as i64]).expect("store: sqlite select");
        while let Some(r) = rows.next().expect("store: sqlite select") {
            c.bytes.extend_from_slice(r.get_ref(0).unwrap().as_blob().unwrap());
            c.offs.push(c.bytes.len() as u32);
        }
        c
    }
    fn checkpoint(&mut self, m: &Manifest) {
        self.db.execute("INSERT OR REPLACE INTO meta(key, value) VALUES ('manifest', ?1)", [m.json("")]).expect("store: sqlite");
    }
    fn disk_bytes(&self) -> u64 {
        std::fs::metadata(&self.file).map_or(0, |m| m.len())
    }
    fn chunks(&self) -> usize {
        self.batches
    }
}

// ---------- the store ----------
pub struct DiskStore {
    kind: &'static str,
    codec: Codec,
    nvars: usize,
    /// a tail of this many bytes is full
    limit: usize,
    /// a successor is encoded by copying from its parent the variables it shares with it (binary only)
    delta: bool,
    stats: bool,
    tail: Chunk,
    back: RefCell<Box<dyn Backend>>,
    /// chunks read back: [0] the one the queue head is in, [1] the last one read out of order
    cache: RefCell<[Option<Rc<Chunk>>; 2]>,
    de: RefCell<De>,
    names: RefCell<HashMap<Vec<StrId>, Rc<Vec<StrId>>>>,
    /// the state last handed out for expansion, its encoding, and where its variables are in it
    last: Option<(usize, StateRef)>,
    last_bytes: Vec<u8>,
    spans: Vec<(usize, usize)>,
    tmp: Vec<u8>,
    /// states with a value that has no encoding (see `par::ser_value`) stay in memory
    odd: HashMap<usize, (StateRef, u32, i32)>,
    /// seconds spent in the backend, and the number of chunks read back
    io: Cell<(f64, usize)>,
}

static DIRS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// chunks (or ranges of rows) read back by this process
static READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Removes the directories of this process's stores (called before the process exits).
pub fn cleanup() {
    if std::env::var_os("EVERYSTATE_STORE_STATS").is_some() && std::env::var_os("EVERYSTATE_STORE").is_some() {
        eprintln!("store at exit: chunks_read={}", READS.load(std::sync::atomic::Ordering::Relaxed));
    }
    if std::env::var_os("EVERYSTATE_STORE_KEEP").is_none() {
        for d in DIRS.lock().unwrap().drain(..) {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}
fn kind_of(kind: &str) -> &'static str {
    match kind {
        "bin" => "bin",
        "json" => "json",
        "sqlite" if cfg!(feature = "sqlite") => "sqlite",
        "sqlite" => panic!("EVERYSTATE_STORE=sqlite needs a build with --features sqlite"),
        other => panic!("EVERYSTATE_STORE={}: expected mem, bin, json or sqlite", other),
    }
}
fn scratch(kind: &str, tag: &str) -> PathBuf {
    let dir = PathBuf::from(std::env::var("EVERYSTATE_STORE_DIR").unwrap_or_else(|_| "target/store".into())).join(format!("{}{}-{}", tag, kind, std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("store: {}: {}", dir.display(), e));
    DIRS.lock().unwrap().push(dir.clone());
    dir
}
/// The store that EVERYSTATE_STORE asks for; None for memory.
pub fn from_env(nvars: usize) -> Option<Box<dyn StateStore>> {
    let kind = std::env::var("EVERYSTATE_STORE").ok().filter(|k| k != "mem" && !k.is_empty())?;
    let kind = kind_of(&kind);
    Some(Box::new(DiskStore::new(kind, &scratch(kind, ""), nvars, None)))
}

impl DiskStore {
    /// A store in `dir`: empty, or (`manifest`: its text) the one that a checkpoint left there.
    fn new(kind: &'static str, dir: &Path, nvars: usize, manifest: Option<&str>) -> DiskStore {
        let codec = if kind == "json" { Codec::Json } else { Codec::Bin };
        // defaults chosen by measurement (bench/store.md)
        let mb = std::env::var("EVERYSTATE_STORE_CHUNK_MB").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(if kind == "sqlite" { 4.0 } else { 16.0 });
        let (_, states, chunks) = manifest.map_or((0, 0, vec![]), read_manifest);
        let back: Box<dyn Backend> = match kind {
            #[cfg(feature = "sqlite")]
            "sqlite" => Box::new(Sqlite::open(dir)),
            _ => Box::new(Files { dir: dir.to_path_buf(), codec, list: chunks.iter().map(|c| (c.0, c.1, 0)).collect(), ahead: None }),
        };
        DiskStore {
            kind,
            codec,
            nvars,
            limit: ((mb * 1048576.0) as usize).clamp(1, 1 << 31),
            delta: codec == Codec::Bin && std::env::var("EVERYSTATE_STORE_DELTA").map_or(true, |v| v != "0"),
            stats: std::env::var_os("EVERYSTATE_STORE_STATS").is_some(),
            tail: Chunk::new(states),
            back: RefCell::new(back),
            cache: RefCell::new([None, None]),
            de: RefCell::new(De::default()),
            names: RefCell::new(HashMap::new()),
            last: None,
            last_bytes: vec![],
            spans: vec![],
            tmp: vec![],
            odd: HashMap::new(),
            io: Cell::new((0.0, 0)),
        }
    }
    fn timed<T>(&self, reads: usize, f: impl FnOnce(&mut dyn Backend) -> T) -> T {
        let t = Instant::now();
        let r = f(&mut **self.back.borrow_mut());
        let (s, n) = self.io.get();
        self.io.set((s + t.elapsed().as_secs_f64(), n + reads));
        READS.fetch_add(reads, std::sync::atomic::Ordering::Relaxed);
        r
    }
    /// The record of state `i`.
    fn with<T>(&self, i: usize, seq: bool, f: impl FnOnce(&[u8]) -> T) -> T {
        if i >= self.tail.base {
            return f(self.tail.rec(i));
        }
        let hit = self.cache.borrow().iter().flatten().find(|c| c.has(i)).cloned();
        let c = hit.unwrap_or_else(|| {
            let c = Rc::new(self.timed(1, |b| b.load(i, seq)));
            self.cache.borrow_mut()[if seq { 0 } else { 1 }] = Some(c.clone());
            c
        });
        f(c.rec(i))
    }
    fn decode(&self, i: usize, b: &[u8]) -> StateRef {
        if b.is_empty() {
            return self.odd[&i].0.clone();
        }
        match self.codec {
            Codec::Bin => self.de.borrow_mut().state(&b[bin_link(b).2..], self.nvars),
            Codec::Json => {
                let mut j = JRead { b, p: json_link(b).2, names: &mut self.names.borrow_mut() };
                StateData::new(j.list(|j| j.value()))
            }
        }
    }
    fn seal(&mut self) {
        if self.tail.n() > 0 {
            self.timed(0, |b| b.put(&self.tail));
            // the buffer is used again: a fresh one per chunk costs its growth and its page faults
            self.tail.base += self.tail.n();
            self.tail.offs.truncate(1);
            self.tail.bytes.clear();
        }
    }
    fn disk_bytes(&self) -> u64 {
        self.back.borrow().disk_bytes()
    }
}

impl StateStore for DiskStore {
    fn len(&self) -> usize {
        self.tail.base + self.tail.n()
    }
    fn push(&mut self, s: &StateRef, parent: u32, act: i32) {
        if self.tail.bytes.len() >= self.limit {
            self.seal();
        }
        let id = self.len();
        let out = &mut self.tail.bytes;
        let mark = out.len();
        let ok = match self.codec {
            Codec::Bin => {
                put_u(out, parent.wrapping_add(1) as u64);
                put_u(out, (act + 1) as u64);
                match &self.last {
                    Some((p, ps)) if *p == parent as usize => s.with(|tv| ser_row(tv, ps, &self.last_bytes, &self.spans, out, &mut self.tmp)),
                    _ => ser_state(s, self.nvars, out),
                }
            }
            Codec::Json => {
                out.extend_from_slice(format!("{{\"p\":{},\"a\":{},\"s\":", parent as i32, act).as_bytes());
                let ok = s.with(|v| jlist(&v[..self.nvars], out, jvalue));
                out.extend_from_slice(b"}\n");
                ok
            }
        };
        if !ok {
            out.truncate(mark);
            self.odd.insert(id, (s.clone(), parent, act));
        }
        self.tail.offs.push(self.tail.bytes.len() as u32);
    }
    fn next(&mut self, i: usize) -> StateRef {
        let mut lb = std::mem::take(&mut self.last_bytes);
        lb.clear();
        let delta = self.delta;
        let s = self.with(i, true, |b| {
            if delta && !b.is_empty() {
                lb.extend_from_slice(&b[bin_link(b).2..]);
            }
            self.decode(i, b)
        });
        self.last = None;
        if !lb.is_empty() {
            var_spans(&lb, self.nvars, &mut self.spans);
            self.last = Some((i, s.clone()));
        }
        self.last_bytes = lb;
        s
    }
    fn get(&self, i: usize) -> StateRef {
        self.with(i, false, |b| self.decode(i, b))
    }
    fn link(&self, i: usize) -> (u32, i32) {
        self.with(i, false, |b| {
            if b.is_empty() {
                return (self.odd[&i].1, self.odd[&i].2);
            }
            let (p, a, _) = if self.codec == Codec::Bin { bin_link(b) } else { json_link(b) };
            (p, a)
        })
    }
    fn checkpoint(&mut self, head: usize, done: bool) {
        self.seal();
        let m = Manifest { kind: self.kind, nvars: self.nvars, states: self.len(), head, done };
        self.timed(0, |b| b.checkpoint(&m));
        if self.stats {
            let back = self.back.borrow();
            eprintln!("store: kind={} states={} disk_bytes={} chunks={} chunks_read={} io_s={:.3} in_memory_only={}", self.kind, self.len(), back.disk_bytes(), back.chunks(), self.io.get().1, self.io.get().0, self.odd.len());
        }
    }
}

/// EVERYSTATE_STORE_SAVE=bin,json,sqlite: after a search in memory, writes all its states to a store of
/// each kind, reads them back from the files alone, and reports the times and sizes on standard error.
pub fn save_load(ck: &crate::checker::Checker) {
    let Ok(kinds) = std::env::var("EVERYSTATE_STORE_SAVE") else { return };
    let (n, nvars) = (ck.states.len(), ck.model.vars.len());
    for kind in kinds.split(',') {
        let kind = kind_of(kind);
        let dir = scratch(kind, "save-");
        let t = Instant::now();
        let mut st = DiskStore::new(kind, &dir, nvars, None);
        st.delta = false;
        for i in 0..n {
            let (parent, act) = ck.states.link(i);
            st.push(&ck.state_at(i), parent, act);
        }
        st.checkpoint(ck.head, true);
        let (write_s, bytes, odd) = (t.elapsed().as_secs_f64(), st.disk_bytes(), st.odd.len());
        drop(st);
        let t = Instant::now();
        let manifest = if kind == "sqlite" { String::new() } else { std::fs::read_to_string(dir.join("manifest.json")).expect("store: no manifest") };
        let mut st = DiskStore::new(kind, &dir, nvars, Some(&manifest).filter(|m| !m.is_empty()).map(|m| m.as_str()));
        st.delta = false;
        if kind == "sqlite" {
            st.tail = Chunk::new(n);
        }
        let all: Vec<StateRef> = if odd == 0 { (0..st.len()).map(|i| st.next(i)).collect() } else { vec![] };
        let read_s = t.elapsed().as_secs_f64();
        let same = all.len() == n && (0..n).all(|i| ck.fingerprint(&all[i]).ok() == ck.fingerprint(&ck.state_at(i)).ok() && st.link(i) == ck.states.link(i));
        eprintln!("save: kind={} states={} write_s={:.3} disk_bytes={} read_s={:.3} read_back_equal={} no_encoding={}", kind, n, write_s, bytes, read_s, same, odd);
        drop(all);
        if std::env::var_os("EVERYSTATE_STORE_KEEP").is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

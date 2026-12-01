//! everystate in the Python process. One engine thread owns every model and runs the checks one at a
//! time, so the engine's thread-local and process-wide state never sees two checks at once. Results
//! cross to Python as plain data: the state graph in columns (a value id per variable per state, and
//! each distinct value once), the trace in the same columns, and the action instances with typed
//! arguments.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::{mpsc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use everystate::conform as conf;
use everystate::eval::StateRef;
use everystate::intern::{str_of, Fail};
use everystate::value::{self, Value};
use everystate::{cfg, checker, liveness, model};
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyFrozenSet, PyList, PyTuple};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// As the command-line binary: deeply recursive definitions need a large stack.
const STACK: usize = 1 << 30;

// ---------------------------------------------------------------- the engine thread

type Job = Box<dyn FnOnce() + Send>;
static ENGINE: Mutex<Option<mpsc::Sender<Job>>> = Mutex::new(None);
thread_local! {
    /// Set by a job that panicked: the engine thread's state may be broken, so the thread ends and
    /// the next call starts a new one.
    static BROKEN: Cell<bool> = const { Cell::new(false) };
}

fn engine() -> Result<mpsc::Sender<Job>, String> {
    let mut slot = ENGINE
        .lock()
        .map_err(|_| "engine lock poisoned".to_string())?;
    if let Some(tx) = slot.as_ref() {
        return Ok(tx.clone());
    }
    let (tx, rx) = mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("everystate-engine".into())
        .stack_size(STACK)
        .spawn(move || {
            everystate::eval::set_stack_limit(STACK - (64 << 20));
            prefer_fast_cores();
            while let Ok(job) = rx.recv() {
                job();
                if BROKEN.with(|b| b.get()) {
                    break;
                }
            }
        })
        .map_err(|e| format!("cannot start the engine thread: {e}"))?;
    *slot = Some(tx.clone());
    Ok(tx)
}

/// macOS: as the engine's own workers, run on a performance core; a thread of the default quality
/// of service may run on an efficiency core, which takes about twice as long.
#[cfg(target_os = "macos")]
fn prefer_fast_cores() {
    extern "C" {
        fn pthread_set_qos_class_self_np(class: u32, relative_priority: i32) -> i32;
    }
    // SAFETY: sets an attribute of the calling thread only
    unsafe {
        pthread_set_qos_class_self_np(0x21, 0);
    }
}
#[cfg(not(target_os = "macos"))]
fn prefer_fast_cores() {}

fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    let m = p
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| p.downcast_ref::<&str>().copied())
        .unwrap_or("unknown panic");
    format!("everystate panicked: {m}")
}

/// Runs `f` on the engine thread and waits for it without holding the GIL.
fn on_engine<T: Send + 'static>(
    py: Python<'_>,
    f: impl FnOnce() -> T + Send + 'static,
) -> PyResult<T> {
    py.detach(move || {
        let (tx, rx) = mpsc::sync_channel(1);
        let job: Job = Box::new(move || {
            let r = catch_unwind(AssertUnwindSafe(f));
            if r.is_err() {
                BROKEN.with(|b| b.set(true));
                if let Ok(mut slot) = ENGINE.lock() {
                    *slot = None;
                }
            }
            let _ = tx.send(r.map_err(panic_text));
        });
        engine()?
            .send(job)
            .map_err(|_| "the engine thread stopped".to_string())?;
        rx.recv()
            .map_err(|_| "the engine thread stopped".to_string())?
    })
    .map_err(PyRuntimeError::new_err)
}

// ---------------------------------------------------------------- values as owned data

/// A TLA+ value that owns its data, so that it can leave the engine thread.
enum Ov {
    Undef,
    Bool(bool),
    Int(i64),
    Str(String),
    Model(String),
    Seq(Vec<Ov>),
    Set(Vec<Ov>),
    Rec(Vec<(String, Ov)>),
    Fcn(Vec<(Ov, Ov)>),
    /// A value with no data form (an operator, an infinite set): its TLA+ text.
    Text(String),
}

fn own(v: &Value) -> Ov {
    match v {
        Value::Undef => Ov::Undef,
        Value::Bool(b) => Ov::Bool(*b),
        Value::Int(i) => Ov::Int(*i),
        Value::Str(s) => Ov::Str(str_of(*s).to_string()),
        Value::Model(s) => Ov::Model(str_of(*s).to_string()),
        Value::Tuple(t) => Ov::Seq(t.e.iter().map(own).collect()),
        Value::Record(r) => Ov::Rec(
            r.names
                .iter()
                .zip(&r.vals)
                .map(|(n, v)| (str_of(*n).to_string(), own(v)))
                .collect(),
        ),
        Value::Fcn(f) => own_fcn(&f.dom, &f.vals),
        Value::Set(s) if s.finite() => match s.elems() {
            Ok(es) => Ov::Set(es.iter().map(own).collect()),
            Err(_) => Ov::Text(value::fmt(v)),
        },
        _ => Ov::Text(value::fmt(v)),
    }
}

/// A function in its canonical form: a sequence on 1..n, a record on strings, else a function.
fn own_fcn(dom: &[Value], vals: &[Value]) -> Ov {
    if dom
        .iter()
        .enumerate()
        .all(|(i, d)| matches!(d, Value::Int(k) if *k == i as i64 + 1))
    {
        return Ov::Seq(vals.iter().map(own).collect());
    }
    if dom.iter().all(|d| matches!(d, Value::Str(_))) {
        return Ov::Rec(
            dom.iter()
                .zip(vals)
                .map(|(d, v)| {
                    (
                        if let Value::Str(s) = d {
                            str_of(*s).to_string()
                        } else {
                            unreachable!()
                        },
                        own(v),
                    )
                })
                .collect(),
        );
    }
    Ov::Fcn(
        dom.iter()
            .zip(vals)
            .map(|(d, v)| (own(d), own(v)))
            .collect(),
    )
}

/// The engine's value hashes are already well mixed.
#[derive(Default)]
struct Ident(u64);
impl Hasher for Ident {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {
        unreachable!()
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}
type IdMap = HashMap<u64, u32, BuildHasherDefault<Ident>>;

/// Dictionary encoding: for each variable, each distinct value once. Two values are the same value
/// when the engine's 64-bit value hash (the one that its state fingerprints use) is the same.
struct Columns {
    ids: Vec<IdMap>,
    values: Vec<Vec<Value>>,
    undef: Vec<Option<u32>>,
}
impl Columns {
    fn new(n: usize) -> Columns {
        Columns {
            ids: (0..n).map(|_| IdMap::default()).collect(),
            values: vec![vec![]; n],
            undef: vec![None; n],
        }
    }
    fn id(&mut self, var: usize, v: &Value) -> u32 {
        let h = value::value_word(v).unwrap_or_else(|_| fallback_hash(v));
        let values = &mut self.values[var];
        *self.ids[var].entry(h).or_insert_with(|| {
            values.push(v.clone());
            (values.len() - 1) as u32
        })
    }
    fn row(&mut self, s: &StateRef, out: &mut Vec<u32>) {
        for j in 0..self.values.len() {
            if s.is_undef(j) {
                let values = &mut self.values[j];
                let id = *self.undef[j].get_or_insert_with(|| {
                    values.push(Value::Undef);
                    (values.len() - 1) as u32
                });
                out.push(id);
            } else {
                out.push(self.id(j, &s.get(j)));
            }
        }
    }
    fn into_owned(self) -> Vec<Vec<Ov>> {
        self.values
            .iter()
            .map(|col| col.iter().map(own).collect())
            .collect()
    }
}

fn fallback_hash(v: &Value) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&value::fmt(v), &mut h);
    h.finish()
}

// ---------------------------------------------------------------- a check

struct Loc4 {
    module: String,
    loc: [u32; 4],
}

struct ActionOut {
    name: String,
    args: Vec<(String, Ov)>,
    at: Loc4,
}

struct GraphOut {
    cells: Vec<u32>,
    initial: Vec<u32>,
    depth: Vec<u32>,
    src: Vec<u32>,
    dst: Vec<u32>,
    act: Vec<u32>,
}

struct CheckOut {
    status: String,
    property: Option<String>,
    message: Option<String>,
    location: Option<Loc4>,
    generated: u64,
    distinct: u64,
    queue: u64,
    depth: u32,
    stopped: bool,
    vacuous: bool,
    loop_to: Option<i64>,
    variables: Vec<String>,
    columns: Vec<Vec<Ov>>,
    trace: Vec<(Vec<u32>, Option<u32>, i64)>,
    actions: Vec<ActionOut>,
    graph: Option<GraphOut>,
    reduction: Option<&'static str>,
    output: Vec<String>,
    timings: [f64; 3],
}

/// File and process access is refused: a check reads only the modules it was given.
struct Embedded {
    out: Rc<RefCell<Vec<String>>>,
}
impl everystate::host::Host for Embedded {
    fn read_file(&self, path: &str) -> Result<Vec<u8>, String> {
        everystate::host::NullHost.read_file(path)
    }
    fn write_file(&self, path: &str, data: &[u8]) -> Result<(), String> {
        everystate::host::NullHost.write_file(path, data)
    }
    fn append_file(&self, path: &str, data: &[u8]) -> Result<(), String> {
        everystate::host::NullHost.append_file(path, data)
    }
    fn exists(&self, _: &str) -> bool {
        false
    }
    fn env(&self) -> Vec<(String, String)> {
        vec![]
    }
    fn exec(
        &self,
        c: &[String],
        e: Option<&[(String, String)]>,
    ) -> Result<(i32, String, String), String> {
        everystate::host::NullHost.exec(c, e)
    }
    fn print(&self, s: &str) {
        self.out.borrow_mut().push(s.to_string());
    }
    fn now_ms(&self) -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
    }
}

struct Input {
    root: String,
    modules: HashMap<String, String>,
    dirs: Vec<String>,
    config: String,
}

/// The module sources that a build read, by name: the parallel workers build their own copy of the
/// model from them.
type Sources = Rc<RefCell<Vec<(String, String)>>>;

fn build(
    input: &Input,
    out: Rc<RefCell<Vec<String>>>,
    read: Sources,
) -> Result<model::Model, Box<Fail>> {
    let cfg = cfg::parse_config(&input.config)?;
    let modules = input.modules.clone();
    let dirs = input.dirs.clone();
    let find = move |name: &str| -> Option<String> {
        if let Some(text) = modules.get(name) {
            return Some(text.clone());
        }
        for d in &dirs {
            if let Ok(text) =
                std::fs::read_to_string(std::path::Path::new(d).join(format!("{name}.tla")))
            {
                return Some(text);
            }
        }
        everystate::bundled::BUNDLED
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, s)| s.to_string())
    };
    let resolver: everystate::modules::SourceResolver = Box::new(move |name: &str| {
        let text = find(name);
        if let Some(t) = &text {
            read.borrow_mut().push((name.to_string(), t.clone()));
        }
        text
    });
    model::build_model(&input.root, resolver, &cfg, Rc::new(Embedded { out }))
}

fn setup_error(e: &Fail, output: Vec<String>) -> CheckOut {
    let (kind, msg, location) = match e {
        Fail::Tla(t) => (
            t.kind.to_string(),
            t.msg.clone(),
            t.loc.map(|l| Loc4 {
                module: t.module.clone().unwrap_or_default(),
                loc: l,
            }),
        ),
        Fail::Check { message, .. } => ("error".into(), message.clone(), None),
        Fail::Found => ("error".into(), "internal error".into(), None),
    };
    CheckOut {
        status: "setup-error".into(),
        property: Some(kind),
        message: Some(msg),
        location,
        generated: 0,
        distinct: 0,
        queue: 0,
        depth: 0,
        stopped: false,
        vacuous: false,
        loop_to: None,
        variables: vec![],
        columns: vec![],
        trace: vec![],
        actions: vec![],
        graph: None,
        reduction: None,
        output,
        timings: [0.0; 3],
    }
}

/// `workers`: threads of the search; None is one per core, as `-workers auto`. The engine searches a
/// level in parallel only when it is large, so a small model stays on one thread.
fn run_check(
    input: Input,
    deadlock: Option<bool>,
    record_graph: bool,
    workers: Option<usize>,
) -> CheckOut {
    let t0 = Instant::now();
    let printed = Rc::new(RefCell::new(vec![]));
    let read: Sources = Rc::new(RefCell::new(vec![]));
    let model = match build(&input, printed.clone(), read.clone()) {
        Ok(m) => m,
        Err(e) => return setup_error(&e, printed.take()),
    };
    let workers = workers
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
        .max(1);
    everystate::eval::WORKERS.store(workers, std::sync::atomic::Ordering::Relaxed);
    let par = (workers > 1).then(|| checker::ParConfig {
        workers,
        factory: everystate::par::model_factory(
            input.root.clone(),
            input.config.clone(),
            read.take(),
        ),
        min_frontier: 64,
        eager: false,
        chunk: 0,
    });
    let t1 = Instant::now();
    let (res, ck) = liveness::model_check(
        &model,
        checker::CheckOptions {
            check_deadlock: deadlock.unwrap_or(true) && model.check_deadlock,
            record_graph,
            lncheck: Default::default(),
            par,
            store: None,
        },
        &mut checker::NoEvents,
    );
    let t2 = Instant::now();
    let nvars = model.vars.len();
    let mut cols = Columns::new(nvars);
    let graph = record_graph.then(|| {
        let n = ck.states.len();
        let mut cells = Vec::with_capacity(n * nvars);
        for i in 0..n {
            cols.row(&ck.state_at(i), &mut cells);
        }
        let depth = (0..n).map(|i| ck.level_of(i)).collect();
        let m: usize = ck.succ.iter().map(Vec::len).sum();
        let (mut src, mut dst, mut act) = (
            Vec::with_capacity(m),
            Vec::with_capacity(m),
            Vec::with_capacity(m),
        );
        for (s, (ds, acts)) in ck.succ.iter().zip(&ck.succ_act).enumerate() {
            for (&d, &a) in ds.iter().zip(acts) {
                src.push(s as u32);
                dst.push(d);
                act.push(a);
            }
        }
        GraphOut {
            cells,
            initial: ck.inits.clone(),
            depth,
            src,
            dst,
            act,
        }
    });
    let trace = res
        .trace
        .as_ref()
        .map(|tr| {
            tr.iter()
                .map(|t| {
                    let mut row = Vec::with_capacity(nvars);
                    cols.row(&t.state, &mut row);
                    (row, t.action.map(|a| a as u32), t.id)
                })
                .collect()
        })
        .unwrap_or_default();
    let actions = model
        .actions
        .iter()
        .map(|a| ActionOut {
            name: a.name.clone(),
            args: a
                .param_vals
                .iter()
                .map(|(k, v)| (k.clone(), own(v)))
                .collect(),
            at: Loc4 {
                module: a.module.clone(),
                loc: a.loc,
            },
        })
        .collect();
    let stopped = model.ev.stats.stop_requested.get();
    let out = CheckOut {
        status: res.status.to_string(),
        property: res.name.clone(),
        message: res.message.clone(),
        location: None,
        generated: res.generated,
        distinct: res.distinct,
        queue: res.queue,
        depth: res.depth,
        stopped,
        vacuous: res.init_distinct == 0 && res.status == "ok",
        loop_to: res.loop_to,
        variables: model.vars.iter().map(|v| v.name.to_string()).collect(),
        columns: cols.into_owned(),
        trace,
        actions,
        graph,
        reduction: if model.symmetry.is_some() {
            Some("symmetry")
        } else if model.view.is_some() {
            Some("view")
        } else {
            None
        },
        output: printed.take(),
        timings: [
            (t1 - t0).as_secs_f64() * 1e3,
            (t2 - t1).as_secs_f64() * 1e3,
            t2.elapsed().as_secs_f64() * 1e3,
        ],
    };
    drop(ck);
    out
}

// ---------------------------------------------------------------- to Python

struct Py_<'py> {
    py: Python<'py>,
    record: Bound<'py, PyAny>,
    function: Bound<'py, PyAny>,
    model_value: Bound<'py, PyAny>,
}
impl<'py> Py_<'py> {
    fn new(py: Python<'py>) -> PyResult<Py_<'py>> {
        let data = py.import("everystate._data")?;
        Ok(Py_ {
            py,
            record: data.getattr("Record")?,
            function: data.getattr("Function")?,
            model_value: data.getattr("ModelValue")?,
        })
    }
    fn value(&self, v: &Ov) -> PyResult<Bound<'py, PyAny>> {
        let py = self.py;
        Ok(match v {
            Ov::Undef => py.None().into_bound(py),
            Ov::Bool(b) => b.into_pyobject(py)?.to_owned().into_any(),
            Ov::Int(i) => i.into_pyobject(py)?.into_any(),
            Ov::Str(s) | Ov::Text(s) => s.into_pyobject(py)?.into_any(),
            Ov::Model(s) => self.model_value.call1((s,))?,
            Ov::Seq(xs) => PyTuple::new(
                py,
                xs.iter()
                    .map(|x| self.value(x))
                    .collect::<PyResult<Vec<_>>>()?,
            )?
            .into_any(),
            Ov::Set(xs) => PyFrozenSet::new(
                py,
                xs.iter()
                    .map(|x| self.value(x))
                    .collect::<PyResult<Vec<_>>>()?,
            )?
            .into_any(),
            Ov::Rec(fs) => self.record.call1((self.pairs(
                fs.iter()
                    .map(|(k, v)| Ok((k.into_pyobject(py)?.into_any(), self.value(v)?))),
            )?,))?,
            Ov::Fcn(fs) => self.function.call1((
                self.pairs(fs.iter().map(|(k, v)| Ok((self.value(k)?, self.value(v)?))))?,
            ))?,
        })
    }
    fn pairs(
        &self,
        it: impl Iterator<Item = PyResult<(Bound<'py, PyAny>, Bound<'py, PyAny>)>>,
    ) -> PyResult<Bound<'py, PyList>> {
        let items = it
            .map(|r| r.and_then(|(k, v)| PyTuple::new(self.py, [k, v])))
            .collect::<PyResult<Vec<_>>>()?;
        PyList::new(self.py, items)
    }
}

/// The distinct values of one variable. A value becomes a Python object when it is first read: a
/// large graph has many values that nothing looks at.
#[pyclass(frozen, module = "everystate._native", sequence)]
struct Column {
    vals: Vec<Ov>,
    cache: Vec<std::sync::OnceLock<Py<PyAny>>>,
    record: Py<PyAny>,
    function: Py<PyAny>,
    model_value: Py<PyAny>,
}
#[pymethods]
impl Column {
    fn __len__(&self) -> usize {
        self.vals.len()
    }
    fn __getitem__(&self, py: Python<'_>, i: isize) -> PyResult<Py<PyAny>> {
        let n = self.vals.len() as isize;
        let k = if i < 0 { i + n } else { i };
        if !(0..n).contains(&k) {
            return Err(pyo3::exceptions::PyIndexError::new_err("column index out of range"));
        }
        let slot = &self.cache[k as usize];
        if let Some(v) = slot.get() {
            return Ok(v.clone_ref(py));
        }
        let p = Py_ { py, record: self.record.bind(py).clone(), function: self.function.bind(py).clone(), model_value: self.model_value.bind(py).clone() };
        let v = p.value(&self.vals[k as usize])?.unbind();
        // (another thread may have set it first: both objects are equal)
        Ok(slot.get_or_init(|| v).clone_ref(py))
    }
    fn __repr__(&self) -> String {
        format!("<everystate column of {} values>", self.vals.len())
    }
}

fn u32s<'py>(py: Python<'py>, xs: &[u32]) -> Bound<'py, PyBytes> {
    // SAFETY: u32 has no padding; Python reads the bytes back with memoryview.cast("I").
    PyBytes::new(py, unsafe {
        std::slice::from_raw_parts(xs.as_ptr() as *const u8, std::mem::size_of_val(xs))
    })
}

fn loc_tuple<'py>(py: Python<'py>, l: &Loc4) -> PyResult<Bound<'py, PyTuple>> {
    PyTuple::new(
        py,
        [
            l.module.clone().into_pyobject(py)?.into_any(),
            l.loc[0].into_pyobject(py)?.into_any(),
            l.loc[1].into_pyobject(py)?.into_any(),
            l.loc[2].into_pyobject(py)?.into_any(),
            l.loc[3].into_pyobject(py)?.into_any(),
        ],
    )
}

fn to_python<'py>(py: Python<'py>, o: CheckOut) -> PyResult<Bound<'py, PyDict>> {
    let t = Instant::now();
    let p = Py_::new(py)?;
    let d = PyDict::new(py);
    d.set_item("status", &o.status)?;
    d.set_item("property", &o.property)?;
    d.set_item("message", &o.message)?;
    d.set_item(
        "location",
        o.location.as_ref().map(|l| loc_tuple(py, l)).transpose()?,
    )?;
    d.set_item("generated", o.generated)?;
    d.set_item("distinct", o.distinct)?;
    d.set_item("queue", o.queue)?;
    d.set_item("depth", o.depth)?;
    d.set_item("stopped", o.stopped)?;
    d.set_item("vacuous", o.vacuous)?;
    d.set_item("loop_to", o.loop_to)?;
    d.set_item("variables", PyTuple::new(py, &o.variables)?)?;
    let cols = o
        .columns
        .into_iter()
        .map(|vals| {
            let column = Column {
                cache: (0..vals.len()).map(|_| std::sync::OnceLock::new()).collect(),
                vals,
                record: p.record.clone().unbind(),
                function: p.function.clone().unbind(),
                model_value: p.model_value.clone().unbind(),
            };
            Bound::new(py, column)
        })
        .collect::<PyResult<Vec<_>>>()?;
    d.set_item("columns", PyTuple::new(py, cols)?)?;
    let actions = o
        .actions
        .iter()
        .map(|a| {
            let args = PyTuple::new(
                py,
                a.args
                    .iter()
                    .map(|(k, v)| PyTuple::new(py, [k.into_pyobject(py)?.into_any(), p.value(v)?]))
                    .collect::<PyResult<Vec<_>>>()?,
            )?;
            PyTuple::new(
                py,
                [
                    a.name.clone().into_pyobject(py)?.into_any(),
                    args.into_any(),
                    loc_tuple(py, &a.at)?.into_any(),
                ],
            )
        })
        .collect::<PyResult<Vec<_>>>()?;
    d.set_item("actions", PyTuple::new(py, actions)?)?;
    let trace = o
        .trace
        .iter()
        .map(|(row, a, id)| {
            PyTuple::new(
                py,
                [
                    PyTuple::new(py, row)?.into_any(),
                    a.into_pyobject(py)?.into_any(),
                    id.into_pyobject(py)?.into_any(),
                ],
            )
        })
        .collect::<PyResult<Vec<_>>>()?;
    d.set_item("trace", PyTuple::new(py, trace)?)?;
    if let Some(g) = &o.graph {
        let gd = PyDict::new(py);
        gd.set_item("cells", u32s(py, &g.cells))?;
        gd.set_item("initial", u32s(py, &g.initial))?;
        gd.set_item("depth", u32s(py, &g.depth))?;
        gd.set_item("src", u32s(py, &g.src))?;
        gd.set_item("dst", u32s(py, &g.dst))?;
        gd.set_item("act", u32s(py, &g.act))?;
        d.set_item("graph", gd)?;
    } else {
        d.set_item("graph", py.None())?;
    }
    d.set_item("reduction", o.reduction)?;
    d.set_item("output", PyTuple::new(py, &o.output)?)?;
    let [setup, search, export] = o.timings;
    let td = PyDict::new(py);
    td.set_item("setup_ms", setup)?;
    td.set_item("search_ms", search)?;
    td.set_item("export_ms", export)?;
    td.set_item("python_ms", t.elapsed().as_secs_f64() * 1e3)?;
    d.set_item("timings", td)?;
    Ok(d)
}

/// Checks a model. Returns a dict of plain data that `everystate._api` turns into a `CheckResult`.
#[pyfunction]
#[pyo3(signature = (root, config, *, modules=HashMap::new(), module_dirs=Vec::new(), deadlock=None, graph=false, workers=None))]
#[allow(clippy::too_many_arguments)]
fn check<'py>(
    py: Python<'py>,
    root: String,
    config: String,
    modules: HashMap<String, String>,
    module_dirs: Vec<String>,
    deadlock: Option<bool>,
    graph: bool,
    workers: Option<usize>,
) -> PyResult<Bound<'py, PyDict>> {
    let input = Input {
        root,
        modules,
        dirs: module_dirs,
        config,
    };
    let out = on_engine(py, move || run_check(input, deadlock, graph, workers))?;
    to_python(py, out)
}

/// Checks a recorded trace against a model; returns the `-json` report as text.
#[pyfunction]
#[pyo3(signature = (root, config, trace, *, modules=HashMap::new(), module_dirs=Vec::new(), hidden=0, stutter=false, behavior=false))]
fn conform(
    py: Python<'_>,
    root: String,
    config: String,
    trace: String,
    modules: HashMap<String, String>,
    module_dirs: Vec<String>,
    hidden: u32,
    stutter: bool,
    behavior: bool,
) -> PyResult<String> {
    let input = Input {
        root,
        modules,
        dirs: module_dirs,
        config,
    };
    on_engine(py, move || {
        match build(
            &input,
            Rc::new(RefCell::new(vec![])),
            Rc::new(RefCell::new(vec![])),
        ) {
            Ok(m) => {
                let opts = conf::ConformOptions {
                    hidden,
                    stutter,
                    behavior,
                    ..Default::default()
                };
                conf::report_json(&m, &conf::check_trace(&m, &trace, &opts))
            }
            Err(e) => everystate::cli::setup_error_json(&e).0,
        }
    })
}

/// Translates the PlusCal algorithm of a module: (new text or None, messages).
#[pyfunction]
#[pyo3(signature = (source, options=Vec::new()))]
fn translate(
    py: Python<'_>,
    source: String,
    options: Vec<String>,
) -> PyResult<(Option<String>, Vec<String>)> {
    on_engine(py, move || {
        everystate::pcal::trans::translate_text(&source, &options)
    })
}

/// Test hook: makes the engine thread panic.
#[pyfunction]
fn _panic(py: Python<'_>) -> PyResult<()> {
    on_engine(py, || panic!("test panic"))
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(check, m)?)?;
    m.add_class::<Column>()?;
    m.add_function(wrap_pyfunction!(conform, m)?)?;
    m.add_function(wrap_pyfunction!(translate, m)?)?;
    m.add_function(wrap_pyfunction!(_panic, m)?)?;
    m.add("VERSION", env!("CARGO_PKG_VERSION"))?;
    Ok(())
}

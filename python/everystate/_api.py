"""The Python API: check, conform and translate, with every result as data."""

from __future__ import annotations

import json
import os
import time
from collections.abc import Mapping, Sequence
from pathlib import Path

from . import _native
from ._data import Action, CheckResult, ConformResult, Graph, Location, Step

Sequence.register(_native.Column)

__all__ = ["check", "conform", "translate"]


def _ints(raw: bytes) -> memoryview:
    return memoryview(raw).cast("I")


def _location(raw) -> Location | None:
    if raw is None:
        return None
    module, line, column, end_line, end_column = raw
    return Location(module, line, column, end_line, end_column)


def _inputs(spec, config, modules, module_dirs):
    """The root name, the configuration text and the module search path of a check."""
    path = Path(spec)
    if path.suffix == ".tla" or path.exists():
        root = path.stem
        dirs = [str(path.parent)]
        if config is None:
            config = path.with_suffix(".cfg")
    else:
        root = str(spec)
        dirs = []
    if config is None:
        raise ValueError("config is required when spec names a module, not a file")
    if isinstance(config, os.PathLike) or (
        isinstance(config, str) and "\n" not in config and config.endswith(".cfg")
    ):
        cfg_path = Path(config)
        if not cfg_path.is_absolute() and dirs and not cfg_path.exists():
            cfg_path = Path(dirs[0]) / cfg_path
        config = cfg_path.read_text()
    dirs += [str(d) for d in module_dirs]
    return root, config, dict(modules or {}), dirs


def check(
    spec: str | os.PathLike[str],
    *,
    config: str | os.PathLike[str] | None = None,
    modules: Mapping[str, str] | None = None,
    module_dirs: Sequence[str | os.PathLike[str]] = (),
    deadlock: bool | None = None,
    graph: bool = False,
    workers: int | None = None,
) -> CheckResult:
    """Model-check a spec in this process and return the verdict, the trace and the graph as data.

    ``spec`` is a ``.tla`` file (its ``.cfg`` is read unless ``config`` is given) or the name of a
    module in ``modules``. ``config`` is a ``.cfg`` path or its text. ``modules`` maps module names to
    their source and wins over files. ``graph=True`` also returns every recorded state and
    transition in ``result.graph``. ``deadlock=False`` turns off deadlock checking. ``workers`` is the number of search
    threads; ``None`` uses one per core, and the result is the same for each number.
    """
    root, config_text, mods, dirs = _inputs(spec, config, modules, module_dirs)
    t0 = time.perf_counter()
    raw = _native.check(
        root,
        config_text,
        modules=mods,
        module_dirs=dirs,
        deadlock=deadlock,
        graph=graph,
        workers=workers,
    )
    return _result(raw, (time.perf_counter() - t0) * 1e3)


def _result(raw: dict, duration_ms: float) -> CheckResult:
    variables = raw["variables"]
    columns = raw["columns"]
    actions = tuple(
        Action(name, args, _location(loc)) for name, args, loc in raw["actions"]
    )
    trace = tuple(
        Step(
            {name: columns[v][row[v]] for v, name in enumerate(variables)},
            None if a is None else actions[a],
            None if sid < 0 else sid,
        )
        for row, a, sid in raw["trace"]
    )
    status = raw["status"]
    stopped = "exit" if raw["stopped"] else None
    exhaustive = status == "ok" and stopped is None
    loop_to = raw["loop_to"]
    g = raw["graph"]
    graph = None
    if g is not None:
        graph = Graph(
            variables=variables,
            columns=columns,
            cells=_ints(g["cells"]),
            initial=_ints(g["initial"]),
            depth=_ints(g["depth"]),
            src=_ints(g["src"]),
            dst=_ints(g["dst"]),
            act=_ints(g["act"]),
            actions=actions,
            complete=exhaustive,
            reduction=raw["reduction"],
        )
    return CheckResult(
        status=status,
        property=raw["property"],
        message=raw["message"],
        generated=raw["generated"],
        distinct=raw["distinct"],
        queue=raw["queue"],
        depth=raw["depth"],
        exhaustive=exhaustive,
        stopped=stopped,
        vacuous=raw["vacuous"],
        trace=trace,
        loop_to=None if loop_to is None or loop_to < 0 else loop_to,
        stutters=loop_to is not None and loop_to < 0,
        graph=graph,
        duration_ms=duration_ms,
        variables=variables,
        location=_location(raw["location"]),
        output=raw["output"],
        timings=raw["timings"],
    )


_CONFORM_STATUS = {
    0: "conforms",
    20: "does-not-conform",
    12: "invariant",
    21: "malformed",
    22: "too-many-states",
}


def conform(
    spec: str | os.PathLike[str],
    trace: str | os.PathLike[str] | Sequence[Mapping],
    *,
    config: str | os.PathLike[str] | None = None,
    modules: Mapping[str, str] | None = None,
    module_dirs: Sequence[str | os.PathLike[str]] = (),
    hidden: int = 0,
    stutter: bool = False,
    behavior: bool = False,
) -> ConformResult:
    """Check that a recorded run (JSON Lines file, its text, or a list of observations) is a behaviour of the spec."""
    root, config_text, mods, dirs = _inputs(spec, config, modules, module_dirs)
    if (
        isinstance(trace, (str, os.PathLike))
        and Path(trace).suffix in (".jsonl", ".json")
        and Path(trace).exists()
    ):
        text = Path(trace).read_text()
    elif isinstance(trace, str):
        text = trace
    else:
        # One observation per line: a reported line is the 1-based position in the list.
        text = "\n".join(json.dumps(x) for x in trace)
    t0 = time.perf_counter()
    report = json.loads(
        _native.conform(
            root,
            config_text,
            text,
            modules=mods,
            module_dirs=dirs,
            hidden=hidden,
            stutter=stutter,
            behavior=behavior,
        )
    )
    status = report.get("status", "setup-error")
    if status == "setup-error":
        mapped = "setup-error"
    elif status in ("conforms", "ok"):
        mapped = "conforms"
    else:
        mapped = status
    return ConformResult(
        status=mapped,
        failed_line=report["failed"].get("line", report.get("line"))
        if isinstance(report.get("failed"), dict)
        else report.get("line"),
        message=report.get("message"),
        report=report,
        duration_ms=(time.perf_counter() - t0) * 1e3,
    )


def translate(
    source: str, options: Sequence[str] = ()
) -> tuple[str | None, tuple[str, ...]]:
    """Translate the PlusCal algorithm of a module: the new module text (None on failure) and the messages."""
    text, messages = _native.translate(source, list(options))
    return text, tuple(messages)

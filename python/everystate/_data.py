"""The results of everystate as plain, typed Python data.

Every TLA+ value becomes a Python value:

| TLA+ | Python |
|---|---|
| ``TRUE``, ``3``, ``"abc"`` | ``True``, ``3``, ``"abc"`` |
| model value ``w1`` | ``ModelValue("w1")`` |
| sequence ``<<1, 2>>`` (also any function on ``1..n``) | ``(1, 2)`` |
| set ``{1, 2}`` | ``frozenset({1, 2})`` |
| record ``[a |-> 1]`` (any function on strings) | ``Record({"a": 1})`` |
| any other function | ``Function({...})`` |

The engine gives each value its canonical form, so equal TLA+ values are equal Python values.
"""

from __future__ import annotations

from collections.abc import Iterator, Mapping, Sequence
from dataclasses import dataclass, field
from typing import Any, Literal

__all__ = [
    "Action",
    "CheckResult",
    "ConformResult",
    "Function",
    "Graph",
    "Location",
    "ModelValue",
    "Record",
    "Step",
    "fmt",
]


@dataclass(frozen=True, slots=True, order=True)
class ModelValue:
    """A TLA+ model value, such as ``w1`` in ``Workers = {w1, w2}``."""

    name: str

    def __repr__(self) -> str:
        return f"ModelValue({self.name!r})"

    def __str__(self) -> str:
        return self.name


class _FrozenMap(Mapping[Any, Any]):
    """An immutable, hashable mapping that keeps the engine's key order."""

    __slots__ = ("_hash", "_index", "_items")

    def __init__(
        self, items: Mapping[Any, Any] | Sequence[tuple[Any, Any]] = ()
    ) -> None:
        pairs = tuple(items.items()) if isinstance(items, Mapping) else tuple(items)
        self._items = pairs
        self._index = {k: v for k, v in pairs}
        self._hash: int | None = None

    def __getitem__(self, key: Any) -> Any:
        return self._index[key]

    def __iter__(self) -> Iterator[Any]:
        return (k for k, _ in self._items)

    def __len__(self) -> int:
        return len(self._items)

    def __hash__(self) -> int:
        if self._hash is None:
            self._hash = hash(frozenset(self._index.items()))
        return self._hash

    def __eq__(self, other: object) -> bool:
        if isinstance(other, _FrozenMap):
            return self._index == other._index
        return NotImplemented

    def __repr__(self) -> str:
        return f"{type(self).__name__}({dict(self._items)!r})"


class Record(_FrozenMap):
    """A TLA+ record ``[a |-> 1, b |-> 2]``: a function whose domain is a set of strings."""

    __slots__ = ()


class Function(_FrozenMap):
    """A TLA+ function that is neither a sequence nor a record, such as ``[w \\in Workers |-> 0]``."""

    __slots__ = ()


def fmt(value: Any) -> str:
    """The TLA+ text of a value, in the engine's notation."""
    if value is True:
        return "TRUE"
    if value is False:
        return "FALSE"
    if isinstance(value, str):
        return '"' + value.replace("\\", "\\\\").replace('"', '\\"') + '"'
    if isinstance(value, int):
        return str(value)
    if isinstance(value, ModelValue):
        return value.name
    if isinstance(value, tuple):
        return "<<" + ", ".join(fmt(v) for v in value) + ">>"
    if isinstance(value, frozenset):
        return "{" + ", ".join(sorted(fmt(v) for v in value)) + "}"
    if isinstance(value, Record):
        return "[" + ", ".join(f"{k} |-> {fmt(v)}" for k, v in value.items()) + "]"
    if isinstance(value, Function):
        return (
            "(" + " @@ ".join(f"{fmt(k)} :> {fmt(v)}" for k, v in value.items()) + ")"
        )
    if value is None:
        return "null"
    raise TypeError(f"not a TLA+ value: {value!r}")


@dataclass(frozen=True, slots=True)
class Location:
    """A place in a TLA+ module."""

    module: str
    line: int
    column: int
    end_line: int
    end_column: int


@dataclass(frozen=True, slots=True)
class Action:
    """One instance of a spec action, with the values of its parameters: ``Lease(w1)``."""

    name: str
    args: tuple[tuple[str, Any], ...] = ()
    location: Location | None = None

    @property
    def label(self) -> str:
        """The action as TLC names it: ``Lease(w1)``, or ``Next`` without parameters."""
        if not self.args:
            return self.name
        return f"{self.name}(" + ",".join(fmt(v) for _, v in self.args) + ")"


@dataclass(frozen=True, slots=True, eq=False)
class Graph:
    """The recorded state graph of one check, in columns.

    State ``i`` has the value ``columns[v][cells[i * len(variables) + v]]`` for variable ``v``;
    ``columns[v]`` holds each distinct value of variable ``v`` once. Edge ``e`` goes from state
    ``src[e]`` to state ``dst[e]`` by action ``actions[act[e]]``. Edges are kept as the checker
    recorded them: two different action instances between the same states are two edges.
    """

    variables: tuple[str, ...]
    columns: tuple[Sequence[Any], ...]
    """Each column builds a value as a Python object when it is first read."""
    cells: Sequence[int]
    initial: Sequence[int]
    depth: Sequence[int]
    src: Sequence[int]
    dst: Sequence[int]
    act: Sequence[int]
    actions: tuple[Action, ...]
    complete: bool = True
    reduction: Literal["symmetry", "view"] | None = None

    @property
    def n_states(self) -> int:
        return len(self.depth)

    @property
    def n_edges(self) -> int:
        return len(self.src)

    def value(self, state: int, variable: str | int) -> Any:
        """The value of one variable in one state."""
        v = variable if isinstance(variable, int) else self.variables.index(variable)
        return self.columns[v][self.cells[state * len(self.variables) + v]]

    def state(self, state: int) -> dict[str, Any]:
        """All variables of one state."""
        n = len(self.variables)
        base = state * n
        return {
            name: self.columns[v][self.cells[base + v]]
            for v, name in enumerate(self.variables)
        }

    def ids(self, state: int) -> tuple[int, ...]:
        """The value ids of one state: equal tuples are equal states."""
        n = len(self.variables)
        return tuple(self.cells[state * n : state * n + n])

    def edges(self) -> Iterator[tuple[int, int, Action]]:
        """Every edge as ``(source, target, action)``."""
        acts = self.actions
        return ((s, d, acts[a]) for s, d, a in zip(self.src, self.dst, self.act))


@dataclass(frozen=True, slots=True)
class Step:
    """One state of a trace and the action that led to it (None for an initial state)."""

    state: Mapping[str, Any]
    action: Action | None
    state_id: int | None = None


Status = Literal[
    "ok",
    "invariant",
    "invariant-init",
    "deadlock",
    "action-property",
    "implied-init",
    "liveness",
    "assumption",
    "error",
    "init-error",
    "incomplete",
    "setup-error",
]


@dataclass(frozen=True, slots=True, eq=False)
class CheckResult:
    """The verdict of one model check, with the counterexample and the state graph as data."""

    status: Status
    property: str | None
    message: str | None
    generated: int
    distinct: int
    queue: int
    depth: int
    exhaustive: bool
    """Every reachable state was explored. False when the spec stopped the search, on an error,
    or when a property failed first."""
    stopped: Literal["exit"] | None
    """Why the search stopped early: ``"exit"`` is ``TLCSet("exit", TRUE)`` in the spec."""
    vacuous: bool
    """The spec has no initial state, so every safety property holds trivially."""
    trace: tuple[Step, ...]
    loop_to: int | None
    """Liveness: the trace index that the loop returns to. ``None`` with ``stutters`` True means
    the behaviour stutters forever at the last state."""
    stutters: bool
    graph: Graph | None
    duration_ms: float
    variables: tuple[str, ...] = ()
    location: Location | None = None
    output: tuple[str, ...] = ()
    """Lines that ``Print`` and ``PrintT`` wrote."""
    timings: Mapping[str, float] = field(default_factory=dict)
    """Where the time went: ``setup_ms`` (parse), ``search_ms``, ``export_ms`` and ``python_ms``."""

    @property
    def is_passed(self) -> bool:
        """No property failed, the search was exhaustive and the spec has an initial state."""
        return self.status == "ok" and self.exhaustive and not self.vacuous

    def mermaid(self, view: Any = None) -> str:
        """The default diagram of the check as Mermaid text: the witness if a property failed,
        else the state graph (with ``graph=True``). ``view`` is an ``everystate.mermaid.View``."""
        from .mermaid import render

        failed = None if self.is_passed else self.property or self.status
        return render(
            self.graph,
            trace=self.trace,
            loop_to=self.loop_to,
            stutters=self.stutters,
            failed=failed,
            view=view,
        )


@dataclass(frozen=True, slots=True, eq=False)
class ConformResult:
    """Whether a recorded run of the real system is a behaviour of the spec."""

    status: Literal[
        "conforms",
        "does-not-conform",
        "invariant",
        "malformed",
        "too-many-states",
        "setup-error",
    ]
    failed_line: int | None
    message: str | None
    report: Mapping[str, Any] = field(default_factory=dict)
    duration_ms: float = 0.0

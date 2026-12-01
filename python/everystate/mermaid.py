"""Render everystate graphs and counterexamples as Mermaid, without Node.js."""

from __future__ import annotations

import re
from collections.abc import Iterator, Sequence
from dataclasses import dataclass
from typing import Literal

from ._data import CheckResult, Graph, Step, fmt

__all__ = ["View", "render", "render_result"]


@dataclass(frozen=True, slots=True)
class View:
    """Select the graph, an ordered witness, or a quotient by variable values.

    Node and edge limits exclude the synthetic initial marker and its arrows.
    Witness transitions, including a liveness closure, take priority over context.
    """

    mode: Literal["auto", "graph", "witness", "projection"] = "auto"
    variables: tuple[str, ...] | None = None
    radius: int = 1
    max_nodes: int = 60
    max_edges: int = 150
    self_loops: bool = False
    direction: Literal["LR", "TB"] = "LR"
    format: Literal["state", "flow"] = "state"

    def __post_init__(self) -> None:
        if self.mode not in ("auto", "graph", "witness", "projection"):
            raise ValueError(f"unknown diagram mode: {self.mode!r}")
        if self.direction not in ("LR", "TB") or self.format not in ("state", "flow"):
            raise ValueError(
                "diagram direction must be LR or TB and format must be state or flow"
            )
        if self.radius < 0 or self.max_nodes < 1 or self.max_edges < 0:
            raise ValueError(
                "diagram radius and edge limit must be nonnegative and node limit positive"
            )
        if self.variables is not None and len(set(self.variables)) != len(
            self.variables
        ):
            raise ValueError("diagram variables must be distinct")


# Mermaid uses #NN; entities, not HTML entities, inside labels. In particular,
# user text cannot introduce a Mermaid directive, separator, or HTML tag.
_SPECIAL = re.compile(r"[^A-Za-z0-9 ,._()=+/-]")
_CONTROLS = re.compile(r"[\x00-\x1f\x7f-\x9f\u2028\u2029]")
_CONTROL_NAMES = {"\n": r"\n", "\r": r"\r", "\t": r"\t"}
# Mermaid's C4 detector searches the whole source for these names, not just its header.
_C4 = re.compile(r"C(?=4(?:Container|Component|Dynamic|Deployment))")
_PREFERRED = {"pc", "state", "status", "phase"}


def _label(text: str) -> str:
    text = _CONTROLS.sub(
        lambda m: _CONTROL_NAMES.get(m[0], f"\\u{ord(m[0]):04x}"), text
    )
    return _C4.sub("#67;", _SPECIAL.sub(lambda m: f"#{ord(m[0])};", text))


class _Lines:
    def __init__(self, view: View) -> None:
        self.flow = view.format == "flow"
        self.rows = (
            [f"flowchart {view.direction}"]
            if self.flow
            else ["stateDiagram-v2", f"  direction {view.direction}"]
        )
        self.has_start = False

    def note(self, text: str) -> None:
        self.rows.append(f"  %% {text}")

    def node(self, node: str, text: str) -> None:
        label = _label(text)
        self.rows.append(f'  {node}["{label}"]' if self.flow else f"  {node} : {label}")

    def root(self, node: str) -> None:
        if self.flow and not self.has_start:
            self.rows.append('  initial(("Initial"))')
            self.has_start = True
        origin = "initial" if self.flow else "[*]"
        self.rows.append(f"  {origin} --> {node}")

    def edge(self, src: str, dst: str, text: str) -> None:
        label = _label(text)
        self.rows.append(
            f'  {src} -->|"{label}"| {dst}'
            if self.flow
            else f"  {src} --> {dst} : {label}"
        )

    def failure(self, node: str) -> None:
        self.rows.extend(
            (
                "  classDef witnessError fill:#fee2e2,stroke:#b91c1c",
                f"  class {node} witnessError",
            )
        )

    def finish(self) -> str:
        return "\n".join(self.rows) + "\n"


def _selected_columns(graph: Graph, view: View) -> tuple[int, ...] | None:
    if view.variables is not None and view.mode != "graph":
        return tuple(graph.variables.index(name) for name in view.variables)
    if view.mode == "graph":
        return None
    if (
        view.mode != "projection"
        and graph.n_states <= view.max_nodes
        and graph.n_edges <= view.max_edges
    ):
        return None
    candidates = [
        i for i, col in enumerate(graph.columns) if 1 < len(col) < graph.n_states
    ]
    if not candidates:
        return () if view.mode == "projection" else None
    best = min(
        candidates,
        key=lambda i: (
            len(graph.columns[i]) > view.max_nodes,
            graph.variables[i].casefold() not in _PREFERRED,
            len(graph.columns[i]),
            i,
        ),
    )
    return (best,)


def _first_roots(states: Sequence[int], roots: Sequence[int]) -> Iterator[int]:
    seen = set(roots)
    yield from dict.fromkeys(roots)
    yield from (state for state in states if state not in seen)


def _state_label(graph: Graph, state: int, columns: tuple[int, ...] | None) -> str:
    if columns is None:
        columns = tuple(range(len(graph.variables)))
    return (
        ", ".join(
            f"{graph.variables[i]} = {fmt(graph.value(state, i))}" for i in columns
        )
        or "State"
    )


def _counted(text: str, count: int) -> str:
    return text if count == 1 else f"{text} [x{count}]"


def _render_graph(lines: _Lines, graph: Graph, view: View) -> None:
    columns = _selected_columns(graph, view)
    n_states = graph.n_states
    representative: Sequence[int] = range(n_states)
    states = representative
    if columns is not None:
        width = len(graph.variables)
        cells = graph.cells
        groups: dict[int | tuple[int, ...], int] = {}
        if len(columns) == 1:
            col = columns[0]
            representative = [
                groups.setdefault(cells[s * width + col], s) for s in states
            ]
        elif columns:
            representative = [
                groups.setdefault(tuple(cells[s * width + i] for i in columns), s)
                for s in states
            ]
        else:
            representative = [0] * n_states
            if n_states:
                groups[()] = 0
        states = list(groups.values())
        names = ", ".join(graph.variables[i] for i in columns) or "no variables"
        lines.note(
            f"Projected by {_label(names)}: {n_states} states to {len(states)} groups; {graph.n_edges} raw edges."
        )

    roots = dict.fromkeys(representative[s] for s in graph.initial)
    kept = set()
    for state in _first_roots(states, roots):
        if len(kept) == view.max_nodes:
            break
        kept.add(state)
        lines.node(f"s{state}", _state_label(graph, state, columns))
        if state in roots:
            lines.root(f"s{state}")

    # Keep counters for only the edges that are displayed. Counting occurrences
    # in the scan also gives exact coverage without retaining the whole quotient.
    edges: dict[tuple[int, int, int], int] = {}
    suppressed = 0
    displayed = 0
    for src, dst, act in zip(graph.src, graph.dst, graph.act):
        src, dst = representative[src], representative[dst]
        if not view.self_loops and src == dst:
            suppressed += 1
        elif src in kept and dst in kept:
            key = src, dst, act
            if key in edges or len(edges) < view.max_edges:
                edges[key] = edges.get(key, 0) + 1
                displayed += 1
    for (src, dst, act), count in edges.items():
        lines.edge(f"s{src}", f"s{dst}", _counted(graph.actions[act].label, count))
    total = graph.n_edges - suppressed
    if len(kept) < len(states) or displayed < total:
        lines.note(
            f"Truncated: {len(kept)}/{len(states)} nodes, {displayed}/{total} eligible raw edges displayed."
        )
    if suppressed:
        lines.note(f"Hidden self-loops: {suppressed} raw edges.")
    if not n_states:
        lines.note("No recorded states.")


def _neighbours(graph: Graph, seeds: set[int], radius: int) -> set[int]:
    selected = seeds.copy()
    frontier = seeds
    for _ in range(radius):
        if not frontier:
            break
        found = set()
        for src, dst in zip(graph.src, graph.dst):
            if src in frontier and dst not in selected:
                found.add(dst)
            if dst in frontier and src not in selected:
                found.add(src)
        frontier = found
        selected.update(found)
    return selected


def _render_witness(
    lines: _Lines,
    graph: Graph | None,
    trace: Sequence[Step],
    loop_to: int | None,
    stutters: bool,
    failed: str | None,
    view: View,
) -> None:
    if not trace:
        lines.note("No witness was recorded.")
        return
    length = min(len(trace), view.max_nodes, view.max_edges + 1)
    full = length == len(trace)
    closes = loop_to is not None or stutters
    draw_loop = full and closes and length - 1 < view.max_edges
    aliases: dict[int, str] = {}
    witness_edges = set()
    for i, step in enumerate(trace[:length]):
        node = f"w{i}"
        if (
            graph is not None
            and step.state_id is not None
            and 0 <= step.state_id < graph.n_states
        ):
            aliases.setdefault(step.state_id, node)
        text = (
            ", ".join(f"{name} = {fmt(v)}" for name, v in step.state.items()) or "State"
        )
        if failed and i == len(trace) - 1:
            text += " / Failed: " + failed
        lines.node(node, text)
        if i:
            action = step.action.label if step.action is not None else "Step"
            lines.edge(f"w{i - 1}", node, f"{i}. {action}")
            witness_edges.add((trace[i - 1].state_id, step.state_id, step.action))
        else:
            lines.root(node)
    if draw_loop:
        if stutters:
            lines.edge(f"w{length - 1}", f"w{length - 1}", f"{length}. Stutter")
        else:
            assert loop_to is not None
            src, dst = trace[-1].state_id, trace[loop_to].state_id
            actions = set()
            if graph is not None and src is not None and dst is not None:
                for s, d, act in zip(graph.src, graph.dst, graph.act):
                    if (s, d) == (src, dst):
                        actions.add(act)
                        if len(actions) > 1:
                            break
            label = "Loop"
            if len(actions) == 1:
                action = graph.actions[actions.pop()]
                label += " / " + action.label
                witness_edges.add((src, dst, action))
            lines.edge(f"w{length - 1}", f"w{loop_to}", f"{length}. {label}")
    if failed and full:
        lines.failure(f"w{length - 1}")
    if not full or (closes and not draw_loop):
        lines.note(
            f"Truncated witness: {length}/{len(trace)} steps; liveness closure "
            f"{'displayed' if draw_loop else 'omitted' if closes else 'not present'}."
        )

    if graph is None or view.radius == 0:
        return
    if not aliases:
        lines.note("No graph neighbourhood: witness states have no recorded graph IDs.")
        return
    nearby = _neighbours(graph, set(aliases), view.radius)
    extra = nearby - aliases.keys()
    roots = set(graph.initial)
    kept = set(aliases)
    capacity = len(aliases) + view.max_nodes - length
    for state in _first_roots(sorted(extra), sorted(extra & roots)):
        if len(kept) == capacity:
            break
        kept.add(state)
        aliases[state] = f"s{state}"
        lines.node(f"s{state}", _state_label(graph, state, None))
        if state in roots:
            lines.root(f"s{state}")
    budget = view.max_edges - length + 1 - int(draw_loop)
    edges: dict[tuple[int, int, int], int] = {}
    eligible = displayed = suppressed = 0
    for src, dst, act in zip(graph.src, graph.dst, graph.act):
        if (
            src not in nearby
            or dst not in nearby
            or (src, dst, graph.actions[act]) in witness_edges
        ):
            continue
        if src == dst and not view.self_loops:
            suppressed += 1
            continue
        eligible += 1
        if src in kept and dst in kept:
            key = src, dst, act
            if key in edges or len(edges) < budget:
                edges[key] = edges.get(key, 0) + 1
                displayed += 1
    for (src, dst, act), count in edges.items():
        lines.edge(
            aliases[src], aliases[dst], _counted(graph.actions[act].label, count)
        )
    if len(kept) < len(nearby) or displayed < eligible:
        lines.note(
            f"Truncated neighbourhood: {len(kept)}/{len(nearby)} graph nodes, "
            f"{displayed}/{eligible} eligible context raw edges displayed."
        )
    if suppressed:
        lines.note(f"Hidden neighbourhood self-loops: {suppressed} raw edges.")


def render(
    graph: Graph | None,
    *,
    trace: Sequence[Step] = (),
    loop_to: int | None = None,
    stutters: bool = False,
    failed: str | None = None,
    view: View | None = None,
) -> str:
    """Draw a graph or an ordered concrete trace without parsing TLA+ or DOT.

    A loop is drawn from the final step to ``loop_to``, a zero-based trace index.
    When a trace has no state IDs, its graph neighbourhood cannot be inferred.
    """
    if loop_to is not None and not 0 <= loop_to < len(trace):
        raise ValueError("loop_to must identify a step of the witness")
    view = view or View()
    lines = _Lines(view)
    if graph is not None:
        if not graph.complete:
            lines.note(
                f"Recorded graph is partial: {graph.n_states} states, {graph.n_edges} raw edges."
            )
        if graph.reduction is not None:
            lines.note(f"Recorded graph uses {_label(graph.reduction)} reduction.")
    if view.mode == "witness" or (view.mode == "auto" and trace):
        _render_witness(lines, graph, trace, loop_to, stutters, failed, view)
    elif graph is not None:
        _render_graph(lines, graph, view)
    else:
        lines.note("No graph was recorded.")
    return lines.finish()


def render_result(result: CheckResult) -> str:
    """Draw the default view of a check, preferring its witness if there is one."""
    failed = None if result.is_passed else result.property or result.status
    return render(
        result.graph,
        trace=result.trace,
        loop_to=result.loop_to,
        stutters=result.stutters,
        failed=failed,
    )

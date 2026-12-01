"""Check diagram semantics and compatibility with the actual Mermaid parser."""

import json
import os
import re
import shutil
import subprocess
from collections import Counter
from dataclasses import replace
from pathlib import Path

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

from everystate._data import Action, CheckResult, Graph, ModelValue, Step
from everystate.mermaid import View, render, render_result

HOSTILE = (
    "end",
    "C4Container",
    "C4Component",
    "C4Dynamic",
    "C4Deployment",
    "graph",
    "State diagram",
    "a: b; c",
    '[](){}|#"',
    "\n\r\t\x00\u2028",
    "日本語 😀",
    "<img src=x onerror=alert(1)>",
    '%%{init: {"securityLevel": "loose"}}%%',
    "#quot; &#34; &amp;",
)
EDGES = re.compile(r"^  s(\d+) --> s(\d+) : (A\d+)(?: #91;x(\d+)#93;)?$", re.MULTILINE)
ROOTS = re.compile(r"^  \[\*\] --> s(\d+)$", re.MULTILINE)


@st.composite
def graphs(draw):
    cells = draw(st.lists(st.integers(0, 3), min_size=1, max_size=14))
    size = len(cells)
    state = st.integers(0, size - 1)
    edges = draw(st.lists(st.tuples(state, state, st.integers(0, 2)), max_size=75))
    initial = draw(st.lists(state, unique=True))
    src, dst, act = zip(*edges) if edges else ((), (), ())
    return Graph(
        ("phase", "id"),
        (("wait", "work", "done", "retry"), tuple(range(size))),
        [v for i, cell in enumerate(cells) for v in (cell, i)],
        initial,
        [0] * size,
        list(src),
        list(dst),
        list(act),
        tuple(Action(f"A{i}") for i in range(3)),
    )


def _reference(graph):
    representative = {}
    for i in range(graph.n_states):
        representative.setdefault(graph.cells[2 * i], i)
    group = [representative[cell] for cell in graph.cells[::2]]
    edges = Counter(
        (group[s], group[d], f"A{a}")
        for s, d, a in zip(graph.src, graph.dst, graph.act)
    )
    return group, edges


@given(graphs(), st.integers(1, 5), st.integers(0, 12))
def test_quotient_retains_real_edges_counts_and_initial_states(
    graph, max_nodes, max_edges
):
    grouped, original = _reference(graph)
    view = View(
        mode="projection",
        variables=("phase",),
        self_loops=True,
        max_nodes=max_nodes,
        max_edges=max_edges,
    )
    diagram = render(graph, view=view)
    assert render(graph, view=view) == diagram
    groups = list(dict.fromkeys([grouped[i] for i in graph.initial] + grouped))
    kept = set(groups[:max_nodes])
    assert (
        set(map(int, ROOTS.findall(diagram)))
        == {grouped[i] for i in graph.initial} & kept
    )
    eligible = {
        key: count for key, count in original.items() if {key[0], key[1]} <= kept
    }
    expected = list(eligible.items())[:max_edges]
    actual = [
        ((int(src), int(dst), act), int(count or 1))
        for src, dst, act, count in EDGES.findall(diagram)
    ]
    assert actual == expected
    assert (
        f"Projected by phase: {graph.n_states} states to {len(groups)} groups; {graph.n_edges} raw edges."
        in diagram
    )
    shown = sum(n for _, n in actual)
    if len(kept) != len(groups) or shown != graph.n_edges:
        assert (
            f"Truncated: {len(kept)}/{len(groups)} nodes, {shown}/{graph.n_edges} eligible raw edges displayed."
            in diagram
        )
    else:
        assert "Truncated:" not in diagram


def _branch_graph():
    return Graph(
        ("state",),
        ((0, 1, 2, 3, 4),),
        [0, 1, 2, 3, 4],
        [0, 3],
        [0, 1, 2, 0, 3],
        [0, 1, 2, 3, 3],
        [1, 2, 1, 1, 4],
        [0, 1, 1, 2, 2],
        (Action("Start"), Action("Work"), Action("Context")),
        complete=False,
    )


def _trace(graph):
    return tuple(
        Step(graph.state(i), graph.actions[i - 1] if i else None, i) for i in range(3)
    )


def test_witness_is_ordered_and_keeps_context_within_limits():
    graph = _branch_graph()
    trace = _trace(graph)
    diagram = render(
        graph,
        trace=trace,
        loop_to=1,
        failed="EventuallyDone",
        view=View(max_nodes=4, max_edges=5),
    )
    arrows = [
        "w0 --> w1 : 1. Start",
        "w1 --> w2 : 2. Work",
        "w2 --> w1 : 3. Loop / Work",
        "s3 --> w1 : Context",
    ]
    assert [diagram.index(arrow) for arrow in arrows] == sorted(
        diagram.index(arrow) for arrow in arrows
    )
    assert "s4 : " not in diagram
    assert "[*] --> w0" in diagram and "[*] --> s3" in diagram
    assert "class w2 witnessError" in diagram
    assert "Recorded graph is partial: 5 states, 5 raw edges." in diagram
    wider = render(graph, trace=trace, stutters=True, view=View(radius=2))
    assert "w2 --> w2 : 3. Stutter" in wider
    assert "s3 --> s4 : Context" in wider
    bounded = render(
        graph,
        trace=trace,
        loop_to=1,
        failed="EventuallyDone",
        view=View(radius=2, max_nodes=2),
    )
    assert "Truncated witness: 2/3 steps; liveness closure omitted." in bounded
    assert "Truncated neighbourhood: 2/5 graph nodes" in bounded
    assert "class w1 witnessError" not in bounded


def test_render_result_chooses_witness_or_graph_and_keeps_stutter():
    graph = _branch_graph()
    verdict = CheckResult(
        "liveness",
        "EventuallyDone",
        None,
        6,
        5,
        0,
        3,
        True,
        None,
        False,
        _trace(graph),
        None,
        True,
        graph,
        1.0,
    )
    assert "w2 --> w2 : 3. Stutter" in render_result(verdict)
    passed = replace(
        verdict,
        status="ok",
        property=None,
        trace=(),
        stutters=False,
        graph=replace(graph, complete=True),
    )
    diagram = render_result(passed)
    assert diagram.startswith("stateDiagram-v2")
    assert "s0 --> s1 : Start" in diagram
    assert "witnessError" not in diagram


def test_auto_projects_by_a_phase_variable_and_reports_hidden_loops():
    graph = Graph(
        ("counter", "phase"),
        ((0, 1, 2), ("start", "done")),
        [0, 0, 1, 0, 1, 1, 2, 1],
        [0],
        [0, 1, 2, 3],
        [0, 1, 2],
        [1, 2, 3],
        [0, 0, 0],
        (Action("advance"),),
    )
    diagram = render(graph, view=View(max_nodes=2))
    assert "Projected by phase: 4 states to 2 groups; 3 raw edges." in diagram
    assert "Hidden self-loops: 2 raw edges." in diagram
    assert "s0 --> s2 : advance" in diagram


def test_projection_groups_by_value_ids_not_label_text():
    graph = Graph(
        ("value",),
        ((1, ModelValue("1")),),
        [0, 1],
        [0, 1],
        [0, 0],
        [0],
        [1],
        [0],
        (Action("A0"),),
    )
    diagram = render(graph, view=View(mode="projection", variables=("value",)))
    assert ROOTS.findall(diagram) == ["0", "1"]
    assert EDGES.findall(diagram) == [("0", "1", "A0", "")]
    assert "2 states to 2 groups" in diagram


@pytest.fixture(scope="session")
def mermaid_parser(tmp_path_factory):
    source = Path(__file__).parent / "js"
    js = tmp_path_factory.mktemp("mermaid")
    for name in ("package.json", "package-lock.json", "parse.mjs"):
        (js / name).write_bytes((source / name).read_bytes())
    env = {k: v for k, v in os.environ.items() if k != "NODE_OPTIONS"}
    subprocess.run(
        # Windows runs npm as npm.cmd, which only a resolved path starts.
        [shutil.which("npm") or "npm", "ci", "--ignore-scripts", "--no-audit", "--no-fund"],
        cwd=js,
        env=env,
        check=True,
        timeout=180,
    )

    def parse(diagrams, render_smoke):
        result = subprocess.run(
            [shutil.which("node") or "node", "parse.mjs"],
            check=False,
            cwd=js,
            env=env,
            input=json.dumps({"diagrams": diagrams, "renderSmoke": render_smoke}),
            capture_output=True,
            text=True,
            timeout=90,
        )
        assert result.returncode == 0, result.stderr or result.stdout
        assert json.loads(result.stdout) == {
            "count": len(diagrams),
            "rendered": len(render_smoke),
            "failures": [],
        }

    return parse


def test_official_mermaid_parser_on_batched_generated_diagrams(mermaid_parser):
    diagrams = []

    @settings(max_examples=150, deadline=None, derandomize=True)
    @given(
        graphs(),
        st.text(max_size=35),
        st.sampled_from(HOSTILE),
        st.integers(1, 5),
        st.integers(0, 12),
    )
    def collect(graph, text, hostile, max_nodes, max_edges):
        column = tuple(hostile + value + text for value in graph.columns[0])
        actions = tuple(
            Action(value, (("x", hostile),))
            for value in (hostile, text or "Next", "end")
        )
        graph = replace(graph, columns=(column, graph.columns[1]), actions=actions)
        witness = (
            Step(graph.state(0), None, 0),
            Step(graph.state(graph.n_states - 1), actions[0], graph.n_states - 1),
        )
        for fmt in ("state", "flow"):
            diagrams.append(
                render(
                    graph,
                    view=View(format=fmt, max_nodes=max_nodes, max_edges=max_edges),
                )
            )
            diagrams.append(
                render(
                    graph,
                    trace=witness,
                    loop_to=0,
                    failed=hostile,
                    view=View(format=fmt),
                )
            )

    collect()
    assert len(diagrams) == 600
    for fmt in ("state", "flow"):
        diagrams.extend(
            (
                render(None, view=View(format=fmt)),
                render(None, view=View(format=fmt, mode="witness")),
            )
        )
    label = "C4Component 日本語 😀 <img src=x onerror=alert(1)>"
    smoke = [
        render(None, trace=(Step({"smoke": label}, None),), view=View(format=fmt))
        for fmt in ("state", "flow")
    ]
    mermaid_parser(diagrams, smoke)

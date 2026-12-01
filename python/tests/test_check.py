"""The binding against the corpus (verdicts checked with TLC 2.19) and the data contract."""

import collections
import subprocess
import sys
import json
from pathlib import Path

import pytest

import everystate as es
from everystate import _native

CORPUS = Path(__file__).parent / "corpus"
MANIFEST = json.loads((CORPUS / "manifest.json").read_text())
CLI_VALUES = {d["case"]: d["everystate_cli"] for d in MANIFEST["disagreements"]}
CASES = sorted(p.name for p in CORPUS.iterdir() if p.is_dir())
SMALL = [
    c
    for c in CASES
    if json.loads((CORPUS / c / "expected.json").read_text())["size"] == "small"
]


def expected(case):
    ex = json.loads((CORPUS / case / "expected.json").read_text())
    ex.update(CLI_VALUES.get(case, {}))
    return ex


def run(case, **kw):
    ex = expected(case)
    return ex, es.check(
        CORPUS / case / ex["root"], config=CORPUS / case / ex["config"], **kw
    )


def canonical(graph):
    """The edges as (values, action, values): equal for two runs whatever their state ids."""
    key = [
        tuple(
            graph.columns[c][graph.cells[s * len(graph.variables) + c]]
            for c in range(len(graph.variables))
        )
        for s in range(graph.n_states)
    ]
    return collections.Counter(
        (key[s], graph.actions[a].label, key[d])
        for s, d, a in zip(graph.src, graph.dst, graph.act)
    )


@pytest.mark.parametrize("case", CASES)
def test_the_verdict_and_the_counters_are_those_of_the_oracle(case):
    ex, r = run(case)
    got = {
        k: getattr(r, k)
        for k in ("status", "property", "distinct", "generated", "queue", "depth")
    }
    assert got == {k: ex[k] for k in got}
    for k in ("vacuous", "stopped", "exhaustive", "loop_to", "stutters"):
        if k in ex:
            assert getattr(r, k) == ex[k], k
    if "min_trace_states" in ex:
        assert len(r.trace) >= ex["min_trace_states"]
    assert r.is_passed == (
        ex["status"] == "ok"
        and ex.get("exhaustive", True)
        and not ex.get("vacuous", False)
    )


@pytest.mark.parametrize("case", SMALL)
def test_the_graph_holds_every_state_and_the_trace_is_in_it(case):
    _, r = run(case, graph=True)
    g = r.graph
    nv = len(g.variables)
    assert g.n_states == r.distinct
    assert len(g.cells) == g.n_states * nv and len(g.depth) == g.n_states
    assert len(g.src) == len(g.dst) == len(g.act) == g.n_edges
    assert all(0 <= s < g.n_states for s in (*g.src, *g.dst, *g.initial))
    assert all(0 <= a < len(g.actions) for a in g.act)
    assert all(g.depth[i] == 1 for i in g.initial)
    assert max(g.depth, default=0) == r.depth
    assert all(0 <= c < len(g.columns[i % nv]) for i, c in enumerate(g.cells))
    for step in r.trace:
        if step.state_id is not None and step.state_id < g.n_states:
            assert g.state(step.state_id) == dict(step.state)


def test_the_graph_is_the_same_for_one_and_four_workers():
    _, one = run("RetryGridLarge", graph=True, workers=1)
    _, four = run("RetryGridLarge", graph=True, workers=4)
    assert (one.graph.n_states, one.graph.n_edges) == (251206, 735905)
    assert canonical(one.graph) == canonical(four.graph)


SPEC = """---- MODULE Pay ----
EXTENDS Naturals, TLC
CONSTANT Users
VARIABLES paid
Init == paid = [u \\in Users |-> 0]
Pay(u) == /\\ paid[u] < 2 /\\ paid' = [paid EXCEPT ![u] = @ + 1] /\\ PrintT(<<"pay", u>>)
Next == \\E u \\in Users : Pay(u)
AtMostOnce == \\A u \\in Users : paid[u] <= 1
===="""
CFG = "CONSTANT Users = {a, b}\nINIT Init\nNEXT Next\nINVARIANT AtMostOnce\n"


def test_a_spec_in_memory_gives_a_witness_with_typed_action_arguments():
    r = es.check("Pay", config=CFG, modules={"Pay": SPEC})
    assert (r.status, r.property) == ("invariant", "AtMostOnce")
    assert [s.action.label if s.action else None for s in r.trace] == [
        None,
        "Pay(a)",
        "Pay(a)",
    ]
    ((name, user),) = r.trace[1].action.args
    assert (name, user) == ("u", es.ModelValue("a"))
    assert r.trace[-1].state["paid"][es.ModelValue("a")] == 2
    assert any("pay" in line for line in r.output)


def test_a_parse_error_is_a_result_with_its_location():
    r = es.check(
        "Bad", config=CFG, modules={"Bad": "---- MODULE Bad ----\nInit == x = \n===="}
    )
    assert r.status == "setup-error"
    assert not r.is_passed and r.message


def test_a_panic_in_the_engine_does_not_break_the_next_check():
    with pytest.raises(RuntimeError, match="panicked"):
        _native._panic()
    assert es.check("Pay", config=CFG, modules={"Pay": SPEC}).property == "AtMostOnce"


def test_the_default_diagram_is_mermaid():
    r = es.check("Pay", config=CFG, modules={"Pay": SPEC})
    text = r.mermaid()
    assert text.startswith("stateDiagram-v2") and "Pay(a)" in text
    ok = es.check(
        "Pay",
        config=CFG.replace("INVARIANT AtMostOnce\n", ""),
        modules={"Pay": SPEC},
        graph=True,
        deadlock=False,
    )
    assert ok.is_passed and ok.mermaid().startswith("stateDiagram-v2")


def test_a_trace_error_gives_its_line():
    spec = "---- MODULE T ----\nVARIABLE x\nInit == x = 0\nNext == UNCHANGED x\n===="
    trace = [{"state": {"x": 0}}, {"state": {"y": 1}}]
    r = es.conform("T", trace, config="INIT Init\nNEXT Next\n", modules={"T": spec})
    assert (r.status, r.failed_line) == ("trace-error", 2)
    r = es.conform(
        "T",
        [{"state": {"x": 0}}, {"state": {"x": 1}}],
        config="INIT Init\nNEXT Next\n",
        modules={"T": spec},
    )
    assert (r.status, r.failed_line) == ("mismatch", 2)
    assert (
        es.conform("T", [], config="INIT Init\nNEXT Next\n", modules={"T": spec}).status
        == "trace-error"
    )


def test_a_quantified_liveness_property_keeps_its_name():
    spec = (
        "---- MODULE Q ----\nCONSTANT Jobs\nVARIABLE state\n"
        'Init == state = [j \\in Jobs |-> "pending"]\n'
        "Idle == UNCHANGED state\n"
        "Spec == Init /\\ [][Idle]_state\n"
        'Finishes == \\A j \\in Jobs : <>(state[j] = "done")\n===='
    )
    cfg = "SPECIFICATION Spec\nCONSTANT Jobs = {j1, j2}\nPROPERTY Finishes\n"
    r = es.check("Q", config=cfg, modules={"Q": spec}, deadlock=False)
    assert (r.status, r.property) == ("liveness", "Finishes")


def test_an_earlier_check_does_not_change_the_order_of_strings():
    # A new interpreter, so that no earlier check of this process has seen the strings.
    code = """
import everystate as es
first = ('---- MODULE First ----\\nVARIABLE y\\nInit == y = "zeta"\\n'
         'Next == y\\' = IF y = "zeta" THEN "alpha" ELSE "zeta"\\n====')
pick = ('---- MODULE Pick ----\\nVARIABLE x\\n'
        'Init == x = CHOOSE s \\\\in {"alpha", "zeta"} : TRUE\\n'
        'Next == UNCHANGED x\\nIsAlpha == x = "alpha"\\n====')
for workers in (1, 4):
    es.check("First", config="INIT Init\\nNEXT Next\\n", modules={"First": first}, workers=workers)
    r = es.check("Pick", config="INIT Init\\nNEXT Next\\nINVARIANT IsAlpha\\n",
                 modules={"Pick": pick}, workers=workers)
    print(r.status)
"""
    out = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True, check=True)
    assert out.stdout.split() == ["ok", "ok"]

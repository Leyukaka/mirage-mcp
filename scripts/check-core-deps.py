#!/usr/bin/env python3
"""Fail if mirage-core depends on a crate the domain is not allowed to use.

The walk starts at the path package ``mirage-core`` and follows every resolved
edge (normal, build, and dev). Other workspace members are not walked, so
``mirage-server`` may depend on axum.

Banned, including transitive crates:

* ``rmcp``, ``axum``, ``hyper``, ``tokio`` (any feature, which covers ``net``)
* names starting with ``rmcp-``, ``axum-``, ``hyper-``, ``tokio-``
* ``tracing-subscriber``

``tokio`` is banned outright. That is stricter than "tokio with the net
feature": a later edit cannot enable ``net`` by accident.

The script also rejects a ``build.rs`` or a ``proc-macro = true`` crate under
``crates/``. serde_derive and thiserror's derive are dependencies, not crates
of this repository.
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

EXACT = frozenset({"rmcp", "axum", "hyper", "tokio", "tracing-subscriber"})
PREFIXES = ("rmcp-", "axum-", "hyper-", "tokio-")


def normalize(name: str) -> str:
    return name.replace("_", "-")


def is_forbidden(name: str) -> bool:
    normalized = normalize(name)
    if normalized in EXACT:
        return True
    return any(normalized.startswith(prefix) for prefix in PREFIXES)


def dependency_names(metadata: dict) -> set[str]:
    packages = {pkg["id"]: pkg for pkg in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    roots = [
        pkg["id"]
        for pkg in metadata["packages"]
        if pkg["name"] == "mirage-core" and pkg.get("source") is None
    ]
    if len(roots) != 1:
        raise SystemExit(f"expected one path package mirage-core, found {len(roots)}")
    root = roots[0]

    seen: set[str] = set()
    stack = [root]
    while stack:
        pkg_id = stack.pop()
        if pkg_id in seen:
            continue
        seen.add(pkg_id)
        node = nodes.get(pkg_id)
        if node is None:
            raise SystemExit(f"resolve node missing for {pkg_id}")
        for dep in node.get("deps", []):
            stack.append(dep["pkg"])

    names = {packages[pkg_id]["name"] for pkg_id in seen if pkg_id != root}
    for dep in packages[root].get("dependencies", []):
        names.add(dep["name"])
    return names


def forbidden_in(names: set[str]) -> list[str]:
    return sorted(name for name in names if is_forbidden(name))


def workspace_layout() -> list[str]:
    problems: list[str] = []
    crates = ROOT / "crates"
    for path in crates.rglob("build.rs"):
        problems.append(f"build.rs is not allowed: {path.relative_to(ROOT)}")
    for path in crates.rglob("Cargo.toml"):
        for line in path.read_text(encoding="utf-8").splitlines():
            stripped = line.split("#", 1)[0].strip()
            if stripped.replace(" ", "") == "proc-macro=true":
                problems.append(f"proc-macro crate is not allowed: {path.relative_to(ROOT)}")
    toolchain = (ROOT / "rust-toolchain.toml").read_text(encoding="utf-8")
    dockerfile = (ROOT / "Dockerfile").read_text(encoding="utf-8")
    if 'channel = "1.100.1"' not in toolchain:
        problems.append('rust-toolchain.toml must pin channel = "1.100.1"')
    if "rust:1.100.1-trixie@sha256:" not in dockerfile:
        problems.append("Dockerfile must pin rust:1.100.1-trixie by digest")
    if "gcr.io/distroless/cc-debian13:nonroot@sha256:" not in dockerfile:
        problems.append("Dockerfile must pin distroless cc-debian13:nonroot by digest")
    return problems


def self_test() -> None:
    clean = {
        "packages": [
            {
                "name": "mirage-core",
                "id": "core",
                "source": None,
                "dependencies": [{"name": "serde"}],
            },
            {"name": "serde", "id": "serde", "source": "registry"},
            {"name": "mirage-server", "id": "server", "source": None, "dependencies": []},
            {"name": "axum", "id": "axum", "source": "registry", "dependencies": []},
        ],
        "resolve": {
            "nodes": [
                {"id": "core", "deps": [{"pkg": "serde"}]},
                {"id": "serde", "deps": []},
                {"id": "server", "deps": [{"pkg": "axum"}]},
                {"id": "axum", "deps": []},
            ]
        },
    }
    if forbidden_in(dependency_names(clean)):
        raise SystemExit("self-test: a server-only axum edge was blamed on mirage-core")

    leaked = {
        "packages": [
            {
                "name": "mirage-core",
                "id": "core",
                "source": None,
                "dependencies": [{"name": "helper"}],
            },
            {"name": "helper", "id": "helper", "source": "registry", "dependencies": []},
            {"name": "tokio", "id": "tokio", "source": "registry", "dependencies": []},
        ],
        "resolve": {
            "nodes": [
                {"id": "core", "deps": [{"pkg": "helper"}]},
                {"id": "helper", "deps": [{"pkg": "tokio"}]},
                {"id": "tokio", "deps": []},
            ]
        },
    }
    if forbidden_in(dependency_names(leaked)) != ["tokio"]:
        raise SystemExit("self-test: transitive tokio was not reported")

    direct = {
        "packages": [
            {
                "name": "mirage-core",
                "id": "core",
                "source": None,
                "dependencies": [{"name": "axum"}],
            }
        ],
        "resolve": {"nodes": [{"id": "core", "deps": []}]},
    }
    if "axum" not in forbidden_in(dependency_names(direct)):
        raise SystemExit("self-test: a declared axum dev-edge was ignored")

    for name in ("hyper-util", "hyper_util", "rmcp-macros", "tracing-subscriber"):
        if not is_forbidden(name):
            raise SystemExit(f"self-test: {name} should be forbidden")
    for name in ("http", "serde", "thiserror", "tracing", "tower"):
        if is_forbidden(name):
            raise SystemExit(f"self-test: {name} should be allowed")
    print("self-test: ok")


def main() -> int:
    if "--self-test" in sys.argv:
        self_test()
        return 0

    problems = workspace_layout()
    completed = subprocess.run(
        [
            "cargo",
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--all-features",
        ],
        cwd=ROOT,
        check=False,
        capture_output=True,
        text=True,
    )
    if completed.returncode != 0:
        sys.stderr.write(completed.stderr)
        return completed.returncode

    metadata = json.loads(completed.stdout)
    names = dependency_names(metadata)
    banned = forbidden_in(names)
    print("mirage-core dependencies:")
    for name in sorted(names):
        print(f"  {name}")
    if banned:
        problems.append("forbidden mirage-core dependencies: " + ", ".join(banned))
    if problems:
        for problem in problems:
            print(problem, file=sys.stderr)
        return 1
    print("core dependency check: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())

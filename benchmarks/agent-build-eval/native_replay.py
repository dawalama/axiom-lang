"""Build a reviewed Axiom module in isolation and run a trusted Rust trace driver."""

import json
from pathlib import Path
import subprocess
import tempfile


def execute_native(compiler, candidate, source, imports, driver):
    with tempfile.TemporaryDirectory() as folder:
        lib = Path(folder) / "lib"
        subprocess.run(
            [
                compiler,
                "build",
                candidate,
                "--profile=verified-release",
                "--target=rust-lib",
                "--out-dir",
                lib,
            ],
            check=True,
            stdout=subprocess.PIPE,
            timeout=120,
        )
        if source != candidate.read_text():
            raise ValueError("Source changed during replay")
        manifest = lib / "Cargo.toml"
        metadata = subprocess.check_output(
            [
                "cargo",
                "metadata",
                "--offline",
                "--no-deps",
                "--format-version=1",
                "--manifest-path",
                manifest,
            ],
            timeout=30,
        )
        (package,) = (
            p
            for p in json.loads(metadata)["packages"]
            if manifest.samefile(p["manifest_path"])
        )
        (name,) = (t["name"] for t in package["targets"] if "lib" in t["kind"])

        (lib / "src/main.rs").write_text(f"use {name}::{{{imports}}};\n" + driver)
        return subprocess.check_output(
            ["cargo", "run", "--offline", "--quiet", "--manifest-path", manifest],
            text=True,
            timeout=120,
        )

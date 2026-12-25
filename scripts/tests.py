#!/usr/bin/env python3
"""Runs every test program of a Rust workspace once, under coverage, and skips one that already passed as it stands.

usage: scripts/tests.py [--fresh] [--lcov <file>]

A program's key is the SHA-256 of the program, the workspace's programs it starts, the tracked files it reads, the
tools it calls, the toolchain and this script. A pass is kept under its key with the coverage it counted; a failure
never is. A process a program leaves running is stopped, and fails that program. Documentation tests run every time.
Cargo.toml declares what each program reads and starts, and a program it leaves out always runs:

  [workspace.metadata.tests]                # [package.metadata.tests] in a project of one crate
  "<package>/<target>" = { reads = ["docs", "assets/icons"], starts = ["sh", "bin:saga"] }

reads names files or folders from the project's root, or by an absolute path for one outside it, such as a font.
starts names tools on PATH, or bin:<name> for a program of this workspace.
threads is how many of its tests run at once for each core, 1 if left out. A program whose tests mostly wait for the
programs they start is done sooner with more; one that measures time on its own needs its cores to itself.

--fresh runs every program, passed or not. --lcov writes the coverage of every program, run now or before, to a file.
"""

import concurrent.futures
import contextlib
import fcntl
import functools
import hashlib
import json
import os
import pathlib
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = ROOT / "target" / "tests"
PASSED = TARGET / "passed"
KEPT = 8
LEAVE = 10  # seconds a test's own processes get to end after it


def output(*command):
    return subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout


@functools.cache
def digest(path):
    """A file's hash, taken once a run: each is read after the build and before any test starts, so none changes in between."""
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def building():
    """The environment every cargo call here shares, so none builds again what another built."""
    return {
        **os.environ,
        "CARGO_TARGET_DIR": str(TARGET),
        # Cargo calls this script in rustc's place for the workspace's own crates, and main hands the call on.
        "RUSTC_WORKSPACE_WRAPPER": str(pathlib.Path(__file__).resolve()),
        # A test names the file and line of its failure without debug info, which is most of a build's size.
        "CARGO_PROFILE_DEV_DEBUG": "0",
        "CARGO_PROFILE_TEST_DEBUG": "0",
        # A build script or a macro of the workspace counts its own lines too, and its counts belong to no test.
        "LLVM_PROFILE_FILE": "/dev/null",
    }


def build():
    """Builds the workspace's tests with coverage counted in its own crates alone, and lists what was built."""
    command = ["cargo", "test", "--workspace", "--no-run", "--message-format", "json-render-diagnostics"]
    built = subprocess.run(command, cwd=ROOT, env=building(), stdout=subprocess.PIPE, text=True)
    if built.returncode != 0:
        sys.exit(built.returncode)
    tests, programs, library = {}, {}, False
    for line in built.stdout.splitlines():
        message = json.loads(line)
        if message.get("reason") != "compiler-artifact":
            continue
        here = pathlib.Path(message["manifest_path"]).is_relative_to(ROOT)
        library = library or here and "lib" in message["target"]["kind"]
        if not message.get("executable"):
            continue
        folder, name = pathlib.Path(message["manifest_path"]).parent, message["target"]["name"]
        # Cargo's id ends in #<name>@<version>, or in #<version> alone when the folder has the package's name.
        named, _, _ = message["package_id"].rpartition("#")[2].rpartition("@")
        package = named or folder.name
        if message["profile"]["test"]:
            tests[f"{package}/{name}"] = (message["executable"], folder)
        else:
            programs[name] = (message["executable"], folder)
    return tests, programs, library


def files_of(label, name):
    """The files a declared path stands for: what git tracks or would track, or every file of a path outside the project."""
    if name.startswith("/"):
        outside = pathlib.Path(name)
        return sorted(str(path) for path in outside.rglob("*") if path.is_file()) if outside.is_dir() else [name]
    listed = output("git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", name)
    found = sorted(set(filter(None, listed.split("\0"))))
    if not found:
        sys.exit(f"Cargo.toml's metadata.tests: {label} reads {name}, which is no file of this project")
    return found


def key_of(label, program, folder, programs, declared, toolchain):
    parts = [toolchain, digest(__file__), label, digest(program)]
    parts += [f"{name} {digest(path)}" for name, (path, home) in sorted(programs.items()) if home == folder]
    for name in declared.get("starts", []):
        inside = name.removeprefix("bin:")
        path = programs[inside][0] if name != inside else shutil.which(name)
        parts.append(f"{name} {digest(path) if path else 'missing'}")
    for name in declared.get("reads", []):
        for path in files_of(label, name):
            parts.append(f"{path} {digest(ROOT / path) if (ROOT / path).is_file() else 'missing'}")
    return hashlib.sha256("\n".join(parts).encode()).hexdigest()


def libraries(folder):
    """The library path that lets a program find Rust's own libraries, which a proc-macro crate's tests load, as cargo test sets it."""
    name = "DYLD_FALLBACK_LIBRARY_PATH" if sys.platform == "darwin" else "LD_LIBRARY_PATH"
    return {name: os.pathsep.join(filter(None, [folder, os.environ.get(name)]))}


def cores():
    """The cores this script may use, as Rust's own tests count them, which taskset can make fewer than the machine has."""
    return len(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else os.cpu_count() or 1


def left_running(counts):
    """The processes a test program started that still run LEAVE seconds after it, each stopped. Where there is no /proc, none is seen."""
    mark, until = os.fsencode(counts), time.monotonic() + LEAVE
    while True:
        left = {}
        for process in pathlib.Path("/proc").glob("[0-9]*"):
            try:
                if mark in (process / "environ").read_bytes():
                    left[int(process.name)] = (process / "cmdline").read_bytes().replace(b"\0", b" ").decode(errors="replace").strip()
            except OSError:
                continue
        # One that has ended and waits for its parent has no command.
        left = {pid: command for pid, command in left.items() if command}
        if not left or time.monotonic() > until:
            break
        time.sleep(0.1)
    for pid in left:
        with contextlib.suppress(OSError):
            os.kill(pid, signal.SIGKILL)
    return sorted(set(left.values()))


def run(label, program, folder, kept, profdata, paths, per_core):
    """Runs one program and returns whether it passed, how long it took and what it printed."""
    # A program a test left running can still write its counts here, so what it adds waits for the next run's sweep.
    with tempfile.TemporaryDirectory(prefix="counts-", dir=TARGET, ignore_cleanup_errors=True) as counts:
        environment = {**os.environ, **paths, "CARGO_MANIFEST_DIR": str(folder), "LLVM_PROFILE_FILE": f"{counts}/%p-%m.profraw"}
        if per_core > 1:
            environment.setdefault("RUST_TEST_THREADS", str(per_core * cores()))
        started = time.monotonic()
        ran = subprocess.run([program], cwd=folder, env=environment, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        took = time.monotonic() - started
        left = left_running(counts)
        passed = ran.returncode == 0 and not left
        if passed:
            merge(profdata, sorted(pathlib.Path(counts).glob("*.profraw")), kept)
    text = ran.stdout.decode(errors="replace")
    return passed, took, text + "".join(f"left running, now stopped: {command}\n" for command in left)


def merge(profdata, counts, into):
    """Merges counts into one file, leaving out one a killed program cut short, so its lines read as never run."""
    into.parent.mkdir(parents=True, exist_ok=True)
    listed = into.with_suffix(".list")
    listed.write_text("".join(f"{path}\n" for path in counts))
    partial = into.with_suffix(".partial")
    command = [profdata, "merge", "-sparse", "-failure-mode=all", f"-input-files={listed}", "-o", partial]
    subprocess.run(command, check=True, stderr=subprocess.DEVNULL)
    listed.unlink()
    partial.replace(into)


def main():
    arguments = sys.argv[1:]
    if os.environ.get("RUSTC_WORKSPACE_WRAPPER") == str(pathlib.Path(__file__).resolve()):
        os.execvp(arguments[0], [*arguments, "-Cinstrument-coverage"])
    fresh = "--fresh" in arguments
    lcov = arguments[arguments.index("--lcov") + 1] if "--lcov" in arguments else None
    toolchain = output("rustc", "-vV")
    tools = next(pathlib.Path(output("rustc", "--print", "sysroot").strip()).glob("lib/rustlib/*/bin/llvm-profdata"), None)
    if tools is None:
        print("llvm-profdata is not installed: rustup component add llvm-tools", file=sys.stderr)
        return 2
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
    tables = [manifest.get(part, {}).get("metadata", {}).get("tests", {}) for part in ("workspace", "package")]
    declared = {**tables[1], **tables[0]}
    TARGET.mkdir(parents=True, exist_ok=True)
    # A second run waits, so neither replaces a program the other is running; the lock ends with this process.
    lock = open(TARGET / "lock", "w")
    fcntl.flock(lock, fcntl.LOCK_EX)
    for left in TARGET.glob("counts-*"):
        shutil.rmtree(left, ignore_errors=True)
    tests, programs, library = build()
    paths = libraries(output("rustc", "--print", "target-libdir").strip())
    for label in declared.keys() - tests.keys():
        print(f"Cargo.toml's metadata.tests names {label}, which is no test program", file=sys.stderr)
        return 2

    kept, waiting = {}, {}
    for label, (program, folder) in tests.items():
        key = key_of(label, program, folder, programs, declared.get(label, {}), toolchain)
        kept[label] = PASSED / label / f"{key}.profdata"
        if label in declared and not fresh and kept[label].exists():
            kept[label].touch()
            print(f"ok      {label} (cached)")
        else:
            waiting[label] = (program, folder)

    failed = False
    with concurrent.futures.ThreadPoolExecutor(max(1, len(waiting))) as pool:
        running = {pool.submit(run, label, *built, kept[label], tools, paths, declared.get(label, {}).get("threads", 1)): label for label, built in waiting.items()}
        for done in concurrent.futures.as_completed(running):
            passed, took, text = done.result()
            if not passed:
                failed = True
                print(text)
            print(f"{'ok' if passed else 'FAILED':7} {running[done]} {took:.1f}s", flush=True)
    for label in tests:
        older = sorted((PASSED / label).glob("*.profdata"), key=lambda path: path.stat().st_mtime, reverse=True)
        for path in older[KEPT:]:
            path.unlink()
    # A library's documentation tests are built as they run, so there is no program to keep a pass for.
    if library:
        failed = subprocess.run(["cargo", "test", "--workspace", "--doc", "--quiet"], cwd=ROOT, env=building()).returncode != 0 or failed
    if failed:
        return 1

    if lcov:
        merged = TARGET / "all.profdata"
        merge(tools, sorted(kept.values()), merged)
        objects = [path for path, _ in [*tests.values(), *programs.values()]]
        # The report holds the source of the workspace alone: not its tests, a dependency's code or Rust's own.
        inside = re.escape(str(ROOT))
        left_out = f"^{inside}/(.*/)?tests/|^{inside}/target/|/\\.cargo/|/\\.rustup/|^/rustc/"
        command = [tools.with_name("llvm-cov"), "export", "-format=lcov", f"-instr-profile={merged}"]
        command += [f"-ignore-filename-regex={left_out}", objects[0]]
        command += [part for path in objects[1:] for part in ("-object", path)]
        with open(lcov, "w") as file:
            subprocess.run(command, check=True, stdout=file)
    return 0


if __name__ == "__main__":
    sys.exit(main())

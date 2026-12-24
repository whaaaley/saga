#!/usr/bin/env python3
# Compares saga with the runners closest to it, each given the same work: plain command steps, so no model is called and only the runner is measured.
# usage: scripts/compare.py get|bench|table <folder>
#   get    puts saga's release build and the pinned release of each other tool into the folder; it needs gh, uv, git and cargo
#   bench  runs twenty steps in each and writes results.json, results-time.svg and results-memory.svg
#   table  tries what the README says of each tool and prints the runners' table, then what goose and saga each did with a failed check
# Every tool runs with its own home folder inside <folder>, no model key and its usage reports turned off.
import ctypes, http.server, json, os, platform, shutil, signal, statistics, subprocess, sys, tempfile, threading, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VERSIONS = {"conductor": "v0.1.57", "archon": "v0.20.2", "fabro": "v0.254.0"}
TOOLS = ["saga", *VERSIONS]
# Goose is an agent, so it is tried apart from the runners, against a stand-in model that always answers "done".
GOOSE = "v1.64.0"
GOOSE_SHA = "a0a1f491f9adf74ed78ba81c0b75465aac3d7ff41dade4ff38c818336ad36b00"
STEPS = 20
RUNS = int(os.environ.get("BENCH_RUNS", "10"))
TOKEN = "fabro_dev_" + "0123456789abcdef" * 4


def main():
    if len(sys.argv) != 3 or sys.argv[1] not in ("get", "bench", "table"):
        sys.exit("usage: scripts/compare.py get|bench|table <folder>")
    folder = Path(sys.argv[2]).resolve()
    if sys.argv[1] == "get":
        return get(folder)
    # A program that puts itself in the background becomes this script's child, so its memory counts and it is stopped at the end.
    ctypes.CDLL(None).prctl(36, 1)
    try:
        return bench(folder) if sys.argv[1] == "bench" else table(folder)
    finally:
        for pid in below(os.getpid()):
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass


def get(folder):
    folder.mkdir(parents=True, exist_ok=True)
    version = subprocess.run(["git", "describe", "--tags"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip().removeprefix("v")
    subprocess.run(["cargo", "build", "--release", "--locked", "-p", "saga"], cwd=ROOT, env=os.environ | {"SAGA_VERSION": version, "CARGO_TARGET_DIR": str(folder / "target")}, check=True)
    shutil.copy2(folder / "target/release/saga", folder / "saga")

    release = ["gh", "release", "download", "--clobber", "--dir", str(folder)]
    subprocess.run([*release, VERSIONS["archon"], "-R", "coleam00/Archon", "-p", "archon-linux-x64", "-p", "checksums.txt"], check=True)
    subprocess.run("grep ' archon-linux-x64$' checksums.txt | sha256sum -c", cwd=folder, shell=True, check=True)
    (folder / "archon-linux-x64").rename(folder / "archon")
    (folder / "archon").chmod(0o755)

    name = "fabro-x86_64-unknown-linux-gnu"
    subprocess.run([*release, VERSIONS["fabro"], "-R", "fabro-sh/fabro", "-p", f"{name}.tar.gz*"], check=True)
    subprocess.run(f"sha256sum -c {name}.tar.gz.sha256 && tar -xzf {name}.tar.gz && mv -f {name}/fabro fabro", cwd=folder, shell=True, check=True)

    goose = "goose-x86_64-unknown-linux-gnu.tar.gz"
    subprocess.run([*release, GOOSE, "-R", "aaif-goose/goose", "-p", goose], check=True)
    subprocess.run(f"echo '{GOOSE_SHA}  {goose}' | sha256sum -c && tar -xzf {goose} ./goose", cwd=folder, shell=True, check=True)

    subprocess.run(["uv", "venv", "--clear", str(folder / "python")], check=True)
    subprocess.run(["uv", "pip", "install", "--python", str(folder / "python/bin/python"), f"git+https://github.com/microsoft/conductor@{VERSIONS['conductor']}"], check=True)
    (folder / "conductor").unlink(missing_ok=True)
    (folder / "conductor").symlink_to(folder / "python/bin/conductor")


class Project:
    """A scratch project each tool runs its own workflow file in, with a home folder no other run shares."""

    def __init__(self, folder, name):
        self.folder, self.name, self.path = folder, name, folder / name
        home = folder / f"{name}-home"
        for old in (self.path, home):
            shutil.rmtree(old, ignore_errors=True)
        (self.path / "sagas").mkdir(parents=True)
        (self.path / ".archon/workflows").mkdir(parents=True)
        (home / ".fabro/storage").mkdir(parents=True)
        self.home = home
        self.env = {"HOME": str(home), "USER": "compare", "PATH": f"{folder}:/usr/bin:/bin", "LANG": "C.UTF-8", "DO_NOT_TRACK": "1", "ARCHON_TELEMETRY_DISABLED": "1", "FABRO_TELEMETRY": "off"}
        self.env |= {"FABRO_NO_UPGRADE_CHECK": "1", "SESSION_SECRET": "0123456789abcdef" * 4, "FABRO_DEV_TOKEN": TOKEN}
        self.log = self.path / "log"
        # A socket's path may hold 108 bytes at most, so it gets a short folder of its own.
        self.sockets = tempfile.TemporaryDirectory()

    def ready(self):
        self.sh("git init -q -b main && git add -A && git -c user.name=t -c user.email=t@example.com commit -qm 'chore: start'")
        # Fabro rewinds a run only in a repository with an origin, here a bare one beside the project.
        origin = "https://github.com/example/compared.git"
        self.sh(f"git init -q --bare '{self.home}/origin.git' && git config url.'{self.home}/origin.git'.insteadOf {origin} && git remote add origin {origin} && git push -q origin main")
        self.sh(f"archon project add --path . --name {self.name}")
        # Fabro needs a server, so its best case is one that already runs; the server's memory counts as Fabro's.
        (self.home / ".fabro/settings.toml").write_text(f'_version = 1\n[server.listen]\ntype = "unix"\npath = "{self.sockets.name}/f.sock"\n[server.auth]\nmethods = ["dev-token"]\n[server.sandbox.providers.local]\nenabled = true\n')
        token = self.home / ".fabro/storage/server.dev-token"
        token.write_text(TOKEN)
        token.chmod(0o600)
        self.sh("fabro server start --no-web")

    def sh(self, command, check=True):
        done = subprocess.run(command, shell=True, cwd=self.path, env=self.env, stdin=subprocess.DEVNULL, capture_output=True, text=True)
        if check and done.returncode:
            sys.exit(f"compare: `{command}` failed\n{done.stdout}{done.stderr}")
        return done

    def lines(self):
        return self.log.read_text().split() if self.log.exists() else []


def write_chain(project, name, commands):
    """Writes the same steps, one after another, as each tool's own workflow file."""
    ids = [f"s{number}" for number in range(1, len(commands) + 1)]
    pairs = list(zip(ids, commands))
    path = project.path
    (path / f"sagas/{name}.toml").write_text(f'version = 1\nname = "{name}"\n' + "".join(f'\n[[step]]\nprompt = "{step}"\ncheck = {{ gate = "command_succeed", run = {json.dumps(run)} }}\n' for step, run in pairs))
    nodes = "".join(f"  - {{id: {step}, depends_on: [{ids[at - 1] if at else ''}], bash: {json.dumps(run)}}}\n" for at, (step, run) in enumerate(pairs))
    (path / f".archon/workflows/{name}.yaml").write_text(f"name: {name}\ndescription: d\nmutates_checkout: false\nnodes:\n{nodes}")
    after = [*ids[1:], "$end"]
    agents = "".join(f"  - {{name: {step}, type: script, command: sh, args: ['-c', {json.dumps(run)}], routes: [{{to: {then}, when: '{{{{ {step}.output.exit_code == 0 }}}}'}}]}}\n" for (step, run), then in zip(pairs, after))
    (path / f"{name}.conductor.yaml").write_text(f"workflow: {{name: {name}, description: d, version: '1.0.0', entry_point: s1, limits: {{max_iterations: 100}}}}\nagents:\n{agents}")
    write_fabro(project, name, pairs, "start -> " + " -> ".join(ids) + " -> exit")


def write_fabro(project, name, pairs, edges, extra=""):
    nodes = "\n".join(f"{step} [shape=parallelogram, script={json.dumps(run)}]" for step, run in pairs)
    (project.path / f"{name}.fabro").write_text(f'digraph D {{\ngraph [goal="g"]\nstart [shape=Mdiamond]\nexit [shape=Msquare]\n{nodes}\n{extra}\n{edges}\n}}\n')


def start(project, tool, name):
    """The command that runs a workflow from its start to where it stops."""
    if tool == "saga":
        # Accept is the user's press, given here for a scratch project of this script's own.
        return f"id=$(saga start --force {name} | sed -n 's/^id: //p') && saga accept --id $id && saga go --saga {name}"
    if tool == "conductor":
        return f"conductor --silent run {name}.conductor.yaml"
    if tool == "archon":
        return f"archon workflow run --workflow {name} --project {project.name} --no-worktree --message go"
    return f"fabro run --environment local {name}.fabro"


def children_of():
    found = {}
    for entry in os.listdir("/proc"):
        if entry.isdigit():
            try:
                stat = Path(f"/proc/{entry}/stat").read_text()
            except OSError:
                continue
            state, parent = stat.rsplit(")", 1)[1].split()[:2]
            if state != "Z":
                found.setdefault(int(parent), []).append(int(entry))
    return found


def below(pid):
    children, found, waiting = children_of(), [], [pid]
    while waiting:
        for child in children.get(waiting.pop(), []):
            found.append(child)
            waiting.append(child)
    return found


def memory_of(pids):
    """Memory in KiB, a page shared by several processes counted once between them."""
    total = 0
    for pid in pids:
        try:
            rollup = Path(f"/proc/{pid}/smaps_rollup").read_text()
        except OSError:
            continue
        total += next((int(line.split()[1]) for line in rollup.splitlines() if line.startswith("Pss:")), 0)
    return total


def bench(folder):
    load = os.getloadavg()[0]
    if load > 1.5 and os.environ.get("BENCH_ANY_LOAD") != "1":
        sys.exit(f"compare: the load is {load:.2f}, above 1.5, so times would mislead; wait, or set BENCH_ANY_LOAD=1")
    project = Project(folder, "bench")
    # Each step fails unless every step before it ran once, so a run that skips or repeats one is caught.
    write_chain(project, "chain", [f"touch {project.log}; test $(wc -l < {project.log}) -eq {number} && echo {number} >> {project.log}" for number in range(STEPS)])
    project.ready()
    times, peaks = {tool: [] for tool in TOOLS}, {tool: [] for tool in TOOLS}

    def once(tool, sampled):
        project.log.unlink(missing_ok=True)
        # Fabro's server and the workers it keeps count for Fabro, and never for the tool that runs after it.
        before = [] if tool == "fabro" else below(os.getpid())
        began = time.perf_counter()
        run = subprocess.Popen(start(project, tool, "chain"), shell=True, cwd=project.path, env=project.env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        peak = 0
        while sampled and run.poll() is None:
            peak = max(peak, memory_of(pid for pid in below(os.getpid()) if pid not in before))
            time.sleep(0.002)
        _, error = run.communicate()
        took = (time.perf_counter() - began) * 1000
        if run.returncode or project.lines() != [str(number) for number in range(STEPS)]:
            sys.exit(f"compare: {tool} did not finish its steps\n{error.decode()}")
        return peak / 1024 if sampled else took

    for tool in TOOLS:
        once(tool, False)
    for number in range(RUNS):
        for tool in TOOLS[number % len(TOOLS):] + TOOLS[: number % len(TOOLS)]:
            times[tool].append(once(tool, False))
    for _ in range(max(3, RUNS // 3)):
        for tool in TOOLS:
            peaks[tool].append(once(tool, True))

    version = {"saga": project.sh("saga --version").stdout.split()[-1]} | VERSIONS
    spread = lambda values: {"min": round(min(values), 3), "median": round(statistics.median(values), 3), "max": round(max(values), 3)}
    rows = [{"tool": tool, "version": version[tool], "time": spread(times[tool]), "memory": spread(peaks[tool])} for tool in TOOLS]
    (ROOT / "results.json").write_text(json.dumps({"arch": platform.machine(), "load": f"{load:.2f}", "platform": "linux", "processors": os.cpu_count(), "rows": rows, "runs": RUNS, "steps": STEPS}, indent=2) + "\n")
    chart("results-time.svg", f"Time to run {STEPS} command steps, median", rows, "time", lambda value: f"{value:,.0f} ms")
    chart("results-memory.svg", f"Peak memory while running {STEPS} command steps, median", rows, "memory", lambda value: f"{value:,.1f} MiB")
    for row in rows:
        print(f"{row['tool']:10} {row['version']:22} {row['time']['median']:9.1f} ms {row['memory']['median']:8.1f} MiB")


def chart(file, title, rows, measure, shown):
    most = max(row[measure]["median"] for row in rows)
    style = ".label, .value, .title { font: 13px ui-sans-serif, system-ui, sans-serif; fill: #6e7781 } .title { font-size: 14px; font-weight: 600 } .value { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 12px } .theirs { fill: #8c959f; fill-opacity: 0.6 } .ours { fill: #2f81f7 }"
    drawn = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 720 {28 + 22 * len(rows)}" role="img" aria-label="{title}: ' + ", ".join(f"{row['tool']} {shown(row[measure]['median'])}" for row in rows) + '">', f"<style>{style}</style>", f'<text x="0" y="16" class="title">{title}</text>']
    for number, row in enumerate(rows):
        y, width = 44 + 22 * number, max(2, 440 * row[measure]["median"] / most)
        drawn.append(f'<text x="0" y="{y}" class="label">{row["tool"]} {row["version"].split("-g")[0]}</text>')
        drawn.append(f'<rect x="150" y="{y - 11}" width="{width:.1f}" height="14" rx="3" class="{"theirs" if number else "ours"}"/>')
        drawn.append(f'<text x="720" y="{y}" text-anchor="end" class="value">{shown(row[measure]["median"])}</text>')
    (ROOT / file).write_text("\n".join([*drawn, "</svg>"]) + "\n")


class StandIn(http.server.BaseHTTPRequestHandler):
    """Speaks just enough of a model's API for goose to finish a session, and counts the sessions."""

    calls = 0

    def log_message(self, *_):
        pass

    def do_POST(self):
        StandIn.calls += 1
        self.rfile.read(int(self.headers["Content-Length"]))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for delta, finish in (({"role": "assistant", "content": "done"}, None), ({}, "stop")):
            chunk = {"id": "1", "object": "chat.completion.chunk", "created": 1, "model": "stand-in", "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}
            self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
        self.wfile.write(b"data: [DONE]\n\n")


def goose_table(folder):
    """Gives goose and saga one check that fails, then the same check once the work is fixed."""
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), StandIn)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    project = Project(folder, "goosed")
    fixed, tries = project.path / "fixed", project.path / "tries"
    check = f"echo tried >> {tries}; test -f {fixed}"
    recipe = {"version": "1.0.0", "title": "fix", "description": "d", "instructions": "Say done.", "prompt": "Go.", "retry": {"max_retries": 2, "checks": [{"type": "shell", "command": check}]}}
    (project.path / "fix.yaml").write_text(json.dumps(recipe))
    write_chain(project, "fix", [check])
    project.env |= {"OPENAI_HOST": f"http://127.0.0.1:{server.server_port}", "OPENAI_API_KEY": "none", "GOOSE_PROVIDER": "openai", "GOOSE_MODEL": "stand-in", "GOOSE_DISABLE_KEYRING": "1", "GOOSE_TELEMETRY_ENABLED": "false"}
    project.ready()
    count = lambda: len(tries.read_text().splitlines()) if tries.exists() else 0

    run = "goose run --no-session --no-profile --recipe fix.yaml"
    failed = project.sh(run, check=False)
    sessions, checks = StandIn.calls, count()
    if (failed.returncode, sessions, checks) != (1, 3, 3):
        sys.exit(f"compare: goose did something new with a failed check: exit {failed.returncode}, {sessions} sessions, {checks} checks\n{failed.stdout}{failed.stderr}")
    tries.unlink()
    project.sh(start(project, "saga", "fix"), check=False)
    if count() != 1 or StandIn.calls != sessions:
        sys.exit(f"compare: saga ran a failed check {count()} times, not once")
    print(f"\nWith a check that fails, goose ran {sessions} sessions and gave up; saga ran the check once and stopped at the step.")

    fixed.touch()
    passed = project.sh(run, check=False).returncode, project.sh("saga go --saga fix", check=False)
    if passed[0] != 0 or "complete" not in passed[1].stdout:
        sys.exit(f"compare: a check that passes did not end both\n{passed}")
    print("Once the check passes, both end.")


def table(folder):
    project = Project(folder, "tried")
    log, fixed = project.log, project.path / "fixed"
    say = lambda word: f"echo {word} >> {log}"
    write_chain(project, "fix", [say("a"), f"test -f {fixed} && {say('b')}", say("c")])
    write_fabro(project, "routed", [("s1", say("a")), ("s2", f"test -f {fixed} && {say('b')}"), ("s3", say("c"))], 'start -> s1 -> s2\ns2 -> s3 [condition="outcome=succeeded"]\ns2 -> exit\ns3 -> exit')

    slow = [f"{say(word + '-in')}; sleep 1; {say(word + '-out')}" for word in "ab"]
    write_chain(project, "side", slow)
    (project.path / ".archon/workflows/side.yaml").write_text("name: side\ndescription: d\nmutates_checkout: false\nnodes:\n" + "".join(f"  - {{id: s{number}, bash: {json.dumps(run)}}}\n" for number, run in enumerate(slow)))
    (project.path / "side.conductor.yaml").write_text("workflow: {name: side, description: d, version: '1.0.0', entry_point: g}\nparallel:\n  - {name: g, agents: [s0, s1], routes: [{to: $end}]}\nagents:\n" + "".join(f"  - {{name: s{number}, type: script, command: sh, args: ['-c', {json.dumps(run)}]}}\n" for number, run in enumerate(slow)))
    write_fabro(project, "side", [("a", slow[0]), ("b", slow[1])], "start -> f\nf -> a\nf -> b\na -> m\nb -> m\nm -> exit", "f [shape=component]\nm [shape=tripleoctagon]")

    pick = [("s1", "false"), ("yes", say("yes")), ("no", say("no"))]
    (project.path / "sagas/pick.toml").write_text('version = 1\nname = "pick"\n\n[[step]]\nprompt = "yes"\nwhen = "s1 passed"\ncheck = { gate = "command_succeed", run = "true" }\n')
    (project.path / ".archon/workflows/pick.yaml").write_text(f"name: pick\ndescription: d\nmutates_checkout: false\nnodes:\n  - {{id: s1, bash: 'echo x'}}\n  - {{id: yes_, depends_on: [s1], when: \"$s1.output == 'y'\", bash: {json.dumps(pick[1][1])}}}\n  - {{id: no_, depends_on: [s1], when: \"$s1.output == 'x'\", bash: {json.dumps(pick[2][1])}}}\n")
    (project.path / "pick.conductor.yaml").write_text("workflow: {name: pick, description: d, version: '1.0.0', entry_point: s1}\nagents:\n  - {name: s1, type: script, command: 'false', routes: [{to: yes_, when: '{{ s1.output.exit_code == 0 }}'}, {to: no_}]}\n" + "".join(f"  - {{name: {word}_, type: script, command: sh, args: ['-c', {json.dumps(run)}], routes: [{{to: $end}}]}}\n" for word, run in pick[1:]))
    write_fabro(project, "pick", pick, 'start -> s1\ns1 -> yes [condition="outcome=succeeded"]\ns1 -> no\nyes -> exit\nno -> exit')

    (project.path / "sagas/ask.toml").write_text('version = 1\nname = "ask"\n\n[[step]]\nprompt = "ok?"\ncheck = { gate = "user_review" }\n')
    (project.path / ".archon/workflows/ask.yaml").write_text("name: ask\ndescription: d\nmutates_checkout: false\nnodes:\n  - {id: q, wait: {attention: 'ok?', form: approval}}\n")
    (project.path / "ask.conductor.yaml").write_text("workflow: {name: ask, description: d, version: '1.0.0', entry_point: q}\nagents:\n  - {name: q, type: human_gate, prompt: 'ok?', options: [{label: Yes, value: 'yes', route: $end}]}\n")
    write_fabro(project, "ask", [], 'start -> q\nq -> exit [label="[A] Approve"]', 'q [shape=hexagon, label="ok?"]')
    project.ready()
    server = below(os.getpid())

    # What a tool prints when it has no such feature. Any other run that starts no step is a mistake in the trial, never a "no".
    refusals = {("saga", "pick"): "when", ("conductor", "side"): "cannot execute in a parallel group"}

    def run(tool, name):
        log.write_text("")
        done = project.sh(start(project, tool, name), check=False)
        said = " ".join((done.stdout + done.stderr).replace("│", " ").split())
        if not project.lines() and refusals.get((tool, name), "\0") not in said:
            sys.exit(f"compare: {tool} ran no step of {name}\n{done.stdout}{done.stderr}")
        return done

    def stops(tool):
        fixed.unlink(missing_ok=True)
        run(tool, "fix")
        if project.lines() == ["a"]:
            return "yes"
        run(tool, "routed")
        return "only when the workflow routes around it" if project.lines() == ["a"] else "no"

    def takes_up(tool):
        fixed.unlink(missing_ok=True)
        done = run(tool, "routed" if tool == "fabro" else "fix")
        fixed.touch()
        if tool == "saga":
            project.sh("saga go --saga fix", check=False)
        elif tool == "conductor":
            project.sh("conductor --silent resume fix.conductor.yaml", check=False)
        elif tool == "archon":
            runs = json.loads(project.sh("archon workflow runs --json").stdout)
            newest = (runs["runs"] if isinstance(runs, dict) else runs)[0]["id"]
            project.sh(f"archon workflow resume --run {newest}")
        else:
            ran = next(line.split()[1] for line in (done.stdout + done.stderr).splitlines() if line.startswith("Run:"))
            # A run that ended is taken up by rewinding it, as Fabro's checkpoints page says.
            rewound = project.sh(f"fabro rewind {ran} s2", check=False)
            if "has no git_commit_sha" in rewound.stderr:
                return "not in its local sandbox"
            sys.exit(f"compare: fabro rewind said something new, so try the row again by hand\n{rewound.stdout}{rewound.stderr}")
        for _ in range(100):
            if project.lines() == ["a", "b", "c"]:
                return "yes"
            time.sleep(0.1)
        return "no"

    def side_by_side(tool):
        run(tool, "side")
        lines = project.lines()
        return "yes" if len(lines) == 4 and all(line.endswith("-in") for line in lines[:2]) else "no"

    def picks(tool):
        run(tool, "pick")
        return "yes" if project.lines() == ["no"] else "no"

    def waits_alone(tool):
        log.write_text("")
        if tool == "fabro":
            # Its question is held by its server, so the trial stops the server and looks at what became of the run.
            ran = project.sh(f"fabro run -d --environment local ask.fabro").stdout.split()[-1]
            time.sleep(3)
            if "human_input_required" not in project.sh(f"fabro inspect {ran}").stdout:
                sys.exit("compare: fabro never asked")
            project.sh("fabro server stop")
            project.sh("fabro server start --no-web")
            time.sleep(3)
            status = json.dumps(json.loads(project.sh(f"fabro inspect --json {ran}").stdout))
            return "no" if '"failed"' in status and '"terminated"' in status else "yes"
        asked = subprocess.Popen(start(project, tool, "ask"), shell=True, cwd=project.path, env=project.env, stdin=subprocess.DEVNULL if tool == "saga" else subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        time.sleep(8)
        ended = asked.poll() is not None
        os.set_blocking(asked.stdout.fileno(), False)
        said = (asked.stdout.read() or b"").decode()
        if "ok?" not in said:
            sys.exit(f"compare: {tool} never asked\n{said}")
        left = [pid for pid in below(os.getpid()) if pid not in server]
        if not ended:
            asked.kill()
        for pid in left:
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        return "yes" if ended and not left else "no"

    names = {"saga": "saga", "conductor": "Conductor", "archon": "Archon", "fabro": "Fabro"}
    print("| | " + " | ".join(names[tool] for tool in TOOLS) + " |\n| --- |" + " --- |" * len(TOOLS))
    trials = {
        "Stops when a command step fails": stops,
        "Takes up again at the step that failed": takes_up,
        "Waits for your approval with nothing left running": waits_alone,
        "Runs command steps side by side": side_by_side,
        "Picks the next step by the last one's result": picks,
    }
    for label, trial in trials.items():
        print(f"| {label} | " + " | ".join(trial(tool) for tool in TOOLS) + " |", flush=True)
    goose_table(folder)


if __name__ == "__main__":
    main()

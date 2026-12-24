#!/usr/bin/env python3
"""Opens saga-window.exe on Windows with saga inside WSL and checks what only that pair can show.

usage: python scripts/ci/windows.py <saga-window.exe> <the Linux saga> <folder for the screenshots>

Run it on Windows with one WSL distribution installed. It changes that distribution, so run it only on a machine made for the check.
Inside WSL a wrapper named saga writes down each command the window runs, which is how the check sees that a project was read.
"""

import pathlib
import subprocess
import sys
import time

PATIENCE = 90
CALLS = "/tmp/saga-calls"
SOCKET = "/run/user/0/saga-window-windows.sock"

PREPARE = r"""
set -eu
mkdir -p /run/user/0
chmod 700 /run/user/0
chmod +x /opt/saga/saga
mkdir -p "$HOME/bin of mine"
cat > "$HOME/bin of mine/saga" <<'END'
#!/bin/sh
printf '%s|%s|%s\n' "$PWD" "${SAGA_WINDOW:-}" "$*" >> /tmp/saga-calls
exec /opt/saga/saga "$@"
END
chmod +x "$HOME/bin of mine/saga"
cat >> "$HOME/.profile" <<'END'
echo "Welcome back"
export XDG_RUNTIME_DIR=/run/user/0
PATH="$HOME/bin of mine:$PATH"
END
mkdir -p "$HOME/.config/saga"
printf '[saga-window]\nshortcuts_on_start = false\n' > "$HOME/.config/saga/config.toml"
: > /tmp/saga-calls
for name in one two; do
  mkdir -p "$HOME/my work/$name/sagas"
  cd "$HOME/my work/$name"
  cat > "sagas/$name.toml" <<END
version = 1
name = "Saga $name"

[[step]]
prompt = "Write the first file"
check = { gate = "command_succeed", run = "test -e first" }

[[step]]
prompt = "Write the second file"
check = { gate = "command_succeed", run = "test -e second" }
END
  /opt/saga/saga start "sagas/$name.toml"
done
"""

SHOT = """
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$area = [System.Windows.Forms.SystemInformation]::VirtualScreen
$image = New-Object System.Drawing.Bitmap $area.Width, $area.Height
[System.Drawing.Graphics]::FromImage($image).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
$image.Save('{file}')
"""


def inside(script, shell=("sh",)):
    """Runs a script inside WSL, sent as its input so no quoting on the way can change it."""
    ran = subprocess.run(["wsl.exe", "--exec", *shell], input=f"{{\n{script}\n}} </dev/null\n".encode(), stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    return ran.returncode, ran.stdout.decode("utf-8", "replace").strip()


def calls():
    return inside(f"cat {CALLS}")[1].splitlines()


def until(what, found):
    ends = time.monotonic() + PATIENCE
    while not found():
        if time.monotonic() > ends:
            raise SystemExit(f"FAILED: {what}\nthe window ran:\n" + "\n".join(calls()))
        time.sleep(1)
    print(f"ok: {what}", flush=True)


def reads(home, project):
    """How often the window read the project's sagas."""
    return sum(line.startswith(f"{home}/my work/{project}|1|status") for line in calls())


def quiet():
    """Waits until the window has run nothing for three seconds."""
    seen = -1
    while seen != (seen := len(calls())):
        time.sleep(3)


class Window:
    def __init__(self, exe, shots, name, *arguments):
        self.shots, self.name = shots, name
        self.said = open(shots / f"{name}.stderr.txt", "w+b")
        self.ran = subprocess.Popen([exe, *arguments], stdout=self.said, stderr=self.said)

    def shot(self, moment):
        time.sleep(2)
        file = self.shots / f"{self.name}-{moment}.png"
        subprocess.run(["powershell", "-NoProfile", "-Command", SHOT.replace("{file}", str(file))], check=True)

    def words(self):
        self.said.seek(0)
        return self.said.read().decode("utf-8", "replace")

    def close(self):
        still_open = self.ran.poll() is None
        self.ran.kill()
        self.ran.wait()
        if self.words():
            raise SystemExit(f"FAILED: the window {self.name} said: {self.words()}")
        if not still_open:
            raise SystemExit(f"FAILED: the window {self.name} ended by itself with {self.ran.returncode}: {self.words()}")


def main():
    exe, saga, shots = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]).resolve()
    shots.mkdir(parents=True, exist_ok=True)
    inside("mkdir -p /opt/saga")
    subprocess.run(["wsl.exe", "--exec", "dd", "of=/opt/saga/saga", "status=none"], input=saga.read_bytes(), check=True)
    code, said = inside(PREPARE)
    print(said, flush=True)
    if code != 0:
        raise SystemExit(f"FAILED: preparing WSL exited {code}")
    home = inside('printf %s "$HOME"')[1]

    window = Window(exe, shots, "one", f"{home}/my work/one")
    until("a project named on the command line is read inside WSL", lambda: reads(home, "one"))
    quiet()
    window.shot("opened")
    if reads(home, "two"):
        raise SystemExit("FAILED: a project nobody named was read")
    before = len(calls())
    time.sleep(10)
    if len(calls()) != before:
        raise SystemExit("FAILED: commands ran while nothing changed:\n" + "\n".join(calls()[before:]))
    print("ok: nothing runs while nothing changes", flush=True)

    before = reads(home, "one")
    code, said = inside('cd "$HOME/my work/one" && /opt/saga/saga accept && touch first && /opt/saga/saga go')
    print(said, flush=True)
    until("a change inside WSL is read again", lambda: reads(home, "one") > before)
    quiet()
    window.shot("changed")

    code, said = inside('cd "$HOME/my work/two" && saga window', ("bash", "-l"))
    if code != 0:
        raise SystemExit(f"FAILED: saga window inside WSL exited {code}: {said}")
    until("saga window inside WSL joins the open window", lambda: reads(home, "two"))
    quiet()
    window.shot("joined")

    second = subprocess.run([exe], timeout=PATIENCE)
    if second.returncode != 0 or window.ran.poll() is not None:
        raise SystemExit(f"FAILED: a second start exited {second.returncode}")
    print("ok: a second start leaves the open window the only one", flush=True)
    window.close()
    until("closing the window leaves no saga watch inside WSL", lambda: inside(f"test ! -e {SOCKET}")[0] == 0)

    seen = [reads(home, "one"), reads(home, "two")]
    window = Window(exe, shots, "every")
    until("started alone it reads every started saga", lambda: reads(home, "one") > seen[0] and reads(home, "two") > seen[1])
    quiet()
    window.shot("opened")
    before = reads(home, "two")
    inside('cd "$HOME/my work/two" && /opt/saga/saga accept && touch first && /opt/saga/saga go')
    until("started alone it reads a change again", lambda: reads(home, "two") > before)
    quiet()
    window.shot("changed")
    window.close()

    before = len(calls())
    window = Window(exe, shots, "missing", "--distribution", "Nowhere", f"{home}/my work/one")
    until("a distribution that is not there is named", lambda: "WSL has no distribution named Nowhere" in window.words())
    window.shot("opened")
    window.ran.kill()
    if len(calls()) != before:
        raise SystemExit("FAILED: a window with no distribution ran:\n" + "\n".join(calls()[before:]))
    print("ok: with no distribution nothing is run in another", flush=True)


main()

# Saga on Windows

`saga-window.exe` is the saga window as a Windows program.
Your agents, your projects and `saga` itself stay inside WSL, where they work as on any Linux, and the window runs `saga` there for you.

## Install

You need Windows 10 or 11 on a 64-bit x86 PC with WSL 2, and a Linux distribution in it that runs `saga`, as [Install](../README.md#install) lists.

1. Inside WSL, install `saga` as on any Linux. You don't need `saga-window` there.
2. On Windows, download `saga-window-windows-x86_64.zip` from the same [release](https://github.com/whaaaley/saga/releases) and unpack `saga-window.exe` into a folder of yours.
3. Double-click it.

The program isn't signed, so on its first start Windows says it protected your PC: press "More info", then "Run anyway".

To update, close the window, replace the file and start it again. Keep `saga` and `saga-window.exe` on the same release.

## Use

| You do | What happens |
| --- | --- |
| Double-click `saga-window.exe` | The window opens on every started saga, as `saga window --all` does on Linux |
| Start it again | The window you have open stays the only one |
| Start a saga inside WSL | Its tab appears by itself |
| Run `saga window <project>` inside WSL, the Windows window open | The project joins it |
| The same with no Windows window open | `saga` looks for the Linux window, so without `saga-window` inside WSL it says `saga-window not found` and how to install it; with it, that window opens if your WSL can show Linux windows |
| Run `saga-window.exe /home/me/project` | The window opens on that project alone, named by its path inside WSL |
| Run `saga-window.exe --distribution Debian` | The window uses that distribution instead of your default one |

Everything else is as [the window](window.md) describes: the same tabs, dialogs, keys and sounds.
Accept and Reject run inside WSL, as the same user your agents run as.

## When something is missing

The window shows one of these lines, and prints it to stderr too:

| Line | Meaning |
| --- | --- |
| `WSL is not installed: run wsl --install in a Windows terminal, then start saga-window again` | Windows has no `wsl.exe` |
| `WSL has no distribution named <name>: wsl --list shows the ones it has` | `--distribution` names none of yours |
| `WSL did not start: <its last line>` | WSL answered with an error of its own |
| `Saga is not installed inside <distribution>: install it there, then start saga-window again` | `saga` is not on the `PATH` of your login shell there |
| `Saga inside <distribution> is too old for this window: install the same release of both` | That `saga` has no `saga watch` |
| `saga: <project> is not a folder` | A project you named is not there inside WSL |
| `WSL stopped: close the window and start saga-window again` | WSL shut down, or updated, while the window was open |

## How it reaches WSL

- The window first asks your login shell inside WSL, once, for the distribution's name, `PATH`, `HOME`, `XDG_CONFIG_HOME`, `XDG_STATE_HOME` and `XDG_RUNTIME_DIR`.
- It then runs each command as `wsl.exe --distribution <name> --cd <project> --exec env PATH=<that PATH> <program> <arguments>`, with each `XDG_` folder it was told set beside `PATH`, so `saga` finds the same settings and records as in your terminal. No shell reads the arguments, so nothing in a path or a title is ever run.
- `SAGA_WINDOW=1` crosses into WSL through `WSLENV`.
- `saga`, `git`, another tool's `accept` and `reject`, and a sound player you named all run inside WSL. A link opens in Windows' browser, and only an `http` or `https` one. A picture opens in Windows' own program for it. With no player named, sounds play through Windows.
- It reads files, such as run logs and screenshots, through `\\wsl.localhost\<distribution>`.
- Windows isn't told when a file inside WSL changes, so one [`saga watch`](commands.md#saga-watch) stays running there and tells the window. With nothing changing, nothing runs.
- `saga watch` also holds the socket `$XDG_RUNTIME_DIR/saga-window-windows.sock`, which is how a second start or a `saga window` finds the open window. Only your own user can open it. With `XDG_RUNTIME_DIR` unset, each start opens a window of its own.

## Not supported

- `saga` running on Windows itself, without WSL.
- WSL 1, and Windows on ARM.
- A window that restarts itself after an update, as the Linux one does, since Windows locks a running program's file.
- `saga-window.exe --preview`: run [`saga window --preview <saga>`](window.md) inside WSL, and the open window shows it.

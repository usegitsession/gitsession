# gitsession

Several git accounts on one computer, all signed in at once. Each terminal can use a
different account.

This repository holds gitsession's releases and installers. Website:
<https://usegitsession.github.io>

## Install

macOS and Linux:

```sh
curl -fsSL https://github.com/usegitsession/gitsession/releases/latest/download/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://github.com/usegitsession/gitsession/releases/latest/download/install.ps1 | iex
```

The installer downloads the build for your system from the
[latest release](https://github.com/usegitsession/gitsession/releases/latest), checks its
SHA-256, puts `gitsession` in `~/.local/bin` (Windows: `%LOCALAPPDATA%\Programs\gitsession`,
added to your PATH), and adds one line to your shell's startup file so every new
terminal can switch accounts. Open a new terminal afterwards.

To install a given version: `curl -fsSL .../install.sh | GITSESSION_VERSION=v0.1.0 sh`.
To leave your shell's startup file alone: `GITSESSION_NO_SHELL_SETUP=1`.

## Use

```sh
gitsession login                       # sign in an account (token, browser, ssh-key or gpg-key)
gitsession login --as work             # another account, named "work"
gitsession list active-accounts        # the accounts signed in
gitsession switch-account work         # this terminal commits and pushes as "work"
gitsession pin work                    # this repository always uses "work"
gitsession help                        # every command, its arguments and examples
```

## Builds

| System | File |
|---|---|
| macOS, Apple silicon | `gitsession-macos-arm64.tar.gz` |
| macOS, Intel | `gitsession-macos-x64.tar.gz` |
| Linux x64 (static, any distribution) | `gitsession-linux-x64.tar.gz` |
| Linux arm64 (static, any distribution) | `gitsession-linux-arm64.tar.gz` |
| Windows x64 (and Arm) | `gitsession-windows-x64.zip` |

Each has a `.sha256` file beside it.

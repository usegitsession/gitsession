#!/bin/sh
# gitsession installer for macOS and Linux.
#
#   curl -fsSL https://usegitsession.github.io/install.sh | sh
#   curl -fsSL https://github.com/usegitsession/gitsession/releases/latest/download/install.sh | sh
#
# Downloads the gitsession release for this computer from
# https://github.com/usegitsession/gitsession/releases, checks its SHA-256, puts the
# gitsession program in ~/.local/bin, and adds one line to your shell's startup file
# (gitsession init --install) so every new terminal can switch accounts.
#
# Settings (environment variables):
#   GITSESSION_VERSION       release to install, e.g. v0.1.0 (default: the latest)
#   GITSESSION_BIN_DIR       where the program goes (default: ~/.local/bin)
#   GITSESSION_NO_SHELL_SETUP=1   don't touch the shell's startup file
#   GITSESSION_BASE_URL      download from this URL instead of the GitHub release
#
# Pass them to sh, not to curl:
#   curl -fsSL .../install.sh | GITSESSION_VERSION=v0.1.0 sh

set -eu

REPO="usegitsession/gitsession"

say() { printf '%s\n' "$*"; }
err() { printf 'gitsession install: %s\n' "$*" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

# ---- this computer ----------------------------------------------------------

case "$(uname -s)" in
  Darwin) os=macos ;;
  Linux)  os=linux ;;
  MINGW*|MSYS*|CYGWIN*)
    err "on Windows, run this in PowerShell instead:
  irm https://usegitsession.github.io/install.ps1 | iex" ;;
  *) err "there is no gitsession build for $(uname -s)" ;;
esac

case "$(uname -m)" in
  x86_64|amd64)  arch=x64 ;;
  arm64|aarch64) arch=arm64 ;;
  *) err "there is no gitsession build for $(uname -m) processors" ;;
esac

# An x64 shell under Rosetta on Apple silicon: the native build is better.
if [ "$os" = macos ] && [ "$arch" = x64 ] \
   && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = 1 ]; then
  arch=arm64
fi

asset="gitsession-${os}-${arch}.tar.gz"
version="${GITSESSION_VERSION:-latest}"

if [ -n "${GITSESSION_BASE_URL:-}" ]; then
  base="${GITSESSION_BASE_URL%/}"
elif [ "$version" = latest ]; then
  base="https://github.com/${REPO}/releases/latest/download"
else
  base="https://github.com/${REPO}/releases/download/${version}"
fi

# ---- download ---------------------------------------------------------------

has tar || err "tar is needed"
if has curl; then
  fetch() { curl -fsSL --retry 3 -o "$2" "$1"; }
elif has wget; then
  fetch() { wget -q -O "$2" "$1"; }
else
  err "curl or wget is needed"
fi

tmp="$(mktemp -d 2>/dev/null || mktemp -d -t gitsession)"
trap 'rm -rf "$tmp"' EXIT INT TERM

say "Downloading gitsession (${version}, ${os}-${arch})..."
fetch "${base}/${asset}" "$tmp/$asset" \
  || err "could not download ${base}/${asset}"
fetch "${base}/${asset}.sha256" "$tmp/$asset.sha256" \
  || err "could not download ${base}/${asset}.sha256 to check the download"

expected="$(awk '{print $1; exit}' "$tmp/$asset.sha256")"
if has sha256sum; then
  actual="$(sha256sum "$tmp/$asset" | awk '{print $1}')"
elif has shasum; then
  actual="$(shasum -a 256 "$tmp/$asset" | awk '{print $1}')"
else
  err "sha256sum or shasum is needed to check the download"
fi
[ "$actual" = "$expected" ] || err "the download is damaged (SHA-256 doesn't match); nothing was installed"

mkdir "$tmp/x"
tar -xzf "$tmp/$asset" -C "$tmp/x" || err "could not unpack ${asset}"
[ -f "$tmp/x/gitsession" ] || err "${asset} has no gitsession program in it"

# ---- install ----------------------------------------------------------------

bin_dir="${GITSESSION_BIN_DIR:-$HOME/.local/bin}"
mkdir -p "$bin_dir" || err "could not create ${bin_dir}"
# Replace in one step, so a gitsession running right now (git's credential helper) is
# never half-written.
cp "$tmp/x/gitsession" "$bin_dir/gitsession.new"
chmod 755 "$bin_dir/gitsession.new"
mv -f "$bin_dir/gitsession.new" "$bin_dir/gitsession"
exe="$bin_dir/gitsession"
if [ "$os" = macos ]; then
  xattr -d com.apple.quarantine "$exe" 2>/dev/null || :
fi

"$exe" --version >/dev/null 2>&1 || err "the installed program doesn't run: $exe"
say "Installed $("$exe" --version) at $exe"

# ---- shell ------------------------------------------------------------------

set_up=0
if [ "${GITSESSION_NO_SHELL_SETUP:-0}" != 1 ]; then
  # init --install adds one line to the startup file of your shell ($SHELL), once.
  if "$exe" init --install; then
    set_up=1
  else
    say "Could not set up your shell; run this later: $exe init --install"
  fi
fi

say ""
case ":${PATH}:" in
  *":${bin_dir}:"*) on_path=1 ;;
  *) on_path=0 ;;
esac
if [ "$set_up" = 1 ]; then
  say "Open a new terminal, then:"
else
  [ "$on_path" = 1 ] || say "Add ${bin_dir} to your PATH, or run gitsession as ${exe}."
  say "Then:"
fi
say "  gitsession login                    sign in an account"
say "  gitsession list active-accounts     the accounts signed in"
say "  gitsession switch-account <name>    this terminal uses <name>"
say "  gitsession help                     every command"

# gitsession

Several git accounts on one computer, all signed in at once. Each terminal can use a different account.

```sh
gitsession login                          # sign in in your browser: press Enter, approve
gitsession login token                    # or: paste a personal access token
gitsession login ssh-key                  # or: make an SSH key, add it to the account
gitsession login gpg-key                  # sign this account's commits with a new GPG key
gitsession login --as work                # another account, named "work"
gitsession init --install                 # once: every new terminal can switch accounts

gitsession list active-accounts           # the accounts signed in, ready to switch to
gitsession switch-account work            # this terminal commits and pushes as "work"
gitsession switch-account alice@github.com   # another terminal uses alice at the same time
gitsession status                         # the account this terminal uses
gitsession off                            # back to git's own settings

gitsession orgs work                      # the orgs/groups it can reach, with repo counts
gitsession repos work --org acme          # repos to clone, with https and ssh URLs
gitsession log work acme/site --limit 10  # a repo's latest commits
```

Signing in never signs another account out: each login adds its account, or updates it
keeping what it had (signing alice in with a new token keeps her SSH and GPG keys).
Logins are kept on the computer: after a restart every account is still signed in, and
any new terminal can switch to one. Only the choice of account is per terminal: a new
terminal starts with git's own settings until you switch it.

## Install

macOS and Linux:

```sh
curl -fsSL https://github.com/usegitsession/gitsession/releases/latest/download/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://github.com/usegitsession/gitsession/releases/latest/download/install.ps1 | iex
```

The installer downloads the build for your system from
[usegitsession/gitsession](https://github.com/usegitsession/gitsession/releases), checks
its SHA-256, and puts `gitsession` in `~/.local/bin` (Windows:
`%LOCALAPPDATA%\Programs\gitsession`, added to your PATH). It then runs
`gitsession init --install`, which adds one line to your shell's startup file so every
new terminal can switch accounts. Open a new terminal afterwards.

Settings, given to `sh` (`curl ... | GITSESSION_VERSION=v0.1.0 sh`) or set in PowerShell
first (`$env:GITSESSION_VERSION = 'v0.1.0'`):

| Variable | |
|---|---|
| `GITSESSION_VERSION` | the release to install, such as `v0.1.0` (default: the latest) |
| `GITSESSION_BIN_DIR` | where the program goes |
| `GITSESSION_NO_SHELL_SETUP=1` | leave the shell's startup file alone |

Running the installer again updates gitsession; the startup file keeps its one line.

On macOS you can instead download `gitsession-macos-<arch>.pkg` from the
[releases](https://github.com/usegitsession/gitsession/releases) and double-click it; it
installs `gitsession` into `/usr/local/bin`. Run `gitsession init --install` once
afterwards. (The package is not notarized yet, so the first time, allow it in System
Settings > Privacy & Security.)

From the source, with Rust: `cargo install --path crates/gitsession`. It builds on its
own and needs nothing else from this repository.

### Releasing

`.github/workflows/release.yml` in
[usegitsession/gitsession](https://github.com/usegitsession/gitsession) builds macOS
(Apple silicon and Intel), Linux (x64 and arm64, static) and Windows, and publishes them
with the installers as a release of that repository. Every push to its `main` builds and
tests; a `v*` tag also publishes:

```sh
# in usegitsession/gitsession, after version = "X.Y.Z" in Cargo.toml is on main:
git tag vX.Y.Z && git push origin vX.Y.Z
```

It needs no secrets: it publishes with the workflow's own token. The macOS signing secrets
listed at the top of the workflow are optional.

## Commands

| Command | What it does |
|---|---|
| `login [--host H] [--user U] [--as NAME] [--name N] [--email E] [--ssh-key PATH] [--with-token] [--no-verify]` | Signs in an account. On GitHub and GitLab this is `login browser`; with `--with-token`, or on another host, it is `login token`. |
| `login token` | Signs in an account with a token you paste (or pipe in with `--with-token`). On GitHub and GitLab the token is checked, and the user name, name and email are read from it. |
| `login browser [--client-id ID]` | Signs in through the browser. With a GitHub OAuth App (below): shows a code, opens github.com/login/device when you press Enter, and gets the token when you approve. Without one: opens the new-token page with the right boxes ticked, and you paste the token. |
| `login ssh-key [--ssh-key PATH] [--no-passphrase]` | Makes an ed25519 key (`~/.ssh/gitsession_<account>`, or uses the one given), prints it, copies it, and lists the steps to add it (GitHub: Settings → SSH and GPG keys → New SSH key). Press Enter to open that page, and Enter again to check the host knows the key. The account then uses it for SSH remotes; it needs no token. |
| `login gpg-key [--no-passphrase]` | Makes a GPG key for the account's name and email (ed25519, two years), prints it, copies it, and lists the steps to add it (GitHub: Settings → SSH and GPG keys → New GPG key). The account's commits and tags are then signed with it. |
| `logout <account>` (or `signout`) | Signs out one account, named as `list active-accounts` shows it, and deletes its token. The other accounts stay signed in; its SSH and GPG keys are kept. |
| `logout --all` | Signs out every account. |
| `check [account]` (or `doctor`) | Checks that each account still works: its token with GitHub or GitLab, its SSH key with `ssh -T`, its GPG key in your keyring. Exits with an error if something doesn't. |
| `token <account>` | Prints the account's token, for other tools: `GH_TOKEN=$(gitsession token work) gh pr list`. |
| `orgs <account>` | Lists the organizations (GitHub) or groups (GitLab) the account can reach, each with how many repositories in it the account can see. |
| `repos <account> [--org ORG]` | Lists the repositories the account can clone, with the https and ssh URL for each. `--org` narrows to one organization (GitHub) or group path (GitLab). |
| `log <account> <repo> [--branch B] [--limit N]` | Shows a repository's latest commits on a branch. `repo` is `owner/name` on GitHub, the full project path on GitLab; `--limit` is 1–100 (default 20). |
| `edit <account> [--name] [--email] [--user] [--ssh-key PATH \| --no-ssh-key] [--gpg-key FPR \| --no-gpg-key]` | Changes an account's details; the rest stays. |
| `rename <account> <new-name>` (or `mv`) | Gives an account a new name; its token goes with it. |
| `pin <account>` / `unpin` | Makes the repository you're in use an account in every terminal, and in the IDE when it is on "Git's own settings". The settings go in `.git/gitsession.config`, which the repository's config includes, so its own settings come back with `unpin`. A terminal switched to an account still uses that one. |
| `completions <shell>` | Prints tab completion for bash, zsh, fish, PowerShell or elvish. |
| `help [command]` | Every command, its arguments and examples; or one command in full. `gitsession` on its own shows the same page. |
| `list [--json]` (or `ls`) | Lists every account. `*` marks the one this terminal uses; an account whose token is gone says so. |
| `list active-accounts` | Lists the accounts signed in whose token is still saved: the ones you can switch to. |
| `switch-account <account>` / `off` | Switches this terminal to an account (also `use` or `switch`), or back to git's own settings. Needs the shell function: `init --install`. |
| `status` (or `whoami`) | Shows the account this terminal uses. |
| `env <account> [--shell S]` | Prints the variables, for use without the shell function: `eval "$(gitsession env work)"`. |
| `shell <account>` | Opens a new shell that uses the account. |
| `exec <account> -- <command>` | Runs one command as the account, for example `gitsession exec work -- git push`. |
| `init [shell] [--install]` | Prints the shell function. With `--install`, adds it to your shell's startup file once (`~/.zshrc`, `~/.bash_profile` on macOS or `~/.bashrc`, fish's `config.fish`, the PowerShell profile). |

An account can be named by its id (`alice@github.com`, or the `--as` name), or by its user name when only one account has it.

Signing in again with `ssh-key` or `gpg-key` shows the key the account has; it never makes
a second one, so a key already added keeps working.

### Browser sign-in

`gitsession login browser` (and the IDE's "Sign in with GitHub") uses gitsession's own
GitHub OAuth App, `Ov23li6uUx5ugJNvlB8O` in usegitsession, with Device Flow on: it shows
a code, you approve it at github.com/login/device, and the token comes back by itself.

To use another OAuth App (with "Enable Device Flow" ticked), give its client ID:
`--client-id`, `GITSESSION_GITHUB_CLIENT_ID`, or build it in with
`GITSESSION_GITHUB_CLIENT_ID=<id> cargo install --path crates/gitsession`. Setting
`GITSESSION_GITHUB_CLIENT_ID` to nothing turns the browser sign-in off: `login browser`
then opens GitHub's new-token page, and you paste the token.

## How it works

Nothing global is changed. `use` sets environment variables in the terminal it runs in, and only that terminal and the programs it starts see them:

- `GIT_CONFIG_COUNT` / `GIT_CONFIG_KEY_n` / `GIT_CONFIG_VALUE_n` (git 2.31+):
  - the account's `user.name` and `user.email`;
  - a credential helper for the account's host (`gitsession credential`), which answers with the account's token. It first clears the helpers from your git configuration, for that host only. Other hosts work as before.
- `GIT_SSH_COMMAND`, when the account has its own SSH key (`--ssh-key`).
- `GITSESSION_ACCOUNT` (the account) and `GITSESSION_VARS` (what `off` removes).

The token is never stored in the terminal's environment. git asks `gitsession` for it when it needs it.

**Where tokens are kept:**
- **macOS:** the login Keychain, through `/usr/bin/security`. Any program that reads them this way gets them without a Keychain prompt.
- **Other systems:** `~/.gitsession/tokens/`, readable only by you.
- **Override:** `GITSESSION_TOKEN_STORE=file` uses the file store on any system.

Account details are kept in `~/.gitsession/accounts.json`. Set `GITSESSION_HOME` to keep them somewhere else.

## In the IDE

The Source Control pane has a dropdown with "Git's own settings" and every account signed in with gitsession. The account you pick is kept for each repository. Commits, pushes, pulls and fetches in that repository then run as that account.

The IDE gives the account's name, email and token to the git commands of that one operation only. It doesn't need the `gitsession` program installed. It reads the accounts and tokens through this crate's library.

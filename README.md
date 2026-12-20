# gitsession

Several git accounts on one computer, all signed in at once. Each terminal can use a different account.

```sh
gitsession login                      # sign in with a personal access token
gitsession login --as work            # another account, named "work"
eval "$(gitsession init zsh)"         # once, in ~/.zshrc (or bash, fish, powershell)

gitsession use work                   # this terminal commits and pushes as "work"
gitsession use alice@github.com       # another terminal uses alice at the same time
gitsession status                     # the account this terminal uses
gitsession off                        # back to git's own settings
```

## Install

```sh
cargo install --path crates/gitsession
```

It builds on its own and needs nothing else from this repository.

## Commands

| Command | What it does |
|---|---|
| `login [--host H] [--user U] [--as NAME] [--name N] [--email E] [--ssh-key PATH] [--with-token] [--no-verify]` | Signs in an account. On GitHub and GitLab the token is checked, and the user name, name and email are read from it. |
| `logout <account>` | Signs the account out and deletes its token. |
| `list [--json]` | Lists the accounts. `*` marks the one this terminal uses. |
| `use <account>` / `off` | Switches this terminal to an account, or back to git's own settings. Needs the shell function from `init`. |
| `status` | Shows the account this terminal uses. |
| `env <account> [--shell S]` | Prints the variables, for use without the shell function: `eval "$(gitsession env work)"`. |
| `shell <account>` | Opens a new shell that uses the account. |
| `exec <account> -- <command>` | Runs one command as the account, for example `gitsession exec work -- git push`. |
| `init [shell]` | Prints the shell function to add to your shell's startup file. |

An account can be named by its id (`alice@github.com`, or the `--as` name), or by its user name when only one account has it.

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

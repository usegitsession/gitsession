//! The real program and the real git: two accounts signed in, two "terminals" using them at
//! the same time. Nothing here touches the user's own git configuration or Keychain: HOME,
//! git's global configuration and gitsession's folder are all temporary, and tokens go to
//! files.

use std::process::{Command, Output, Stdio};

const EXE: &str = env!("CARGO_BIN_EXE_gitsession");

struct Sandbox {
    dir: tempfile::TempDir,
}

impl Sandbox {
    fn new() -> Self {
        let s = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(s.home()).unwrap();
        s
    }

    fn home(&self) -> std::path::PathBuf {
        self.dir.path().join("home")
    }

    /// A command that sees only the sandbox.
    fn cmd(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", self.home())
            .env("GITSESSION_HOME", self.dir.path().join("gitsession"))
            .env("GITSESSION_TOKEN_STORE", "file")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.dir.path().join("gitconfig"))
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GITSESSION_HEADLESS", "1")
            .env("SHELL", "/bin/sh")
            .current_dir(self.home());
        c
    }

    fn login(&self, user: &str, host: &str, token: &str, alias: Option<&str>) {
        let mut c = self.cmd(EXE);
        c.args([
            "login",
            "--host",
            host,
            "--user",
            user,
            "--name",
            &format!("{user} Example"),
            "--email",
            &format!("{user}@{host}"),
            "--with-token",
            "--no-verify",
        ]);
        if let Some(a) = alias {
            c.args(["--as", a]);
        }
        let out = run(c, Some(token));
        assert!(out.status.success(), "login: {}", text(&out.stderr));
    }

    /// Runs `script` in a shell set up for `account` with `gitsession env`, as a terminal
    /// would after `eval "$(gitsession env ...)"`.
    fn terminal(&self, account: &str, script: &str) -> String {
        let mut c = self.cmd("/bin/sh");
        c.args([
            "-c",
            &format!("eval \"$('{EXE}' env {account} --shell sh)\" && {script}"),
        ]);
        let out = run(c, None);
        assert!(out.status.success(), "{script}: {}", text(&out.stderr));
        text(&out.stdout)
    }
}

fn run(mut c: Command, input: Option<&str>) -> Output {
    c.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().unwrap();
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().unwrap();
        if let Some(i) = input {
            // A program may exit without reading its input (login stops before it reads
            // the token when the accounts file is damaged): what it did is in its output.
            match stdin.write_all(i.as_bytes()) {
                Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
                other => other.unwrap(),
            }
        }
    }
    child.wait_with_output().unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim().to_string()
}

const FILL: &str =
    "printf 'protocol=https\\nhost=github.com\\npath=org/repo.git\\n\\n' | git credential fill";

#[test]
fn two_terminals_use_two_accounts_at_the_same_time() {
    let s = Sandbox::new();
    s.login("alice", "github.com", "ghp_alice", None);
    s.login("bob", "github.com", "ghp_bob", Some("work"));

    let list = run(
        {
            let mut c = s.cmd(EXE);
            c.arg("list");
            c
        },
        None,
    );
    let list = text(&list.stdout);
    assert!(
        list.contains("alice@github.com") && list.contains("work"),
        "{list}"
    );

    // Both "terminals" at once: neither changes anything the other sees.
    let alice = s.terminal("alice", &format!("git config user.email && {FILL}"));
    let bob = s.terminal("work", &format!("git config user.email && {FILL}"));
    assert!(alice.starts_with("alice@github.com"), "{alice}");
    assert!(
        alice.contains("username=alice") && alice.contains("password=ghp_alice"),
        "{alice}"
    );
    assert!(bob.starts_with("bob@github.com"), "{bob}");
    assert!(
        bob.contains("username=bob") && bob.contains("password=ghp_bob"),
        "{bob}"
    );

    // The token is never in the terminal's environment.
    let env = s.terminal("alice", "env");
    assert!(!env.contains("ghp_alice"), "{env}");

    // Commits are signed with the terminal's account.
    let repo = s.home().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let r = repo.display();
    let log = s.terminal(
        "work",
        &format!(
            "cd '{r}' && git init -q && git commit -q --allow-empty -m one && git log -1 --format='%an <%ae>'"
        ),
    );
    assert_eq!(log, "bob Example <bob@github.com>");
}

#[test]
fn an_account_answers_only_for_its_own_host() {
    let s = Sandbox::new();
    s.login("alice", "github.com", "ghp_alice", None);
    let other = s.terminal(
        "alice",
        "printf 'protocol=https\\nhost=gitlab.com\\n\\n' | git credential fill 2>&1 || echo refused",
    );
    assert!(!other.contains("ghp_alice"), "{other}");
    assert!(other.contains("refused"), "{other}");
}

#[test]
fn use_and_off_change_the_terminal_through_the_shell_function() {
    let s = Sandbox::new();
    s.login("alice", "github.com", "ghp_alice", None);
    s.login("bob", "gitlab.com", "glpat_bob", None);
    let script = format!(
        "eval \"$('{EXE}' init sh)\"
         gitsession use alice 2>/dev/null && git config user.email
         gitsession use bob 2>/dev/null && git config user.email && echo \"$GITSESSION_ACCOUNT\"
         gitsession status
         gitsession off 2>/dev/null; echo \"${{GITSESSION_ACCOUNT:-none}} ${{GIT_CONFIG_COUNT:-none}}\""
    );
    let mut c = s.cmd("/bin/sh");
    c.args(["-c", &script]);
    let out = run(c, None);
    let lines: Vec<String> = text(&out.stdout).lines().map(str::to_string).collect();
    assert_eq!(
        lines,
        [
            "alice@github.com",
            "bob@gitlab.com",
            "bob@gitlab.com",
            "bob@gitlab.com: commits as bob Example <bob@gitlab.com>, signs in to gitlab.com as bob",
            "none none",
        ],
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn use_without_the_shell_function_explains_what_to_do() {
    let s = Sandbox::new();
    s.login("alice", "github.com", "ghp_alice", None);
    let mut c = s.cmd(EXE);
    c.args(["use", "alice"]);
    let out = run(c, None);
    assert!(!out.status.success());
    let err = text(&out.stderr);
    assert!(
        err.contains("gitsession init") && err.contains("gitsession env alice@github.com"),
        "{err}"
    );
}

#[test]
fn exec_runs_one_command_as_an_account_and_logout_forgets_it() {
    let s = Sandbox::new();
    s.login("alice", "github.com", "ghp_alice", None);
    let mut c = s.cmd(EXE);
    c.args(["exec", "alice", "--", "git", "config", "user.name"]);
    assert_eq!(text(&run(c, None).stdout), "alice Example");

    let mut c = s.cmd(EXE);
    c.args(["logout", "alice"]);
    assert!(run(c, None).status.success());
    assert!(
        !s.dir
            .path()
            .join("gitsession/tokens/alice@github.com")
            .exists()
    );
    let mut c = s.cmd(EXE);
    c.args(["exec", "alice", "--", "true"]);
    assert!(
        !run(c, None).status.success(),
        "a signed-out account can't be used"
    );
}

/// What an IDE does: one git command with the account's variables, without the program.
#[test]
fn a_program_can_run_git_as_an_account() {
    let s = Sandbox::new();
    let account = gitsession::Account {
        id: "alice@github.com".into(),
        host: "github.com".into(),
        username: "alice".into(),
        name: "Alice".into(),
        email: "alice@example.com".into(),
        ssh_key: None,
        gpg_key: None,
        added: 0,
    };
    let mut c = s.cmd("/bin/sh");
    c.args(["-c", FILL]).envs(gitsession::session::process_env(
        &account,
        Some("ghp_alice"),
        &gitsession::session::Before::default(),
    ));
    let out = run(c, None);
    let got = text(&out.stdout);
    assert!(
        got.contains("username=alice") && got.contains("password=ghp_alice"),
        "{got} {}",
        text(&out.stderr)
    );
}

/// Runs `script` in /bin/sh with the shell function loaded.
fn with_function(s: &Sandbox, script: &str) -> Output {
    let mut c = s.cmd("/bin/sh");
    c.args(["-c", &format!("eval \"$('{EXE}' init sh)\"\n{script}")]);
    run(c, None)
}

#[test]
fn another_account_never_keeps_the_first_ones_ssh_key() {
    let s = Sandbox::new();
    let key = s.home().join("id_work");
    std::fs::write(&key, "not a real key").unwrap();
    let mut c = s.cmd(EXE);
    c.args([
        "login",
        "--user",
        "dave",
        "--as",
        "keyed",
        "--name",
        "Dave",
        "--email",
        "d@example.com",
        "--ssh-key",
        key.to_str().unwrap(),
        "--with-token",
        "--no-verify",
    ]);
    assert!(run(c, Some("ghp_dave")).status.success());
    s.login("alice", "github.com", "ghp_alice", None);

    let out = with_function(
        &s,
        &format!(
            "gitsession use keyed 2>/dev/null
             echo \"keyed: ${{GIT_SSH_COMMAND:-none}}\"
             '{EXE}' exec alice -- sh -c 'echo \"exec: ${{GIT_SSH_COMMAND:-none}} $GITSESSION_ACCOUNT\"'
             eval \"$('{EXE}' env alice --shell sh)\"
             echo \"env: ${{GIT_SSH_COMMAND:-none}} $GITSESSION_ACCOUNT\""
        ),
    );
    let lines: Vec<String> = text(&out.stdout).lines().map(str::to_string).collect();
    assert!(lines[0].contains("id_work"), "{lines:?}");
    assert_eq!(
        lines[1..],
        ["exec: none alice@github.com", "env: none alice@github.com"],
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn a_damaged_accounts_file_stops_login_instead_of_losing_the_accounts() {
    let s = Sandbox::new();
    s.login("alice", "github.com", "ghp_alice", None);
    let file = s.dir.path().join("gitsession/accounts.json");
    let damaged = std::fs::read_to_string(&file)
        .unwrap()
        .replacen("[", "[,", 1);
    std::fs::write(&file, &damaged).unwrap();

    let mut c = s.cmd(EXE);
    c.args([
        "login",
        "--user",
        "bob",
        "--name",
        "Bob",
        "--email",
        "b@example.com",
        "--with-token",
        "--no-verify",
    ]);
    let out = run(c, Some("ghp_bob"));
    assert!(!out.status.success());
    assert!(
        text(&out.stderr).contains("can't be read"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        damaged,
        "the file is left for the user to fix"
    );
    assert!(
        !s.dir
            .path()
            .join("gitsession/tokens/bob@github.com")
            .exists(),
        "no token saved either"
    );

    let mut c = s.cmd(EXE);
    c.arg("list");
    let out = run(c, None);
    assert!(!out.status.success() && text(&out.stderr).contains("can't be read"));
}

#[test]
fn use_writes_for_the_shell_it_runs_in_not_the_login_shell() {
    let s = Sandbox::new();
    s.login("alice", "github.com", "ghp_alice", None);
    // The login shell is fish, but this terminal runs sh.
    let out = with_function(
        &s,
        "export SHELL=/opt/homebrew/bin/fish
         gitsession use alice 2>/dev/null && echo \"$GITSESSION_ACCOUNT\"
         gitsession off 2>/dev/null; echo \"${GITSESSION_ACCOUNT:-none}\"",
    );
    assert_eq!(
        text(&out.stdout),
        "alice@github.com\nnone",
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn the_terminals_own_git_settings_survive_use_and_off() {
    let s = Sandbox::new();
    s.login("alice", "github.com", "ghp_alice", None);
    s.login("bob", "gitlab.com", "glpat_bob", None);
    let out = with_function(
        &s,
        "export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.editor GIT_CONFIG_VALUE_0=nano
         gitsession use alice 2>/dev/null && echo \"$(git config core.editor) $(git config user.email)\"
         gitsession use bob 2>/dev/null && echo \"$(git config core.editor) $(git config user.email)\"
         gitsession off 2>/dev/null; echo \"$(git config core.editor) $GIT_CONFIG_COUNT ${GITSESSION_CONFIG_BASE:-none}\"",
    );
    assert_eq!(
        text(&out.stdout),
        "nano alice@github.com\nnano bob@gitlab.com\nnano 1 none",
        "{}",
        text(&out.stderr)
    );
}

/// Signed in once; later (a new terminal, as after a restart) the accounts are still there,
/// and `init --install` made `switch-account` work in every new terminal.
#[test]
fn accounts_stay_signed_in_and_a_new_terminal_switches_between_them() {
    if !std::path::Path::new("/bin/zsh").exists() {
        return;
    }
    let s = Sandbox::new();
    s.login("alice", "github.com", "ghp_alice", None);
    s.login("bob", "github.com", "ghp_bob", Some("work"));
    s.login("carol", "github.com", "ghp_carol", None);
    // carol's token is gone (deleted from the Keychain, say): she isn't active.
    std::fs::remove_file(s.dir.path().join("gitsession/tokens/carol@github.com")).unwrap();

    let install = |c: &mut Command| {
        c.env("SHELL", "/bin/zsh").args(["init", "--install"]);
    };
    for _ in 0..2 {
        let mut c = s.cmd(EXE);
        install(&mut c);
        assert!(run(c, None).status.success());
    }
    let zshrc = std::fs::read_to_string(s.home().join(".zshrc")).unwrap();
    assert_eq!(
        zshrc.matches("gitsession: switch git accounts").count(),
        1,
        "added once: {zshrc}"
    );

    // A brand-new interactive zsh: it reads ~/.zshrc, as every new terminal does.
    let mut c = s.cmd("/bin/zsh");
    c.env("SHELL", "/bin/zsh").args([
        "-i",
        "-c",
        &format!(
            "gitsession list active-accounts
             echo ---
             gitsession switch-account work 2>/dev/null && git config user.email && {FILL} | grep password
             gitsession list active-accounts | grep '^\\*'"
        ),
    ]);
    let out = run(c, None);
    let got = text(&out.stdout);
    let (list, rest) = got
        .split_once("---")
        .unwrap_or_else(|| panic!("{got}\n{}", text(&out.stderr)));
    assert!(
        list.contains("alice@github.com") && list.contains("work"),
        "{list}"
    );
    assert!(!list.contains("carol"), "no token, not active: {list}");
    assert_eq!(
        rest.trim(),
        "bob@github.com\npassword=ghp_bob\n* work              bob on github.com  <bob@github.com>  [token]",
        "{}",
        text(&out.stderr)
    );

    // Plain `list` still shows carol, and says why she isn't active.
    let mut c = s.cmd(EXE);
    c.arg("list");
    let all = text(&run(c, None).stdout);
    assert!(
        all.contains("carol@github.com") && all.contains("token gone"),
        "{all}"
    );
}

fn gitsession(s: &Sandbox, args: &[&str]) -> Output {
    let mut c = s.cmd(EXE);
    c.args(args);
    run(c, None)
}

const ALICE: &[&str] = &[
    "--user",
    "alice",
    "--name",
    "Alice",
    "--email",
    "alice@example.com",
];

#[test]
fn login_ssh_key_makes_a_key_shows_where_to_add_it_and_uses_it() {
    if Command::new("ssh-keygen").arg("-?").output().is_err() {
        return;
    }
    let s = Sandbox::new();
    let out = gitsession(
        &s,
        &[&["login", "ssh-key", "--no-passphrase"], ALICE].concat(),
    );
    let (shown, said) = (text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{said}");
    assert!(
        shown.starts_with("ssh-ed25519 ") && shown.ends_with("alice@github.com (gitsession)"),
        "{shown}"
    );
    assert!(
        said.contains("https://github.com/settings/ssh/new") && said.contains("Add SSH key"),
        "{said}"
    );
    let key = s.home().join(".ssh/gitsession_alice_github.com");
    assert!(key.exists());

    // Signed in with only the key: active, and git uses that key and nothing else.
    let list = text(&gitsession(&s, &["list", "active-accounts"]).stdout);
    assert!(
        list.contains("alice@github.com") && list.contains("[ssh key]"),
        "{list}"
    );
    let ssh = text(
        &gitsession(
            &s,
            &["exec", "alice", "--", "sh", "-c", "echo $GIT_SSH_COMMAND"],
        )
        .stdout,
    );
    assert!(
        ssh.contains(key.to_str().unwrap()) && ssh.contains("IdentitiesOnly=yes"),
        "{ssh}"
    );

    // Again: the same key, not a new one (one already added keeps working).
    let again = gitsession(
        &s,
        &[&["login", "ssh-key", "--no-passphrase"], ALICE].concat(),
    );
    assert_eq!(text(&again.stdout), shown);
}

#[test]
fn login_gpg_key_makes_a_key_shows_where_to_add_it_and_signs_commits() {
    if Command::new("gpg").arg("--version").output().is_err() {
        return;
    }
    let s = Sandbox::new();
    // gpg's sockets need a short folder name.
    let gnupg = tempfile::Builder::new()
        .prefix("gs")
        .tempdir_in("/tmp")
        .unwrap();
    let with_gpg = |args: &[&str]| {
        let mut c = s.cmd(EXE);
        c.env("GNUPGHOME", gnupg.path()).args(args);
        run(c, None)
    };
    let out = with_gpg(&[&["login", "gpg-key", "--no-passphrase"], ALICE].concat());
    let (shown, said) = (text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{said}");
    assert!(
        shown.starts_with("-----BEGIN PGP PUBLIC KEY BLOCK-----"),
        "{shown}"
    );
    assert!(
        said.contains("https://github.com/settings/gpg/new") && said.contains("verified email"),
        "{said}"
    );

    // A commit made as alice is signed with the key, and git checks it good.
    let repo = s.home().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let mut c = s.cmd(EXE);
    c.env("GNUPGHOME", gnupg.path()).current_dir(&repo).args([
        "exec",
        "alice",
        "--",
        "sh",
        "-c",
        "git init -q && git commit -q --allow-empty -m signed && git verify-commit HEAD 2>&1",
    ]);
    let verified = run(c, None);
    let said = format!("{}{}", text(&verified.stdout), text(&verified.stderr));
    assert!(
        verified.status.success() && said.contains("Good signature"),
        "{said}"
    );

    // Again: the same key.
    let again = with_gpg(&[&["login", "gpg-key", "--no-passphrase"], ALICE].concat());
    assert_eq!(text(&again.stdout), shown);
    let _ = Command::new("gpgconf")
        .env("GNUPGHOME", gnupg.path())
        .args(["--kill", "all"])
        .status();
}

#[test]
fn signing_in_again_or_another_way_never_loses_an_account() {
    if Command::new("ssh-keygen").arg("-?").output().is_err() {
        return;
    }
    let s = Sandbox::new();
    s.login("alice", "github.com", "ghp_alice_1", None);
    s.login("bob", "github.com", "ghp_bob", Some("work"));
    assert!(
        gitsession(
            &s,
            &[&["login", "ssh-key", "--no-passphrase"], ALICE].concat()
        )
        .status
        .success()
    );
    // A new token for alice: her SSH key stays, bob is untouched.
    s.login("alice", "github.com", "ghp_alice_2", None);

    let list = text(&gitsession(&s, &["list", "active-accounts"]).stdout);
    assert!(
        list.contains("alice@github.com") && list.contains("[token, ssh key]"),
        "{list}"
    );
    assert!(
        list.contains("work") && list.contains("bob on github.com"),
        "{list}"
    );
    let tokens = s.dir.path().join("gitsession/tokens");
    assert_eq!(
        std::fs::read_to_string(tokens.join("alice@github.com")).unwrap(),
        "ghp_alice_2"
    );
    assert_eq!(
        std::fs::read_to_string(tokens.join("work")).unwrap(),
        "ghp_bob"
    );

    // Two logins at the same moment: both kept.
    let both: Vec<_> = ["carol", "dave"]
        .into_iter()
        .map(|u| {
            let mut c = s.cmd(EXE);
            c.args([
                "login",
                "--user",
                u,
                "--name",
                u,
                "--email",
                &format!("{u}@example.com"),
                "--with-token",
                "--no-verify",
            ]);
            std::thread::spawn(move || run(c, Some("ghp_x")).status.success())
        })
        .collect();
    assert!(both.into_iter().all(|t| t.join().unwrap()));
    let list = text(&gitsession(&s, &["list"]).stdout);
    assert_eq!(list.lines().count(), 4, "{list}");
}

#[test]
fn login_browser_opens_githubs_token_page_when_no_oauth_app_is_set() {
    let s = Sandbox::new();
    let mut c = s.cmd(EXE);
    // gitsession's own app turned off: the token page instead.
    c.env("GITSESSION_GITHUB_CLIENT_ID", "")
        .args(["login", "browser"]);
    let out = run(c, None);
    let said = text(&out.stderr);
    assert!(
        said.contains("https://github.com/settings/tokens/new?scopes=repo,workflow"),
        "{said}"
    );
    // No terminal to paste in: it says how to give the token instead.
    assert!(
        !out.status.success() && said.contains("--with-token"),
        "{said}"
    );
}

#[test]
fn logout_signs_out_the_account_named_in_the_list_and_keeps_the_others() {
    let s = Sandbox::new();
    s.login("alice", "github.com", "ghp_alice", None);
    s.login("bob", "github.com", "ghp_bob", Some("work"));
    s.login("carol", "gitlab.com", "glpat_carol", None);
    let list = |s: &Sandbox| {
        let mut c = s.cmd(EXE);
        c.args(["list", "active-accounts"]);
        text(&run(c, None).stdout)
    };

    // The name from the first column of the list.
    let mut c = s.cmd(EXE);
    c.args(["logout", "work"]);
    let out = run(c, None);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let now = list(&s);
    assert!(!now.contains("work"), "{now}");
    assert!(
        now.contains("alice@github.com") && now.contains("carol@gitlab.com"),
        "{now}"
    );

    // Neither an account nor --all: nothing is signed out.
    let mut c = s.cmd(EXE);
    c.arg("logout");
    assert!(!run(c, None).status.success());
    assert_eq!(list(&s), now);

    let mut c = s.cmd(EXE);
    c.args(["logout", "--all"]);
    let out = run(c, None);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let err = text(&out.stderr);
    assert!(
        err.contains("alice@github.com") && err.contains("carol@gitlab.com"),
        "{err}"
    );
    assert!(
        !s.dir
            .path()
            .join("gitsession/tokens/alice@github.com")
            .exists()
            && !s
                .dir
                .path()
                .join("gitsession/tokens/carol@gitlab.com")
                .exists()
    );
    let mut c = s.cmd(EXE);
    c.args(["list", "active-accounts"]);
    assert!(text(&run(c, None).stdout).is_empty());
}

#[test]
fn help_shows_every_command_and_one_command_in_full() {
    let s = Sandbox::new();
    for args in [&["help"][..], &[][..]] {
        let mut c = s.cmd(EXE);
        c.args(args);
        let out = run(c, None);
        assert!(out.status.success());
        let page = text(&out.stdout);
        for needle in [
            "gitsession login",
            "gitsession logout",
            "--all",
            "switch-account",
            "Examples:",
        ] {
            assert!(page.contains(needle), "{needle} missing:\n{page}");
        }
    }
    let mut c = s.cmd(EXE);
    c.args(["help", "logout"]);
    let page = text(&run(c, None).stdout);
    assert!(
        page.contains("--all") && page.contains("gitsession logout work"),
        "{page}"
    );
    let mut c = s.cmd(EXE);
    c.args(["help", "nope"]);
    assert!(!run(c, None).status.success());
}

#[test]
fn rename_and_edit_keep_the_token_and_change_only_what_is_asked() {
    let s = Sandbox::new();
    s.login("bob", "git.example.com", "tok_bob", Some("work"));
    s.login("alice", "git.example.com", "tok_alice", None);
    let gs = |args: &[&str]| {
        let mut c = s.cmd(EXE);
        c.args(args);
        run(c, None)
    };

    let out = gs(&["rename", "work", "job"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&gs(&["token", "job"]).stdout), "tok_bob");
    assert!(
        !gs(&["token", "work"]).status.success(),
        "the old name is gone"
    );
    assert!(
        !gs(&["rename", "job", "alice@git.example.com"])
            .status
            .success(),
        "never over another account"
    );
    assert!(!gs(&["rename", "job", "two words"]).status.success());

    let out = gs(&["edit", "job", "--email", "bob@company.com"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(!gs(&["edit", "job"]).status.success(), "nothing to change");
    assert!(
        !gs(&["edit", "job", "--ssh-key", "/no/such/key"])
            .status
            .success()
    );
    let list = text(&gs(&["list", "--json"]).stdout);
    let accounts: serde_json::Value = serde_json::from_str(&list).unwrap();
    let job = accounts
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "job")
        .unwrap();
    assert_eq!(job["email"], "bob@company.com");
    assert_eq!(job["name"], "bob Example", "the rest stays");
    assert_eq!(text(&gs(&["token", "alice"]).stdout), "tok_alice");
}

#[test]
fn a_pinned_repository_uses_its_account_until_unpinned() {
    let s = Sandbox::new();
    s.login("bob", "git.example.com", "tok_bob", Some("work"));
    let repo = s.home().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let in_repo = |program: &str, args: &[&str], input: Option<&str>| {
        let mut c = s.cmd(program);
        c.args(args).current_dir(&repo);
        run(c, input)
    };
    in_repo("git", &["init", "-q"], None);
    in_repo("git", &["config", "user.name", "Own Name"], None);

    let out = in_repo(EXE, &["pin", "work"], None);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        text(&in_repo("git", &["config", "user.name"], None).stdout),
        "bob Example"
    );
    let fill = in_repo(
        "git",
        &["credential", "fill"],
        Some("protocol=https\nhost=git.example.com\n\n"),
    );
    let got = text(&fill.stdout);
    assert!(
        got.contains("username=bob") && got.contains("password=tok_bob"),
        "{got}"
    );
    assert!(text(&in_repo(EXE, &["status"], None).stdout).starts_with("work"));

    // Pinning again doesn't add the include twice.
    in_repo(EXE, &["pin", "work"], None);
    let includes = text(
        &in_repo(
            "git",
            &["config", "--local", "--get-all", "include.path"],
            None,
        )
        .stdout,
    );
    assert_eq!(includes, "gitsession.config");

    let out = in_repo(EXE, &["unpin"], None);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        text(&in_repo("git", &["config", "user.name"], None).stdout),
        "Own Name",
        "the repository's own settings are back"
    );
    assert!(!repo.join(".git/gitsession.config").exists());
}

#[test]
fn check_reports_what_no_longer_works() {
    let s = Sandbox::new();
    s.login("bob", "git.example.com", "tok_bob", Some("work"));
    let mut c = s.cmd(EXE);
    c.arg("check");
    let out = run(c, None);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("✓ token saved"));

    // An SSH key that has since been deleted.
    let key = s.home().join("id_gone");
    std::fs::write(&key, "key").unwrap();
    let mut c = s.cmd(EXE);
    c.args(["edit", "work", "--ssh-key"]).arg(&key);
    assert!(run(c, None).status.success());
    std::fs::remove_file(&key).unwrap();
    let mut c = s.cmd(EXE);
    c.args(["check", "work"]);
    let out = run(c, None);
    assert!(!out.status.success());
    assert!(
        text(&out.stdout).contains("is missing"),
        "{}",
        text(&out.stdout)
    );
}

#[test]
fn completions_for_each_shell() {
    let s = Sandbox::new();
    for (shell, mark) in [
        ("zsh", "#compdef gitsession"),
        ("bash", "_gitsession"),
        ("fish", "complete -c gitsession"),
    ] {
        let mut c = s.cmd(EXE);
        c.args(["completions", shell]);
        let out = text(&run(c, None).stdout);
        assert!(
            out.contains(mark) && out.contains("switch-account"),
            "{shell}: {out}"
        );
    }
}

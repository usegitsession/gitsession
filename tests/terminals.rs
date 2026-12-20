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
            stdin.write_all(i.as_bytes()).unwrap();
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
        added: 0,
    };
    let mut c = s.cmd("/bin/sh");
    c.args(["-c", FILL])
        .envs(gitsession::session::process_env(&account, "ghp_alice"));
    let out = run(c, None);
    let got = text(&out.stdout);
    assert!(
        got.contains("username=alice") && got.contains("password=ghp_alice"),
        "{got} {}",
        text(&out.stderr)
    );
}

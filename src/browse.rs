//! `gitsession orgs|repos|log`: browse an account's host with its token — the organizations
//! it can reach, the repositories to clone, and a repository's commit history. The host work
//! lives in [`gitsession::remote`]; this module resolves the account and prints the results.

use gitsession::{Account, Store, remote, tokens, verify};

/// Find the account `name`, make sure gitsession can browse its host, and load its token.
fn account_and_token(name: &str) -> Result<(Account, String), String> {
    let store = Store::open();
    if let Some(problem) = store.problem() {
        return Err(problem.to_string());
    }
    let account = store.find(name)?.clone();
    if !verify::can_check(&account.host) {
        return Err(format!(
            "gitsession can only browse GitHub and GitLab, not {}.",
            account.host
        ));
    }
    if !tokens::exists(store.dir(), &account.id) {
        return Err(format!(
            "{} has no saved token. Sign in again: gitsession login",
            account.id
        ));
    }
    let token = tokens::load(store.dir(), &account.id)?;
    Ok((account, token))
}

/// What organizations are called on each host.
fn org_word(account: &Account) -> &'static str {
    if account.host == "github.com" {
        "organizations"
    } else {
        "groups"
    }
}

/// `gitsession orgs <account>`: each org/group the account can reach and its repo count.
pub fn orgs(account: &str) -> Result<(), String> {
    let (account, token) = account_and_token(account)?;
    let word = org_word(&account);
    let orgs = remote::orgs(&account, &token)?;
    if orgs.is_empty() {
        println!(
            "{} can reach no {word} on {}.",
            account.username, account.host
        );
        return Ok(());
    }
    println!(
        "{} can reach {} {word} on {}:",
        account.username,
        orgs.len(),
        account.host
    );
    let mut total = 0;
    for o in &orgs {
        match o.repos {
            Some(n) => {
                total += n;
                println!("  {:<40} {n} repos", o.name);
            }
            None => println!("  {}", o.name),
        }
    }
    println!("\n{total} repositories across {} {word}.", orgs.len());
    Ok(())
}

/// `gitsession repos <account> [--org X]`: repositories to clone, with their URLs and a count.
pub fn repos(account: &str, org: Option<&str>) -> Result<(), String> {
    let (account, token) = account_and_token(account)?;
    let (repos, capped) = remote::repos(&account, &token, org)?;
    if repos.is_empty() {
        match org {
            Some(o) => println!("No repositories in {o} that {} can see.", account.username),
            None => println!(
                "{} can see no repositories on {}.",
                account.username, account.host
            ),
        }
        return Ok(());
    }
    for r in &repos {
        let vis = if r.private { "private" } else { "public" };
        println!("  {}  [{vis}]", r.full_name);
        println!("      https: {}", r.https_url);
        if !r.ssh_url.is_empty() {
            println!("      ssh:   {}", r.ssh_url);
        }
    }
    let scope = org.map(|o| format!(" in {o}")).unwrap_or_default();
    if capped {
        println!(
            "\n{}+ repositories{scope} (the first {} are shown; narrow with --org).",
            repos.len(),
            repos.len()
        );
    } else {
        println!("\n{} repositories{scope}.", repos.len());
    }
    Ok(())
}

/// `gitsession log <account> <repo> [--branch b] [--limit n]`: a repository's latest commits.
pub fn log(account: &str, repo: &str, branch: Option<&str>, limit: usize) -> Result<(), String> {
    let (account, token) = account_and_token(account)?;
    let commits = remote::commits(&account, &token, repo, branch, limit)?;
    let on = branch.map(|b| format!(" on {b}")).unwrap_or_default();
    if commits.is_empty() {
        println!("No commits found for {repo}{on}.");
        return Ok(());
    }
    println!("{repo}{on} — latest {} commits:", commits.len());
    for c in &commits {
        println!("  {}  {}  {}: {}", c.id, c.date, c.author, c.title);
    }
    Ok(())
}

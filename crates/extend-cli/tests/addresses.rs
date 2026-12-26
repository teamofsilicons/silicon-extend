//! Which backends the CLI calls, and who gets its tokens, run through the real `extend` binary: the
//! order of flag, variable, saved setting and default, the names that are no longer read, and a
//! sign-in that belongs to other addresses.

mod common;

use common::*;
use serde_json::{Value, json};

/// The addresses `extend accounts` prints, with only these variables set.
fn addresses(cli: &Cli, args: &[&str], env: &[(&str, &str)]) -> (Value, Value) {
    let mut c = std::process::Command::new(bin());
    c.args(args)
        .args(["accounts", "--json"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &cli.home)
        .env("SILICON_HOME", &cli.home)
        .current_dir(&cli.home);
    for (k, v) in env {
        c.env(k, v);
    }
    let o = c.output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let v = json_out(&o);
    (v["api_url"].clone(), v["accounts_url"].clone())
}

#[test]
fn a_flag_beats_a_variable_beats_a_setting_beats_the_default() {
    let cli = Cli::new("order", "http://127.0.0.1:9");
    let (extend, accounts) = ("SILICON_EXTEND_BACKEND_URL", "SILICON_ACCOUNTS_BACKEND_URL");
    assert_eq!(
        addresses(&cli, &[], &[]),
        (
            json!("https://backend.extend.teamofsilicons.com"),
            json!("https://backend.accounts.teamofsilicons.com")
        )
    );
    for (name, value) in [
        ("extend-backend-url", "https://backend.extend.saved.example/"),
        ("accounts-backend-url", "https://backend.accounts.saved.example"),
    ] {
        let o = cli.run(&["config", "set", name, value]);
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    }
    assert_eq!(
        addresses(&cli, &[], &[]),
        (
            json!("https://backend.extend.saved.example"),
            json!("https://backend.accounts.saved.example")
        )
    );
    let env = [
        (extend, "https://extend.env.example"),
        (accounts, "https://accounts.env.example"),
    ];
    assert_eq!(
        addresses(&cli, &[], &env),
        (
            json!("https://extend.env.example"),
            json!("https://accounts.env.example")
        )
    );
    for flags in [
        [
            "--extend-backend-url",
            "https://extend.flag.example",
            "--accounts-backend-url",
            "https://accounts.flag.example",
        ]
        .as_slice(),
        [
            "--extend-backend-url=https://extend.flag.example",
            "--accounts-backend-url=https://accounts.flag.example",
        ]
        .as_slice(),
    ] {
        assert_eq!(
            addresses(&cli, flags, &env),
            (
                json!("https://extend.flag.example"),
                json!("https://accounts.flag.example")
            )
        );
    }
}

#[test]
fn the_website_the_cli_names_can_be_changed() {
    let cli = Cli::new("website", "http://127.0.0.1:9");
    let website = |args: &[&str]| json_out(&cli.run(args))["docs_url"].clone();
    assert_eq!(
        website(&["accounts", "--json"]),
        "https://extend.teamofsilicons.com/docs"
    );
    assert_eq!(
        website(&["--extend-url", "https://extend.example.org/", "accounts", "--json"]),
        "https://extend.example.org/docs"
    );
    assert_eq!(
        cli.run(&["config", "set", "extend-url", "https://extend.saved.example"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(website(&["accounts", "--json"]), "https://extend.saved.example/docs");
}

/// Going on with the default address would send the command, and the token, somewhere nobody asked for.
#[test]
fn an_address_under_a_name_no_longer_read_stops_the_command() {
    let fake = Fake::start(|_| None);
    for (old, new) in [
        ("EXTEND_API_URL", "SILICON_EXTEND_BACKEND_URL"),
        ("ACCOUNTS_URL", "SILICON_ACCOUNTS_BACKEND_URL"),
    ] {
        let cli = Cli::new(&format!("renamed-{old}"), &fake.url).signed_in("si:chef");
        let mut c = cli.command(&["device", "ls"], &cli.home);
        let o = c
            .env_remove(new)
            .env(old, "https://extend.example.org")
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
        assert!(stderr(&o).contains(old) && stderr(&o).contains(new), "{}", stderr(&o));
    }
    for (old, new) in [
        ("api_url", "extend-backend-url"),
        ("accounts_url", "accounts-backend-url"),
    ] {
        let cli = Cli::new(&format!("renamed-{old}"), &fake.url).signed_in("si:chef");
        std::fs::write(
            cli.state().join("config.toml"),
            format!("{old} = \"https://extend.example.org\"\n"),
        )
        .unwrap();
        let bare = |args: &[&str]| {
            let mut c = cli.command(args, &cli.home);
            c.env_remove("SILICON_EXTEND_BACKEND_URL")
                .env_remove("SILICON_ACCOUNTS_BACKEND_URL");
            c.output().unwrap()
        };
        let o = bare(&["device", "ls"]);
        assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
        assert!(
            stderr(&o).contains(&format!("extend config set {new} https://extend.example.org")),
            "{}",
            stderr(&o)
        );
        // The way out it names works.
        assert_eq!(bare(&["config", "set", new, &fake.url]).status.code(), Some(0));
        let o = bare(&["config", "unset", old]);
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
        let saved = std::fs::read_to_string(cli.state().join("config.toml")).unwrap();
        assert!(!saved.contains("extend.example.org") && saved.contains(new), "{saved}");
    }
    assert!(fake.seen.lock().unwrap().is_empty(), "something was sent");
}

/// Sign-ins are kept per Accounts backend and per Extend: one saved under other addresses (as every
/// sign-in from before `backend.` addresses is) is never sent, and a new sign-in is asked for.
#[test]
fn a_sign_in_saved_for_other_addresses_is_not_sent() {
    let fake = Fake::start(|_| None);
    for (field, value) in [
        ("accounts_url", "https://accounts.teamofsilicons.com"),
        ("api_url", "https://api.extend.teamofsilicons.com"),
    ] {
        let cli = Cli::new(&format!("elsewhere-{field}"), &fake.url).signed_in("si:chef");
        let path = cli.state().join("auth.json");
        let mut auth = cli.auth();
        auth[field] = json!(value);
        std::fs::write(&path, auth.to_string()).unwrap();
        let o = cli.run(&["device", "ls"]);
        assert_ne!(o.status.code(), Some(0));
        assert!(stderr(&o).contains("extend login"), "{}", stderr(&o));
    }
    for r in fake.seen.lock().unwrap().iter() {
        assert!(
            !r.headers.contains_key("authorization"),
            "a token was sent: {} {}",
            r.method,
            r.path
        );
        assert!(
            !r.raw.contains("sar_test-refresh"),
            "a refresh token was sent: {} {}",
            r.method,
            r.path
        );
    }
}

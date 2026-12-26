//! Every teamofsilicons.com address Extend uses, in one place. Nothing else in the Rust code spells
//! one out, apart from docs and tests.
//!
//! The rule: `backend.<app>.teamofsilicons.com` is a backend, which programs call;
//! `<app>.teamofsilicons.com` is a website, which people open. These are the defaults. Each one can
//! be changed without a new build, in this order: command-line flag, environment variable
//! (`SILICON_<APP>_BACKEND_URL`, `SILICON_<APP>_URL`), saved setting, default.

use std::sync::OnceLock;

/// Extend's backend.
pub const EXTEND_BACKEND: &str = "https://backend.extend.teamofsilicons.com";
/// Extend's website: pages, docs and downloads.
pub const EXTEND_WEBSITE: &str = "https://extend.teamofsilicons.com";
/// Silicon Accounts' backend: sign-in, tokens, keys and account lookups.
pub const ACCOUNTS_BACKEND: &str = "https://backend.accounts.teamofsilicons.com";
/// The `iss` of every token [`ACCOUNTS_BACKEND`] issues. It is a name, not an address to call, and
/// never built from the backend address. Another Accounts says its own at
/// `{backend}/.well-known/openid-configuration`.
pub const ACCOUNTS_ISSUER: &str = "https://accounts.teamofsilicons.com";
/// Briefcase's backend, where Silicons' files are uploaded and read.
pub const BRIEFCASE_BACKEND: &str = "https://backend.briefcase.teamofsilicons.com";
/// Briefcase's website, which a file's link opens.
pub const BRIEFCASE_WEBSITE: &str = "https://briefcase.teamofsilicons.com";
/// Contacts' backend.
pub const CONTACTS_BACKEND: &str = "https://backend.contacts.teamofsilicons.com";
/// Organizations' backend.
pub const ORGANIZATIONS_BACKEND: &str = "https://backend.organizations.teamofsilicons.com";

/// The backend address device apps up to 1.2 were installed with. Never called: it only finds the
/// pair keys an installed app saved under it, so an update keeps its pairs.
pub const EXTEND_BACKEND_BEFORE: &str = "https://api.extend.teamofsilicons.com";

/// Sets [`EXTEND_BACKEND`].
pub const EXTEND_BACKEND_VAR: &str = "SILICON_EXTEND_BACKEND_URL";
/// Sets [`EXTEND_WEBSITE`].
pub const EXTEND_WEBSITE_VAR: &str = "SILICON_EXTEND_URL";
/// Sets [`ACCOUNTS_BACKEND`].
pub const ACCOUNTS_BACKEND_VAR: &str = "SILICON_ACCOUNTS_BACKEND_URL";
/// Sets [`BRIEFCASE_BACKEND`].
pub const BRIEFCASE_BACKEND_VAR: &str = "SILICON_BRIEFCASE_BACKEND_URL";
/// Sets [`BRIEFCASE_WEBSITE`].
pub const BRIEFCASE_WEBSITE_VAR: &str = "SILICON_BRIEFCASE_URL";
/// Sets [`CONTACTS_BACKEND`].
pub const CONTACTS_BACKEND_VAR: &str = "SILICON_CONTACTS_BACKEND_URL";
/// Sets [`ORGANIZATIONS_BACKEND`].
pub const ORGANIZATIONS_BACKEND_VAR: &str = "SILICON_ORGANIZATIONS_BACKEND_URL";
/// Ting's backend. It has no default: notifications are off until it is set.
pub const TING_BACKEND_VAR: &str = "SILICON_TING_BACKEND_URL";

/// An environment variable that used to set an address and is no longer read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renamed {
    pub old: &'static str,
    pub new: &'static str,
    pub value: String,
}

impl std::fmt::Display for Renamed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} is set to {}, but it is no longer read: its name is now {}",
            self.old, self.value, self.new
        )
    }
}

/// The first variable of `names` (old name, new name) that is still set under its old name only.
/// Its value isn't used: the program stops and says so, because going on would reach the default
/// address where another one was asked for.
pub fn renamed_variable(
    names: &[(&'static str, &'static str)],
    lookup: impl Fn(&str) -> Option<String>,
) -> Option<Renamed> {
    let set = |name: &str| lookup(name).filter(|v| !v.trim().is_empty());
    names.iter().find_map(|&(old, new)| {
        let value = set(old)?;
        set(new).is_none().then_some(Renamed { old, new, value })
    })
}

/// The address variables the CLI and the device apps read before, for [`renamed_variable`]. One
/// that names an old production address is left out: the default is what it meant.
pub fn renamed_client_variable(lookup: impl Fn(&str) -> Option<String>) -> Option<Renamed> {
    renamed_variable(
        &[
            ("EXTEND_API_URL", EXTEND_BACKEND_VAR),
            ("ACCOUNTS_URL", ACCOUNTS_BACKEND_VAR),
        ],
        |name| lookup(name).filter(|v| ![EXTEND_BACKEND_BEFORE, ACCOUNTS_ISSUER].contains(&trimmed(v))),
    )
}

/// `url` without surrounding space and trailing slashes, the way addresses are kept and compared.
pub fn trimmed(url: &str) -> &str {
    url.trim().trim_end_matches('/')
}

static WEBSITE: OnceLock<String> = OnceLock::new();

/// Makes `url` the website this program links to. Call it once, at start; later calls do nothing.
pub fn use_website(url: &str) {
    let _ = WEBSITE.set(trimmed(url).to_owned());
}

/// The website this program links to: what [`use_website`] set, else [`EXTEND_WEBSITE`].
pub fn website() -> &'static str {
    WEBSITE.get().map_or(EXTEND_WEBSITE, String::as_str)
}

/// The website as people read it in a sentence: without `https://`.
pub fn website_name() -> &'static str {
    let url = website();
    url.split_once("://").map_or(url, |(_, rest)| rest)
}

/// The docs on [`website`].
pub fn docs() -> String {
    format!("{}/docs", website())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backends_and_websites_are_told_apart_by_their_name() {
        for backend in [
            EXTEND_BACKEND,
            ACCOUNTS_BACKEND,
            BRIEFCASE_BACKEND,
            CONTACTS_BACKEND,
            ORGANIZATIONS_BACKEND,
        ] {
            assert!(backend.starts_with("https://backend."), "{backend}");
        }
        for website in [EXTEND_WEBSITE, ACCOUNTS_ISSUER, BRIEFCASE_WEBSITE] {
            assert!(!website.contains("backend."), "{website}");
        }
        for url in [EXTEND_BACKEND, EXTEND_WEBSITE, ACCOUNTS_BACKEND, ACCOUNTS_ISSUER] {
            assert_eq!(url, trimmed(url));
        }
    }

    #[test]
    fn the_website_is_named_without_its_scheme() {
        assert_eq!(website(), EXTEND_WEBSITE);
        assert_eq!(website_name(), "extend.teamofsilicons.com");
        assert_eq!(docs(), "https://extend.teamofsilicons.com/docs");
    }

    #[test]
    fn an_old_variable_is_reported_and_never_read() {
        let env = |vars: &'static [(&'static str, &'static str)]| {
            move |name: &str| vars.iter().find(|(k, _)| *k == name).map(|(_, v)| (*v).to_owned())
        };
        let found = renamed_client_variable(env(&[("EXTEND_API_URL", "http://127.0.0.1:8480")])).unwrap();
        assert_eq!((found.old, found.new), ("EXTEND_API_URL", EXTEND_BACKEND_VAR));
        assert!(found.to_string().contains("its name is now SILICON_EXTEND_BACKEND_URL"));
        // Set under both names: the new one is read, so there is nothing to say.
        assert_eq!(
            renamed_client_variable(env(&[
                ("ACCOUNTS_URL", "http://localhost:9590"),
                (ACCOUNTS_BACKEND_VAR, "http://localhost:9590"),
            ])),
            None
        );
        // An old production address, a blank one and none at all all mean the default.
        assert_eq!(
            renamed_client_variable(env(&[
                ("ACCOUNTS_URL", "https://accounts.teamofsilicons.com/"),
                ("EXTEND_API_URL", "https://api.extend.teamofsilicons.com"),
            ])),
            None
        );
        assert_eq!(renamed_client_variable(env(&[("EXTEND_API_URL", " ")])), None);
        assert_eq!(renamed_client_variable(env(&[])), None);
    }
}

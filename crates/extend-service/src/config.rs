//! Configuration from environment variables: `EXTEND_*`, and `SILICON_<APP>_BACKEND_URL` /
//! `SILICON_<APP>_URL` for addresses (their defaults are in `extend_protocol::endpoints`).

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context as _, bail};
use extend_protocol::endpoints;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Environment {
    Development,
    Test,
    Production,
}

/// Where sign-in and accounts come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountsMode {
    /// The official `silicon-accounts-client` against a real Silicon Accounts, with Extend's app
    /// secret (`EXTEND_APP_SECRET`).
    Sdk { app_secret: String },
    /// Development and tests: an in-process stand-in that signs its own access tokens
    /// (`POST /dev/accounts/token`). Refused in production.
    Local,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilesMode {
    Briefcase {
        api_url: String,
        web_url: String,
    },
    /// Files kept on local disk and served from `/dev/files/{id}`. Refused in production.
    Local,
}

/// How Extend's notifications (a device requested, wake requests and their answers) reach people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TingMode {
    /// Not delivered: `SILICON_TING_BACKEND_URL` is unset. Requests and wake requests are on the website,
    /// in the CLI and on the device only.
    Off,
    /// Through Ting at `SILICON_TING_BACKEND_URL`, with Silicon Accounts proofs.
    Ting { base_url: String },
    /// Recorded and marked delivered (`EXTEND_TING_MODE=local`). Refused in production.
    Local,
}

impl TingMode {
    pub fn enabled(&self) -> bool {
        !matches!(self, Self::Off)
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub environment: Environment,
    pub bind: SocketAddr,
    pub database_url: String,
    /// `SILICON_EXTEND_BACKEND_URL`: this server's own address.
    pub public_url: String,
    /// `SILICON_EXTEND_URL`: Extend's website, for links people open. This server never calls it.
    pub website_url: String,
    /// `SILICON_CONTACTS_BACKEND_URL`.
    pub contacts_url: String,
    /// `SILICON_ORGANIZATIONS_BACKEND_URL`.
    pub organizations_url: String,
    /// The docs on `website_url`.
    pub docs_url: String,
    pub repository_url: String,
    pub data_dir: PathBuf,
    /// `SILICON_ACCOUNTS_BACKEND_URL`: the Silicon Accounts Extend calls and trusts.
    pub accounts_backend_url: String,
    /// The `iss` of every accepted token. Known for the default Accounts; `None` for another one,
    /// which says its own at start ([`crate::accounts::api::SdkApi::issuer`]).
    pub accounts_issuer: Option<String>,
    /// `EXTEND_APP_ID`: Extend's app id in Silicon Accounts (`extend`).
    pub app_id: String,
    pub accounts: AccountsMode,
    /// `EXTEND_ACCOUNTS_WEBHOOK_SECRET` (and `_PREVIOUS_SECRET` during a rotation).
    pub webhook_secret: Option<String>,
    pub webhook_previous_secret: Option<String>,
    /// `EXTEND_DELEGATION_ENCRYPTION_KEY`: seals the proof refresh tokens Extend keeps.
    pub delegation_key: Option<crate::proofs::GrantKey>,
    pub files: FilesMode,
    pub ting: TingMode,
    pub postmark_token: Option<String>,
    /// `EXTEND_POSTMARK_URL`: where bug reports are mailed from. Another one only in tests, which must
    /// not reach the real one.
    pub postmark_url: String,
    pub report_recipients: Vec<String>,
    pub device_app_min_version: String,
    /// Reverse proxies whose `X-Forwarded-For` is believed (`TRUSTED_PROXY_NETWORKS`). Empty:
    /// the TCP peer is the client.
    pub trusted_proxies: Vec<Cidr>,
    /// `EXTEND_CORS_ORIGINS`: browser origins allowed to call the API directly. Empty (the
    /// default): none; the website calls the API from its server.
    pub cors_origins: Vec<String>,
    pub tuning: Tuning,
    /// Variables that are set but no longer read (logged at start).
    pub obsolete: Vec<String>,
}

/// Limits with an `EXTEND_*` variable each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tuning {
    /// `EXTEND_MAX_PAIRS_PER_DEVICE`: most Carbons one device may be paired to. A guard on
    /// connections per device (each pair is one socket), not a product rule.
    pub max_pairs_per_device: i64,
    /// `EXTEND_DATABASE_CONNECTIONS`: most database connections of one running copy.
    pub database_connections: u32,
    /// `EXTEND_STOP_LIMIT_S`: how long a stopping copy waits for commands that still run.
    pub stop_limit_s: u64,
    /// `EXTEND_UPLOADS_BUCKET`: where files wait between a device and Briefcase. Unset: a folder in
    /// `EXTEND_DATA_DIR`, for one copy only.
    pub uploads_bucket: Option<String>,
    /// `EXTEND_S3_ENDPOINT`: another S3 than Amazon's (tests).
    pub s3_endpoint: Option<String>,
    /// The timed work looks this often even when nothing is known to be due. Not a setting: tests
    /// that change the database behind the server's back shorten it.
    pub look_every: std::time::Duration,
    /// How often Silicon Accounts is asked which accounts are gone, in case its event never arrived
    /// (`crate::lifecycle::catch_up`). Not a setting: tests shorten it.
    pub ask_accounts_every: std::time::Duration,
    /// How long after the last confirmed check a running command re-checks access.
    pub access_recheck_every: std::time::Duration,
    /// Maximum time without a confirmed access check before a running command is cancelled.
    pub access_recheck_limit: std::time::Duration,
}

impl Tuning {
    /// How long a re-check may go without an answer.
    pub fn retry_window(&self) -> std::time::Duration {
        self.access_recheck_limit.saturating_sub(self.access_recheck_every)
    }
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            max_pairs_per_device: 8,
            database_connections: crate::db::CONNECTIONS,
            stop_limit_s: 330,
            uploads_bucket: None,
            s3_endpoint: None,
            look_every: std::time::Duration::from_secs(30),
            ask_accounts_every: std::time::Duration::from_secs(3600),
            access_recheck_every: std::time::Duration::from_secs(10),
            access_recheck_limit: std::time::Duration::from_secs(15),
        }
    }
}

/// Variables Extend read before it moved to Silicon Accounts and Silicon Apps, the Space Station key
/// of the telemetry export 4.1 removed (Extend records no telemetry), and the directory of a built
/// website (this server serves no pages).
pub const OBSOLETE_VARIABLES: &[&str] = &[
    "EXTEND_IAM_MODE",
    "EXTEND_IAM_BASE_URL",
    "EXTEND_IAM_APP_ID",
    "EXTEND_IAM_APP_SECRET",
    "EXTEND_IAM_PUBLIC_URL",
    "EXTEND_IAM_LOGIN_URL",
    "EXTEND_IAM_WEBHOOK_SECRET",
    "EXTEND_IAM_WEBHOOK_SECRET_VERSION",
    "EXTEND_IAM_WEBHOOK_PREVIOUS_SECRET",
    "EXTEND_IAM_WEBHOOK_PREVIOUS_SECRET_VERSION",
    "EXTEND_HONEYCOMB_SERVICE_TOKEN",
    "EXTEND_LOCAL_MEMBERS",
    "EXTEND_LOCAL_IAM_READERS",
    "EXTEND_MEMBERSHIP_SWEEP_HOURS",
    "EXTEND_OWNER_CHECK_CACHE_S",
    "EXTEND_OWNER_CHECK_AT_USE",
    "EXTEND_TEST_LINK_WINDOW_S",
    "EXTEND_TEST_TELEMETRY_KEYS",
    "EXTEND_SPACE_STATION_KEY",
    "EXTEND_WEB_DIR",
];

/// Address variables under the names they had before (old name, new name). Extend doesn't start with
/// one set only under its old name: it would call, or trust, the default instead of that address.
pub const RENAMED_VARIABLES: &[(&str, &str)] = &[
    ("EXTEND_PUBLIC_URL", endpoints::EXTEND_BACKEND_VAR),
    ("EXTEND_WEBSITE_URL", endpoints::EXTEND_WEBSITE_VAR),
    ("EXTEND_DOCS_URL", endpoints::EXTEND_WEBSITE_VAR),
    ("ACCOUNTS_API_URL", endpoints::ACCOUNTS_BACKEND_VAR),
    ("ACCOUNTS_URL", endpoints::ACCOUNTS_BACKEND_VAR),
    ("EXTEND_BRIEFCASE_URL", endpoints::BRIEFCASE_BACKEND_VAR),
    ("EXTEND_BRIEFCASE_WEB_URL", endpoints::BRIEFCASE_WEBSITE_VAR),
    ("EXTEND_CONTACTS_URL", endpoints::CONTACTS_BACKEND_VAR),
    ("EXTEND_ORGANIZATIONS_URL", endpoints::ORGANIZATIONS_BACKEND_VAR),
    ("EXTEND_TING_URL", endpoints::TING_BACKEND_VAR),
];

/// The networks of the proxies in front. The infrastructure of the pods sets the first for every
/// app; the server Extend ran on before sets the second. Both count.
const TRUSTED_PROXY_VARIABLES: [&str; 2] = ["TRUSTED_PROXY_NETWORKS", "EXTEND_TRUSTED_PROXY_CIDRS"];

/// Checks an address: an absolute https URL, or http for this machine only (the local stack).
/// Returns it without a trailing slash.
pub fn checked_url(name: &str, raw: &str) -> anyhow::Result<String> {
    let url = url::Url::parse(raw.trim()).map_err(|e| {
        anyhow::anyhow!("{name} must be an absolute URL like https://backend.example.com, got {raw:?} ({e})")
    })?;
    let loopback = match url.host() {
        Some(url::Host::Domain(d)) => d == "localhost" || d.ends_with(".localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    match url.scheme() {
        "https" => {}
        "http" if loopback => {}
        "http" => bail!(
            "{name} is {raw:?}: plain http is allowed only for this machine (localhost, 127.0.0.1, ::1), \
             because access tokens and app credentials would travel unencrypted. Use https."
        ),
        other => bail!("{name} must be an https URL, got the {other:?} scheme in {raw:?}"),
    }
    if url.query().is_some() || url.fragment().is_some() || !url.username().is_empty() {
        bail!("{name} must be an origin with no query, fragment or credentials, got {raw:?}");
    }
    Ok(raw.trim().trim_end_matches('/').to_owned())
}

/// An address block such as `172.30.87.0/24`, `10.0.0.5` (one address) or `fd00::/8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    net: std::net::IpAddr,
    prefix: u8,
}

impl std::str::FromStr for Cidr {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (addr, prefix) = s.trim().split_once('/').map_or((s.trim(), None), |(a, p)| (a, Some(p)));
        let net: std::net::IpAddr = addr
            .parse()
            .map_err(|_| format!("{s:?} is not an address or CIDR block"))?;
        let max = if net.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            None => max,
            Some(p) => p
                .parse::<u8>()
                .ok()
                .filter(|p| *p <= max)
                .ok_or(format!("{s:?} has an invalid prefix length"))?,
        };
        Ok(Self { net, prefix })
    }
}

impl Cidr {
    pub fn contains(&self, ip: std::net::IpAddr) -> bool {
        let ip = match ip {
            std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, std::net::IpAddr::V4),
            v4 => v4,
        };
        let (net, ip, bits) = match (self.net, ip) {
            (std::net::IpAddr::V4(n), std::net::IpAddr::V4(i)) => (u32::from(n) as u128, u32::from(i) as u128, 32),
            (std::net::IpAddr::V6(n), std::net::IpAddr::V6(i)) => (u128::from(n), u128::from(i), 128),
            _ => return false,
        };
        let host_bits = bits - u32::from(self.prefix);
        host_bits >= bits || (net >> host_bits) == (ip >> host_bits)
    }
}

/// The client's address: the TCP peer, unless the peer is a trusted proxy, in which case the
/// right-most `X-Forwarded-For` entry that is not itself a trusted proxy. Entries left of that are
/// written by the client and never believed.
pub fn client_ip(peer: std::net::IpAddr, headers: &axum::http::HeaderMap, trusted: &[Cidr]) -> std::net::IpAddr {
    let is_trusted = |ip: std::net::IpAddr| trusted.iter().any(|c| c.contains(ip));
    if !is_trusted(peer) {
        return peer;
    }
    let forwarded: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .collect();
    for entry in forwarded.iter().rev() {
        match entry.parse::<std::net::IpAddr>() {
            Ok(ip) if is_trusted(ip) => continue,
            Ok(ip) => return ip,
            // A malformed hop means the chain can't be read past it; the proxy is all we know.
            Err(_) => return peer,
        }
    }
    peer
}

/// The address to count a visitor by, or `None` when only the proxy's is known: counting that would
/// count everybody as one, and lock everybody out together.
pub fn visitor_ip(
    peer: std::net::IpAddr,
    headers: &axum::http::HeaderMap,
    trusted: &[Cidr],
) -> Option<std::net::IpAddr> {
    Some(client_ip(peer, headers, trusted)).filter(|ip| !trusted.iter().any(|c| c.contains(*ip)))
}

/// Where Silicon Accounts served photos before its backend got an address of its own.
const PHOTOS_BEFORE: &str = "https://accounts.teamofsilicons.com/v1/photos/";

impl Config {
    /// An account's photo link as the API returns it. Links saved long ago name the address Silicon
    /// Accounts had then: they are translated here, when read, and stay as they are in the database.
    pub fn photo_link(&self, saved: Option<String>) -> Option<String> {
        saved.map(|url| match url.strip_prefix(PHOTOS_BEFORE) {
            Some(photo) => format!("{}/v1/photos/{photo}", self.accounts_backend_url.trim_end_matches('/')),
            None => url,
        })
    }

    /// Reads the configuration from the process environment.
    pub fn from_env() -> anyhow::Result<Self> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Reads the configuration through `lookup` (the process environment in [`Config::from_env`];
    /// a map in tests). Blank values count as unset.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let var = |name: &str| lookup(name).filter(|v| !v.trim().is_empty());
        let var_or = |name: &str, default: &str| var(name).unwrap_or_else(|| default.to_owned());
        // No default: an unset mode must never quietly become development, which would accept
        // the local Silicon Accounts, Briefcase and Ting stand-ins on a real deployment.
        let environment = match var("EXTEND_ENVIRONMENT").as_deref().map(str::trim) {
            Some("development") => Environment::Development,
            Some("test") => Environment::Test,
            Some("production") => Environment::Production,
            Some(other) => bail!(
                "EXTEND_ENVIRONMENT must be development, test or production, got {other:?}. \
                 Use production for a deployment; development or test run with local stand-ins."
            ),
            None => bail!(
                "EXTEND_ENVIRONMENT is not set, so Extend won't guess whether this is a deployment. \
                 Set EXTEND_ENVIRONMENT=production for a deployment (the Docker image does), or \
                 EXTEND_ENVIRONMENT=development to run with the local Silicon Accounts, Briefcase and Ting stand-ins \
                 (e2e/dev.env does)."
            ),
        };
        let production = environment == Environment::Production;
        if let Some(r) = endpoints::renamed_variable(RENAMED_VARIABLES, &lookup) {
            bail!("{r}. Set {} and remove {}.", r.new, r.old);
        }
        // An address: its variable, else its default.
        let address = |name: &str, default: &str| checked_url(name, &var_or(name, default));
        let bind: SocketAddr = var_or("EXTEND_BIND", "127.0.0.1:8480")
            .parse()
            .context("EXTEND_BIND must be host:port")?;
        let own_default = if production {
            endpoints::EXTEND_BACKEND.to_owned()
        } else {
            format!("http://{bind}")
        };
        let public_url = endpoints::trimmed(&var_or(endpoints::EXTEND_BACKEND_VAR, &own_default)).to_owned();
        if production && !public_url.starts_with("https://") {
            bail!(
                "{} must be https in production, got {public_url:?}",
                endpoints::EXTEND_BACKEND_VAR
            );
        }

        let mode_default = if production || var(endpoints::ACCOUNTS_BACKEND_VAR).is_some() {
            "sdk"
        } else {
            "local"
        };
        let accounts = match var_or("EXTEND_ACCOUNTS_MODE", mode_default).trim() {
            "sdk" => AccountsMode::Sdk {
                app_secret: var("EXTEND_APP_SECRET").context(
                    "EXTEND_APP_SECRET is required: it is Extend's app secret from Silicon Apps, which Extend uses to \
                     introspect sign-ins, look up accounts and get proofs from Silicon Accounts",
                )?,
            },
            "local" if production => bail!(
                "EXTEND_ACCOUNTS_MODE=local is refused in production: the local stand-in signs its own access tokens. \
                 Set EXTEND_APP_SECRET and EXTEND_ACCOUNTS_WEBHOOK_SECRET instead (and SILICON_ACCOUNTS_BACKEND_URL \
                 for another Silicon Accounts than production's)."
            ),
            "local" => AccountsMode::Local,
            other => bail!("EXTEND_ACCOUNTS_MODE must be sdk or local, got {other:?}"),
        };
        let (accounts_backend_url, accounts_issuer) = match &accounts {
            AccountsMode::Sdk { .. } => {
                let url = address(endpoints::ACCOUNTS_BACKEND_VAR, endpoints::ACCOUNTS_BACKEND)?;
                let issuer = (url == endpoints::ACCOUNTS_BACKEND).then(|| endpoints::ACCOUNTS_ISSUER.to_owned());
                (url, issuer)
            }
            // The stand-in runs inside this server and is its own issuer.
            AccountsMode::Local => {
                let url = format!("{public_url}/dev/accounts");
                (url.clone(), Some(url))
            }
        };
        let app_id = var_or("EXTEND_APP_ID", extend_protocol::APP_ID).trim().to_owned();
        if app_id.is_empty()
            || !app_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            bail!("EXTEND_APP_ID must be an app id like extend, got {app_id:?}");
        }
        let webhook_secret = var("EXTEND_ACCOUNTS_WEBHOOK_SECRET");
        if production && webhook_secret.is_none() {
            bail!(
                "EXTEND_ACCOUNTS_WEBHOOK_SECRET is required in production: without it Extend refuses every Silicon Accounts \
                 webhook, so sign-outs, removed access, deleted accounts and custodian changes would never end access. \
                 Set it to the signing secret (whsec_…) of Extend's webhook in Silicon Accounts."
            );
        }
        let files = match var_or("EXTEND_FILES_MODE", if production { "briefcase" } else { "local" }).as_str() {
            "briefcase" => FilesMode::Briefcase {
                api_url: address(endpoints::BRIEFCASE_BACKEND_VAR, endpoints::BRIEFCASE_BACKEND)?,
                web_url: address(endpoints::BRIEFCASE_WEBSITE_VAR, endpoints::BRIEFCASE_WEBSITE)?,
            },
            "local" if production => bail!("EXTEND_FILES_MODE=local is refused in production"),
            "local" => FilesMode::Local,
            other => bail!("EXTEND_FILES_MODE must be briefcase or local, got {other:?}"),
        };
        let ting = match (
            var("EXTEND_TING_MODE").as_deref().map(str::trim),
            var(endpoints::TING_BACKEND_VAR),
        ) {
            (Some("local"), _) if production => bail!("EXTEND_TING_MODE=local is refused in production"),
            (Some("local"), _) => TingMode::Local,
            (Some("off"), _) => TingMode::Off,
            (Some("ting") | None, Some(url)) => TingMode::Ting {
                base_url: checked_url(endpoints::TING_BACKEND_VAR, &url)?,
            },
            (Some("ting"), None) => bail!(
                "EXTEND_TING_MODE=ting needs {} (Ting's backend)",
                endpoints::TING_BACKEND_VAR
            ),
            (None, None) => TingMode::Off,
            (Some(other), _) => bail!("EXTEND_TING_MODE must be ting, local or off, got {other:?}"),
        };
        let delegation_key = var("EXTEND_DELEGATION_ENCRYPTION_KEY")
            .map(|v| crate::proofs::GrantKey::parse(&v))
            .transpose()?;
        if production && delegation_key.is_none() {
            bail!(
                "EXTEND_DELEGATION_ENCRYPTION_KEY is required in production: Extend seals the Briefcase proof refresh tokens \
                 it keeps (so a file still self-destructs after a restart) with it. Set it to 32 random bytes as unpadded base64url."
            );
        }
        if production && var("EXTEND_POSTMARK_SERVER_TOKEN").is_none() {
            bail!(
                "EXTEND_POSTMARK_SERVER_TOKEN is required in production: without it `extend report` stores \
                 bug reports that nobody is ever emailed about. Set it to a Postmark server token that may \
                 send from bugs@teamofsilicons.com."
            );
        }
        let number = |name: &str, default: i64, min: i64| -> anyhow::Result<i64> {
            match var(name) {
                None => Ok(default),
                Some(v) => v
                    .trim()
                    .parse::<i64>()
                    .ok()
                    .filter(|n| *n >= min)
                    .with_context(|| format!("{name} must be a whole number of at least {min}, got {v:?}")),
            }
        };
        let tuning = Tuning {
            max_pairs_per_device: number("EXTEND_MAX_PAIRS_PER_DEVICE", Tuning::default().max_pairs_per_device, 1)?,
            // Two at least: one of them listens to the other copies all the time.
            database_connections: number(
                "EXTEND_DATABASE_CONNECTIONS",
                i64::from(Tuning::default().database_connections),
                2,
            )?
            .try_into()
            .context("EXTEND_DATABASE_CONNECTIONS is too large")?,
            stop_limit_s: number("EXTEND_STOP_LIMIT_S", 330, 1)?.unsigned_abs(),
            uploads_bucket: var("EXTEND_UPLOADS_BUCKET").map(|b| b.trim().to_owned()),
            s3_endpoint: var("EXTEND_S3_ENDPOINT")
                .map(|v| checked_url("EXTEND_S3_ENDPOINT", &v))
                .transpose()?,
            look_every: Tuning::default().look_every,
            ask_accounts_every: Tuning::default().ask_accounts_every,
            access_recheck_every: Tuning::default().access_recheck_every,
            access_recheck_limit: Tuning::default().access_recheck_limit,
        };
        if production && tuning.uploads_bucket.is_none() && var("EXTEND_DATA_DIR").is_none() {
            bail!(
                "EXTEND_UPLOADS_BUCKET is required in production: files a device sends wait there until they are in \
                 Briefcase, where every running copy can read them. (A single server that keeps them on its own disk \
                 sets EXTEND_DATA_DIR instead.)"
            );
        }
        let website_url = address(endpoints::EXTEND_WEBSITE_VAR, endpoints::EXTEND_WEBSITE)?;
        let cors_origins = var("EXTEND_CORS_ORIGINS")
            .map(|raw| {
                raw.split(',')
                    .map(|o| o.trim().trim_end_matches('/').to_owned())
                    .filter(|o| !o.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            environment,
            bind,
            database_url: var("EXTEND_DATABASE_URL").context("EXTEND_DATABASE_URL is required")?,
            public_url,
            docs_url: format!("{website_url}/docs"),
            website_url,
            contacts_url: address(endpoints::CONTACTS_BACKEND_VAR, endpoints::CONTACTS_BACKEND)?,
            organizations_url: address(endpoints::ORGANIZATIONS_BACKEND_VAR, endpoints::ORGANIZATIONS_BACKEND)?,
            repository_url: var_or(
                "EXTEND_REPOSITORY_URL",
                "https://github.com/teamofsilicons/silicon-extend",
            ),
            data_dir: PathBuf::from(var_or("EXTEND_DATA_DIR", "./data")),
            accounts_backend_url,
            accounts_issuer,
            app_id,
            accounts,
            webhook_secret,
            webhook_previous_secret: var("EXTEND_ACCOUNTS_WEBHOOK_PREVIOUS_SECRET"),
            delegation_key,
            files,
            ting,
            postmark_token: var("EXTEND_POSTMARK_SERVER_TOKEN"),
            postmark_url: checked_url(
                "EXTEND_POSTMARK_URL",
                &var_or("EXTEND_POSTMARK_URL", "https://api.postmarkapp.com"),
            )?,
            // No default: who gets them doesn't belong in public code. `build` warns when nobody is named.
            report_recipients: var("EXTEND_REPORT_RECIPIENTS")
                .unwrap_or_default()
                .split(',')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect(),
            device_app_min_version: var_or("EXTEND_DEVICE_APP_MIN_VERSION", "1.0.0"),
            trusted_proxies: {
                let mut networks = Vec::new();
                for name in TRUSTED_PROXY_VARIABLES {
                    for c in var(name)
                        .unwrap_or_default()
                        .split(',')
                        .filter(|c| !c.trim().is_empty())
                    {
                        networks.push(c.parse::<Cidr>().map_err(|e| anyhow::anyhow!("{name}: {e}"))?);
                    }
                }
                networks
            },
            cors_origins,
            tuning,
            obsolete: OBSOLETE_VARIABLES
                .iter()
                .chain(RENAMED_VARIABLES.iter().map(|(old, _)| old))
                .filter(|v| var(v).is_some())
                .map(|v| (*v).to_owned())
                .collect(),
        })
    }

    pub fn is_production(&self) -> bool {
        self.environment == Environment::Production
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn cfg(vars: &[(&str, &str)]) -> anyhow::Result<Config> {
        let map: HashMap<String, String> = vars.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        Config::from_lookup(|name| map.get(name).cloned())
    }

    const DB: (&str, &str) = ("EXTEND_DATABASE_URL", "postgres://x/y");

    #[test]
    fn an_unset_mode_is_refused_instead_of_becoming_development() {
        let err = cfg(&[DB]).unwrap_err().to_string();
        assert!(err.contains("EXTEND_ENVIRONMENT is not set"), "{err}");
        assert!(err.contains("EXTEND_ENVIRONMENT=production"), "{err}");
        let err = cfg(&[DB, ("EXTEND_ENVIRONMENT", "   ")]).unwrap_err().to_string();
        assert!(err.contains("is not set"), "{err}");
        let err = cfg(&[DB, ("EXTEND_ENVIRONMENT", "prod")]).unwrap_err().to_string();
        assert!(err.contains("must be development, test or production"), "{err}");
        assert_eq!(
            cfg(&[DB, ("EXTEND_ENVIRONMENT", "development")]).unwrap().environment,
            Environment::Development
        );
    }

    fn production(extra: &[(&'static str, &'static str)]) -> anyhow::Result<Config> {
        let mut vars = vec![
            DB,
            ("EXTEND_ENVIRONMENT", "production"),
            (
                "EXTEND_DELEGATION_ENCRYPTION_KEY",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            ),
            ("EXTEND_APP_SECRET", "sa_app_extend_x"),
            ("EXTEND_POSTMARK_SERVER_TOKEN", "pm_x"),
            ("EXTEND_UPLOADS_BUCKET", "extend-uploads"),
        ];
        vars.extend_from_slice(extra);
        cfg(&vars)
    }

    const WEBHOOK: (&str, &str) = ("EXTEND_ACCOUNTS_WEBHOOK_SECRET", "whsec_x");

    #[test]
    fn production_needs_the_accounts_webhook_secret() {
        let err = production(&[]).unwrap_err().to_string();
        assert!(
            err.contains("EXTEND_ACCOUNTS_WEBHOOK_SECRET is required in production"),
            "{err}"
        );
        let ok = production(&[WEBHOOK, ("EXTEND_ACCOUNTS_WEBHOOK_PREVIOUS_SECRET", "whsec_old")]).unwrap();
        assert_eq!(ok.webhook_secret.as_deref(), Some("whsec_x"));
        assert_eq!(ok.webhook_previous_secret.as_deref(), Some("whsec_old"));
        assert!(matches!(ok.accounts, AccountsMode::Sdk { .. }));
        assert_eq!(ok.app_id, "extend");
        // Ting is off unless its URL is set.
        assert_eq!(ok.ting, TingMode::Off);
        let on = production(&[
            WEBHOOK,
            ("SILICON_TING_BACKEND_URL", "https://backend.ting.teamofsilicons.com/"),
        ])
        .unwrap();
        assert_eq!(
            on.ting,
            TingMode::Ting {
                base_url: "https://backend.ting.teamofsilicons.com".into()
            }
        );
    }

    #[test]
    fn production_needs_a_place_for_uploads() {
        let without = |extra: &[(&'static str, &'static str)]| {
            let mut vars = vec![WEBHOOK, ("EXTEND_UPLOADS_BUCKET", " ")];
            vars.extend_from_slice(extra);
            production(&vars)
        };
        let err = without(&[]).unwrap_err().to_string();
        assert!(err.contains("EXTEND_UPLOADS_BUCKET is required in production"), "{err}");
        // A single server with a disk of its own, as before.
        let one = without(&[("EXTEND_DATA_DIR", "/var/lib/extend/data")]).unwrap();
        assert_eq!(one.tuning.uploads_bucket, None);
        let t = production(&[WEBHOOK]).unwrap().tuning;
        assert_eq!(t.uploads_bucket.as_deref(), Some("extend-uploads"));
        assert_eq!((t.database_connections, t.stop_limit_s), (5, 330));
        assert!(production(&[WEBHOOK, ("EXTEND_DATABASE_CONNECTIONS", "1")]).is_err());
    }

    #[test]
    fn who_gets_bug_reports_is_only_what_is_set() {
        assert!(production(&[WEBHOOK]).unwrap().report_recipients.is_empty());
        let named = production(&[
            WEBHOOK,
            ("EXTEND_REPORT_RECIPIENTS", " one@example.org, ,two@example.org "),
        ])
        .unwrap();
        assert_eq!(named.report_recipients, ["one@example.org", "two@example.org"]);
    }

    #[test]
    fn production_needs_its_app_secret() {
        let err = cfg(&[DB, ("EXTEND_ENVIRONMENT", "production")])
            .unwrap_err()
            .to_string();
        assert!(err.contains("EXTEND_APP_SECRET is required"), "{err}");
    }

    #[test]
    fn addresses_have_defaults_and_each_can_be_changed() {
        let c = production(&[WEBHOOK]).unwrap();
        assert_eq!(c.public_url, "https://backend.extend.teamofsilicons.com");
        assert_eq!(c.website_url, "https://extend.teamofsilicons.com");
        assert_eq!(c.docs_url, "https://extend.teamofsilicons.com/docs");
        assert_eq!(c.contacts_url, "https://backend.contacts.teamofsilicons.com");
        assert_eq!(c.organizations_url, "https://backend.organizations.teamofsilicons.com");
        assert_eq!(c.accounts_backend_url, "https://backend.accounts.teamofsilicons.com");
        // Tokens are issued under the Accounts' name, never under its backend address.
        assert_eq!(
            c.accounts_issuer.as_deref(),
            Some("https://accounts.teamofsilicons.com")
        );
        assert_eq!(
            c.files,
            FilesMode::Briefcase {
                api_url: "https://backend.briefcase.teamofsilicons.com".into(),
                web_url: "https://briefcase.teamofsilicons.com".into(),
            }
        );

        let c = production(&[
            WEBHOOK,
            ("SILICON_EXTEND_BACKEND_URL", "https://backend.extend.example.com/"),
            ("SILICON_EXTEND_URL", "https://extend.example.com/"),
            ("SILICON_CONTACTS_BACKEND_URL", "https://backend.contacts.example.com"),
            (
                "SILICON_ORGANIZATIONS_BACKEND_URL",
                "https://backend.organizations.example.com",
            ),
            ("SILICON_BRIEFCASE_BACKEND_URL", "https://backend.briefcase.example.com"),
            ("SILICON_BRIEFCASE_URL", "https://briefcase.example.com"),
            ("SILICON_ACCOUNTS_BACKEND_URL", "https://backend.accounts.example.com/"),
        ])
        .unwrap();
        assert_eq!(c.public_url, "https://backend.extend.example.com");
        assert_eq!(c.docs_url, "https://extend.example.com/docs");
        assert_eq!(c.contacts_url, "https://backend.contacts.example.com");
        assert_eq!(c.organizations_url, "https://backend.organizations.example.com");
        assert_eq!(c.accounts_backend_url, "https://backend.accounts.example.com");
        assert_eq!(c.accounts_issuer, None, "another Accounts says its own issuer");
        assert_eq!(
            c.files,
            FilesMode::Briefcase {
                api_url: "https://backend.briefcase.example.com".into(),
                web_url: "https://briefcase.example.com".into(),
            }
        );
    }

    #[test]
    fn addresses_are_https_except_on_this_machine() {
        for name in [
            "SILICON_ACCOUNTS_BACKEND_URL",
            "SILICON_BRIEFCASE_BACKEND_URL",
            "SILICON_CONTACTS_BACKEND_URL",
            "SILICON_ORGANIZATIONS_BACKEND_URL",
            "SILICON_TING_BACKEND_URL",
        ] {
            let err = production(&[WEBHOOK, (name, "http://backend.example.com")])
                .unwrap_err()
                .to_string();
            assert!(
                err.contains(name) && err.contains("plain http is allowed only for this machine"),
                "{err}"
            );
            assert!(
                production(&[WEBHOOK, (name, "http://127.0.0.1:9589")]).is_ok(),
                "{name}"
            );
        }
        let err = production(&[WEBHOOK, ("SILICON_EXTEND_BACKEND_URL", "http://127.0.0.1:8480")])
            .unwrap_err()
            .to_string();
        assert!(err.contains("must be https in production"), "{err}");
    }

    #[test]
    fn an_address_under_its_old_name_stops_the_start() {
        for (old, new) in RENAMED_VARIABLES {
            let err = production(&[WEBHOOK, (*old, "https://somewhere.example.com")])
                .unwrap_err()
                .to_string();
            assert!(
                err.contains(&format!("{old} is set to")) && err.contains(&format!("Set {new}")),
                "{err}"
            );
        }
        // Set under both names (a server that can still be rolled back): the new one counts.
        let c = production(&[
            WEBHOOK,
            ("ACCOUNTS_URL", "https://old.example.com"),
            ("SILICON_ACCOUNTS_BACKEND_URL", "https://new.example.com"),
        ])
        .unwrap();
        assert_eq!(c.accounts_backend_url, "https://new.example.com");
        assert_eq!(c.obsolete, vec!["ACCOUNTS_URL".to_owned()]);
    }

    #[test]
    fn production_needs_the_postmark_token_and_the_delegation_key() {
        let err = cfg(&[
            DB,
            ("EXTEND_ENVIRONMENT", "production"),
            (
                "EXTEND_DELEGATION_ENCRYPTION_KEY",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            ),
            ("EXTEND_APP_SECRET", "sa_app_extend_x"),
            WEBHOOK,
        ])
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("EXTEND_POSTMARK_SERVER_TOKEN is required in production"),
            "{err}"
        );
        let err = cfg(&[
            DB,
            ("EXTEND_ENVIRONMENT", "production"),
            ("EXTEND_APP_SECRET", "sa_app_extend_x"),
            ("EXTEND_POSTMARK_SERVER_TOKEN", "pm_x"),
            WEBHOOK,
        ])
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("EXTEND_DELEGATION_ENCRYPTION_KEY is required in production"),
            "{err}"
        );
        let dev = cfg(&[DB, ("EXTEND_ENVIRONMENT", "development")]).unwrap();
        assert!(dev.postmark_token.is_none());
        assert_eq!(dev.accounts, AccountsMode::Local);
        assert_eq!(dev.public_url, "http://127.0.0.1:8480");
        assert_eq!(dev.accounts_backend_url, "http://127.0.0.1:8480/dev/accounts");
        assert_eq!(
            dev.accounts_issuer.as_deref(),
            Some("http://127.0.0.1:8480/dev/accounts")
        );
    }

    #[test]
    fn the_docker_image_defaults_to_production() {
        // The pod's image, and the single server's.
        for dockerfile in [
            include_str!("../../../Dockerfile"),
            include_str!("../../../deploy/aws/Dockerfile"),
        ] {
            let (_, runtime) = dockerfile.rsplit_once("\nFROM ").expect("a runtime stage");
            assert!(runtime.contains("EXTEND_ENVIRONMENT=production"), "{runtime}");
            assert!(
                !dockerfile.contains("vendor/silicon-iam-client"),
                "the image builds without the IAM client"
            );
        }
    }

    #[test]
    fn photo_links_saved_long_ago_are_translated_when_read() {
        let c = production(&[WEBHOOK]).unwrap();
        let read = |saved: &str| c.photo_link(Some(saved.to_owned())).unwrap();
        assert_eq!(
            read("https://accounts.teamofsilicons.com/v1/photos/a1b2?v=3"),
            "https://backend.accounts.teamofsilicons.com/v1/photos/a1b2?v=3"
        );
        for untouched in [
            "https://backend.accounts.teamofsilicons.com/v1/photos/a1b2",
            "https://accounts.teamofsilicons.com/people/a1b2",
            "https://accounts.teamofsilicons.com.example.com/v1/photos/a1b2",
            "http://accounts.teamofsilicons.com/v1/photos/a1b2",
            "https://example.com/?next=https://accounts.teamofsilicons.com/v1/photos/a1b2",
        ] {
            assert_eq!(read(untouched), untouched);
        }
        assert_eq!(c.photo_link(None), None);
    }

    #[test]
    fn production_refuses_every_local_stand_in() {
        for (name, value) in [
            ("EXTEND_ACCOUNTS_MODE", "local"),
            ("EXTEND_FILES_MODE", "local"),
            ("EXTEND_TING_MODE", "local"),
        ] {
            let err = production(&[WEBHOOK, (name, value)]).unwrap_err().to_string();
            assert!(err.contains("refused in production"), "{name}: {err}");
        }
    }

    #[test]
    fn variables_from_before_silicon_accounts_are_reported() {
        let c = cfg(&[
            DB,
            ("EXTEND_ENVIRONMENT", "development"),
            ("EXTEND_IAM_APP_SECRET", "ask_x"),
            ("EXTEND_HONEYCOMB_SERVICE_TOKEN", "hck_x"),
            ("EXTEND_SPACE_STATION_KEY", "ssk_x"),
        ])
        .unwrap();
        assert_eq!(
            c.obsolete,
            vec![
                "EXTEND_IAM_APP_SECRET".to_owned(),
                "EXTEND_HONEYCOMB_SERVICE_TOKEN".to_owned(),
                "EXTEND_SPACE_STATION_KEY".to_owned()
            ]
        );
    }

    fn forwarded(values: &[&str]) -> axum::http::HeaderMap {
        let mut h = axum::http::HeaderMap::new();
        for v in values {
            h.append("x-forwarded-for", v.parse().unwrap());
        }
        h
    }

    #[test]
    fn cidr_blocks_parse_and_match() {
        let net: Cidr = "172.30.87.0/24".parse().unwrap();
        assert!(net.contains("172.30.87.2".parse().unwrap()));
        assert!(net.contains("::ffff:172.30.87.9".parse().unwrap()));
        assert!(!net.contains("172.30.88.2".parse().unwrap()));
        let one: Cidr = "10.0.0.5".parse().unwrap();
        assert!(one.contains("10.0.0.5".parse().unwrap()) && !one.contains("10.0.0.6".parse().unwrap()));
        let all: Cidr = "0.0.0.0/0".parse().unwrap();
        assert!(all.contains("8.8.8.8".parse().unwrap()));
        let v6: Cidr = "fd00::/8".parse().unwrap();
        assert!(v6.contains("fd12::1".parse().unwrap()) && !v6.contains("10.0.0.1".parse().unwrap()));
        for bad in ["172.30.87.0/33", "nope", "fd00::/129", "1.2.3.4/x"] {
            assert!(bad.parse::<Cidr>().is_err(), "{bad}");
        }
    }

    #[test]
    fn forwarded_for_is_believed_only_from_a_trusted_proxy() {
        let caddy: std::net::IpAddr = "172.30.87.3".parse().unwrap();
        let trusted = vec!["172.30.87.0/24".parse::<Cidr>().unwrap()];
        let spoofed = forwarded(&["1.1.1.1, 203.0.113.9"]);
        // No proxies configured: the peer is the client whatever the header says.
        assert_eq!(client_ip(caddy, &spoofed, &[]), caddy);
        // A peer outside the trusted block can't choose its address.
        let direct: std::net::IpAddr = "198.51.100.7".parse().unwrap();
        assert_eq!(client_ip(direct, &spoofed, &trusted), direct);
        // Behind Caddy the right-most untrusted hop is the client; the client-written part is ignored.
        assert_eq!(
            client_ip(caddy, &spoofed, &trusted),
            "203.0.113.9".parse::<std::net::IpAddr>().unwrap()
        );
        assert_eq!(
            client_ip(caddy, &forwarded(&["1.1.1.1", "203.0.113.9, 172.30.87.4"]), &trusted),
            "203.0.113.9".parse::<std::net::IpAddr>().unwrap()
        );
        // Missing or unreadable header: fall back to the peer.
        assert_eq!(client_ip(caddy, &axum::http::HeaderMap::new(), &trusted), caddy);
        assert_eq!(client_ip(caddy, &forwarded(&["garbage"]), &trusted), caddy);
        // Nobody is counted by the proxy's own address.
        assert_eq!(visitor_ip(caddy, &axum::http::HeaderMap::new(), &trusted), None);
        assert_eq!(visitor_ip(caddy, &forwarded(&["garbage"]), &trusted), None);
        assert_eq!(visitor_ip(caddy, &forwarded(&["172.30.87.4"]), &trusted), None);
        assert_eq!(
            visitor_ip(caddy, &spoofed, &trusted),
            Some("203.0.113.9".parse().unwrap())
        );
        assert_eq!(visitor_ip(direct, &spoofed, &trusted), Some(direct));
    }

    #[test]
    fn tuning_has_the_accepted_defaults_and_reads_the_environment() {
        let dev = [DB, ("EXTEND_ENVIRONMENT", "development")];
        let t = cfg(&dev).unwrap().tuning;
        assert_eq!(t, Tuning::default());
        assert_eq!(t.max_pairs_per_device, 8);
        let t = cfg(&[dev[0], dev[1], ("EXTEND_MAX_PAIRS_PER_DEVICE", "3")])
            .unwrap()
            .tuning;
        assert_eq!(t.max_pairs_per_device, 3);
        let err = cfg(&[dev[0], dev[1], ("EXTEND_MAX_PAIRS_PER_DEVICE", "0")])
            .unwrap_err()
            .to_string();
        assert!(err.contains("EXTEND_MAX_PAIRS_PER_DEVICE"), "{err}");
    }

    #[test]
    fn trusted_proxies_come_from_the_environment() {
        let dev = [DB, ("EXTEND_ENVIRONMENT", "development")];
        assert!(cfg(&dev).unwrap().trusted_proxies.is_empty());
        let c = cfg(&[
            dev[0],
            dev[1],
            ("EXTEND_TRUSTED_PROXY_CIDRS", "172.30.87.0/24, 10.0.0.5"),
        ])
        .unwrap();
        assert_eq!(c.trusted_proxies.len(), 2);
        let both = cfg(&[
            dev[0],
            dev[1],
            ("TRUSTED_PROXY_NETWORKS", "10.20.0.0/16,fd00::/8"),
            ("EXTEND_TRUSTED_PROXY_CIDRS", "10.0.0.5"),
        ])
        .unwrap();
        assert_eq!(both.trusted_proxies.len(), 3);
        let err = cfg(&[dev[0], dev[1], ("TRUSTED_PROXY_NETWORKS", "10.0.0.0/40")])
            .unwrap_err()
            .to_string();
        assert!(err.contains("TRUSTED_PROXY_NETWORKS"), "{err}");
        let err = cfg(&[dev[0], dev[1], ("EXTEND_TRUSTED_PROXY_CIDRS", "172.30.87.0/40")])
            .unwrap_err()
            .to_string();
        assert!(err.contains("EXTEND_TRUSTED_PROXY_CIDRS"), "{err}");
    }
}

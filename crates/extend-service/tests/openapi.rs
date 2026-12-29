//! `/openapi.json` (written in `web/public/reference/api.yaml`) names what the router serves, no
//! more and no less.

use std::collections::BTreeSet;

const METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];

/// Path parameters may be named differently.
fn plain(path: &str) -> String {
    path.split('/')
        .map(|part| if part.starts_with('{') { "{}" } else { part })
        .collect::<Vec<_>>()
        .join("/")
}

/// Every `.route("<path>", get(…).post(…))` of the router, the account API under its public name.
fn served() -> BTreeSet<(String, String)> {
    let source = include_str!("../src/routes/mod.rs");
    let source = &source[source.find("pub fn router(").unwrap()..source.find("async fn one_name(").unwrap()];
    let mut out = BTreeSet::new();
    for route in source.split(".route(").skip(1) {
        let path = route.split('"').nth(1).unwrap();
        // Development stand-ins, and the answer every retired address gets.
        if path.starts_with("/dev/") || path.contains("{*") {
            continue;
        }
        let path = match path.strip_prefix("/api/v2/") {
            Some(rest) => format!("/v1/{rest}"),
            None => path.to_owned(),
        };
        let before = out.len();
        for method in METHODS {
            let called = route.match_indices(&format!("{method}(")).any(|(at, _)| {
                // `get(`, not `target(` or a handler named `devices::get(`.
                !route[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == ':')
            });
            if called {
                out.insert((plain(&path), method.to_owned()));
            }
        }
        assert!(out.len() > before, "no method read for {path}");
    }
    out
}

#[test]
fn the_public_document_names_every_route_and_no_other() {
    let document: serde_json::Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/openapi.json"))).unwrap();
    let mut documented = BTreeSet::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        for method in METHODS.iter().filter(|m| item.get(**m).is_some()) {
            documented.insert((plain(path), (*method).to_owned()));
        }
    }
    let served = served();
    assert!(served.len() > 60, "only {} routes were read", served.len());
    let missing: Vec<_> = served.difference(&documented).collect();
    let gone: Vec<_> = documented.difference(&served).collect();
    assert!(
        missing.is_empty() && gone.is_empty(),
        "served but not documented: {missing:#?}\ndocumented but not served: {gone:#?}"
    );
}

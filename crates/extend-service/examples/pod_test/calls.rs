//! Every call of the API at least once over HTTP, each in four cases: as it is meant, without a
//! sign-in, with somebody else's sign-in, and with wrong input. The calls take turns between the
//! two copies. The list comes from the router's own source: a route nobody called here is a failure.

use std::collections::BTreeSet;

use super::*;

/// The router, as compiled into the server.
const ROUTER: &str = include_str!("../../src/routes/mod.rs");

/// `METHOD route` of every route in the router.
fn routes() -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    for chunk in ROUTER.split(".route(").skip(1) {
        let end = [".fallback(", ".merge(", ".layer(", "// ──"]
            .iter()
            .filter_map(|e| chunk.find(e))
            .min()
            .unwrap_or(chunk.len());
        let chunk = &chunk[..end];
        let Some(path) = chunk.split('"').nth(1) else { continue };
        let handlers = &chunk[chunk.find(path).unwrap_or(0) + path.len()..];
        for method in ["get", "post", "put", "patch", "delete", "any"] {
            let call = format!("{method}(");
            let named = handlers
                .match_indices(&call)
                .any(|(at, _)| !handlers[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == ':'));
            if named {
                all.insert(format!("{} {path}", method.to_uppercase()));
            }
        }
    }
    all
}

struct Calls<'a> {
    t: &'a Test,
    seen: BTreeSet<String>,
    wrong: Vec<String>,
    made: usize,
}

/// One route and the values in its path.
#[derive(Clone, Copy)]
struct Route<'a> {
    method: &'a str,
    route: &'a str,
    values: &'a [&'a str],
}

fn r<'a>(method: &'a str, route: &'a str, values: &'a [&'a str]) -> Route<'a> {
    Route { method, route, values }
}

impl Route<'_> {
    fn path(&self) -> String {
        let mut values = self.values.iter();
        self.route
            .split('/')
            .map(|p| {
                if p.starts_with('{') {
                    values.next().copied().unwrap_or("missing")
                } else {
                    p
                }
            })
            .collect::<Vec<_>>()
            .join("/")
    }
}

/// Somebody else's sign-in, and what they get.
type Stranger<'a> = Option<(&'a str, &'a [u16])>;
/// A wrong path, query or body, and what it gets.
type Wrong<'a> = Option<(String, Option<Value>, &'a [u16])>;

impl Calls<'_> {
    async fn send(
        &self,
        copy: usize,
        method: &str,
        path: &str,
        auth: &str,
        body: Option<Value>,
    ) -> anyhow::Result<(u16, String)> {
        let mut q = self
            .t
            .http
            .request(method.parse()?, format!("{}{path}", self.t.copies[copy]));
        if !auth.is_empty() {
            q = q.header("authorization", auth);
        }
        if let Some(b) = body {
            q = q.json(&b);
        }
        let r = q.send().await?;
        let status = r.status().as_u16();
        Ok((status, String::from_utf8_lossy(&r.bytes().await?).into_owned()))
    }

    async fn call(
        &mut self,
        what: &str,
        r: Route<'_>,
        path: &str,
        auth: &str,
        body: Option<Value>,
        want: &[u16],
    ) -> Value {
        let copy = self.made % 2;
        self.made += 1;
        self.seen.insert(format!("{} {}", r.method, r.route));
        match self.send(copy, r.method, path, auth, body).await {
            Ok((status, answer)) => {
                if !want.contains(&status) {
                    let answer = serde_json::from_str(&answer).map_or(answer.clone(), |v| hidden(&v).to_string());
                    self.wrong.push(format!(
                        "{} {path} {what}: {status} instead of {want:?}: {answer:.300}",
                        r.method
                    ));
                } else if status >= 400 && answer.is_empty() {
                    self.wrong
                        .push(format!("{} {path} {what}: {status} without saying why", r.method));
                }
                serde_json::from_str(&answer).unwrap_or_default()
            }
            Err(e) => {
                self.wrong.push(format!("{} {path} {what}: {e:#}", r.method));
                Value::Null
            }
        }
    }

    /// The four cases of one call. The one that is meant comes last, because it changes things.
    async fn four(
        &mut self,
        r: Route<'_>,
        me: &str,
        stranger: Stranger<'_>,
        wrong: Wrong<'_>,
        body: Option<Value>,
        want: u16,
    ) -> Value {
        let path = r.path();
        self.call("without a sign-in", r, &path, "", body.clone(), &[401]).await;
        if let Some((who, get)) = stranger {
            self.call("with somebody else's sign-in", r, &path, who, body.clone(), get)
                .await;
        }
        if let Some((path, body, get)) = wrong {
            self.call("with wrong input", r, &path, me, body, get).await;
        }
        self.call("as it is meant", r, &path, me, body, &[want]).await
    }
}

fn data(kind: &str, data: Value) -> Option<Value> {
    Some(json!({"type": kind, "data": data}))
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("missing").to_owned()
}

/// A device, paired by `owner`, and its key.
async fn paired(c: &mut Calls<'_>, owner: &str, os: &str, claim: Value) -> anyhow::Result<(String, String)> {
    let enroll = r("POST", "/api/v1/enrollments", &[]);
    let e = c
        .call(
            "a device",
            enroll,
            "/api/v1/enrollments",
            "",
            data("enrollment", json!({"os": os, "app_version": "1.2.0"})),
            &[201],
        )
        .await;
    let mut claim = claim;
    claim["pairing_code"] = e["data"]["pairing_code"].clone();
    let p = c
        .call(
            "a device",
            r("POST", "/api/v2/pairings", &[]),
            "/api/v2/pairings",
            owner,
            data("pairing", claim),
            &[201],
        )
        .await;
    let secret = format!("Extend-Enrollment {}", text(&e["data"]["enrollment_secret"]));
    let id = text(&e["data"]["enrollment_id"]);
    let state = c
        .call(
            "a device",
            r("GET", "/api/v1/enrollments/{enrollment_id}", &[]),
            &format!("/api/v1/enrollments/{id}"),
            &secret,
            None,
            &[200],
        )
        .await;
    Ok((text(&p["data"]["device_id"]), text(&state["data"]["device_credential"])))
}

/// Opens a socket; the status when it is refused.
async fn socket(url: &str, auth: &str) -> Result<Socket, u16> {
    let mut req = url.replacen("http", "ws", 1).into_client_request().expect("a url");
    if !auth.is_empty() {
        req.headers_mut()
            .insert("authorization", auth.parse().expect("a header"));
    }
    match tokio_tungstenite::connect_async(req).await {
        Ok((ws, _)) => Ok(ws),
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) => Err(r.status().as_u16()),
        Err(_) => Err(0),
    }
}

pub async fn run(t: &Arc<Test>) -> anyhow::Result<()> {
    t.ask("start 1").await?;
    if t.copies[0] != t.copies[1] {
        t.ask("start 2").await?;
    }
    t.until_ready(0).await?;
    t.until_ready(1).await?;
    let bearer = |who: &str| t.token(who).map(|t| format!("Bearer {t}"));
    let (alice, bob, chef, sous, stray) = (
        bearer("c:alice")?,
        bearer("c:bob")?,
        bearer("si:chef")?,
        bearer("si:sous")?,
        bearer("si:stray")?,
    );
    let gone = Uuid::now_v7().to_string();
    let mut c = Calls {
        t,
        seen: BTreeSet::new(),
        wrong: Vec::new(),
        made: 0,
    };

    // Before anybody paired: a device that has a key proves that the data is missing. It must not be
    // told that it isn't paired, because installed apps then forget their pairing for good.
    let unknown = format!(
        "Extend-Device {}",
        extend_protocol::ids::new_secret(extend_protocol::ids::DEVICE_CREDENTIAL_PREFIX)
    );
    c.call(
        "on an empty database",
        r("GET", "/api/v1/device", &[]),
        "/api/v1/device",
        &unknown,
        None,
        &[503],
    )
    .await;
    let got = socket(&format!("{}/api/v1/device/connect", t.copies[0]), &unknown)
        .await
        .err();
    if got != Some(503) {
        c.wrong.push(format!(
            "the device socket on an empty database gave {got:?} instead of 503"
        ));
    }

    // Open to everybody.
    for (path, want) in [
        ("/healthz", 200),
        ("/readyz", 200),
        ("/live", 204),
        ("/ready", 204),
        ("/openapi.json", 200),
        ("/api/v1/contracts", 200),
        ("/api/v2/contracts", 200),
        ("/api/v2/accounts", 200),
    ] {
        c.call("open to everybody", r("GET", path, &[]), path, "", None, &[want])
            .await;
        c.call(
            "with a made-up sign-in",
            r("GET", path, &[]),
            path,
            "Bearer nonsense",
            None,
            &[want],
        )
        .await;
    }
    c.seen.insert("GET /api/version".into());
    for (versions, want) in [("1,2", 200u16), ("2", 200), ("99", 400)] {
        let q = t.http.get(format!("{}/api/version", t.copies[0]));
        let got = q
            .header(extend_protocol::SUPPORTED_VERSIONS_HEADER, versions)
            .send()
            .await?
            .status()
            .as_u16();
        if got != want {
            c.wrong
                .push(format!("/api/version for {versions:?} gave {got} instead of {want}"));
        }
    }
    for (method, path) in [("GET", "/api/v1/devices"), ("POST", "/api/v1/sessions")] {
        c.call("retired", r(method, "/api/v1/{*rest}", &[]), path, &alice, None, &[410])
            .await;
    }
    c.seen.insert("ANY /api/v1/{*rest}".into());

    // Pairing.
    let enroll = r("POST", "/api/v1/enrollments", &[]);
    c.call(
        "with wrong input",
        enroll,
        "/api/v1/enrollments",
        "",
        data("enrollment", json!({"os": "toaster", "app_version": "1.2.0"})),
        &[400, 422],
    )
    .await;
    c.call(
        "too old",
        enroll,
        "/api/v1/enrollments",
        "",
        data("enrollment", json!({"os": "macos", "app_version": "0.9.0"})),
        &[426],
    )
    .await;
    let e = c
        .call(
            "as it is meant",
            enroll,
            "/api/v1/enrollments",
            "",
            data("enrollment", json!({"os": "macos", "app_version": "1.2.0"})),
            &[201],
        )
        .await;
    let (eid, secret) = (
        text(&e["data"]["enrollment_id"]),
        format!("Extend-Enrollment {}", text(&e["data"]["enrollment_secret"])),
    );
    let other = format!(
        "{}{}",
        &secret[..secret.len() - 4],
        if secret.ends_with("aaaa") { "bbbb" } else { "aaaa" }
    );
    let values = [eid.as_str()];
    let waiting = r("GET", "/api/v1/enrollments/{enrollment_id}", &values);
    c.four(
        waiting,
        &secret,
        Some((&other, &[401, 404])),
        Some((format!("/api/v1/enrollments/{gone}"), None, &[404])),
        None,
        200,
    )
    .await;
    let connect = format!("{}/api/v1/enrollments/{eid}/connect", t.copies[1]);
    c.seen.insert("GET /api/v1/enrollments/{enrollment_id}/connect".into());
    for (auth, want) in [("", 401), (other.as_str(), 404)] {
        let got = socket(&connect, auth).await.err();
        if got != Some(want) {
            c.wrong.push(format!(
                "the pairing socket with {auth:?} gave {got:?} instead of {want}"
            ));
        }
    }
    match socket(&connect, &secret).await {
        Ok(mut ws) => {
            let first = ws.next().await;
            if !matches!(&first, Some(Ok(Message::Text(m))) if m.contains("pairing_code")) {
                c.wrong
                    .push(format!("the pairing socket's first message was {first:?}"));
            }
        }
        Err(status) => c.wrong.push(format!("the pairing socket was refused with {status}")),
    }
    c.four(
        r("DELETE", "/api/v1/enrollments/{enrollment_id}", &values),
        &secret,
        Some((&other, &[401, 404])),
        None,
        None,
        204,
    )
    .await;
    let pairings = r("POST", "/api/v2/pairings", &[]);
    let claim = json!({"pairing_code": "ZZ99", "name": "Mac", "silicon_ids": []});
    c.call(
        "without a sign-in",
        pairings,
        "/api/v2/pairings",
        "",
        data("pairing", claim.clone()),
        &[401],
    )
    .await;
    c.call(
        "as a Silicon",
        pairings,
        "/api/v2/pairings",
        &chef,
        data("pairing", claim.clone()),
        &[403],
    )
    .await;
    c.call(
        "with wrong input",
        pairings,
        "/api/v2/pairings",
        &bob,
        data("pairing", claim),
        &[422],
    )
    .await;
    let guess = json!({"pairing_code": "000000", "name": "Mac", "silicon_ids": []});
    c.call(
        "with a wrong code",
        pairings,
        "/api/v2/pairings",
        &bob,
        data("pairing", guess),
        &[404],
    )
    .await;
    let (mac, key) = paired(
        &mut c,
        &alice,
        "macos",
        json!({"name": "Mac", "silicon_ids": ["si:chef"]}),
    )
    .await?;
    let (broken, broken_key) = paired(&mut c, &alice, "linux", json!({"name": "Broken", "silicon_ids": []})).await?;
    let (shared, _) = paired(
        &mut c,
        &alice,
        "macos",
        json!({"name": "Studio Mac", "organization_id": "studio", "silicon_ids": []}),
    )
    .await?;
    let d = Device::new(Some(0));
    tokio::spawn(device(
        d.clone(),
        t.copies.clone(),
        Balancer::both(),
        key.clone(),
        t.http.clone(),
    ));
    let b = Device::new(Some(1));
    *b.setup.lock().unwrap() = json!({"state": "needs_carbon", "steps": [{"key": "engine", "title": "Engine", "status": "failed", "error": "It did not start."}]});
    tokio::spawn(device(
        b.clone(),
        t.copies.clone(),
        Balancer::both(),
        broken_key.clone(),
        t.http.clone(),
    ));
    d.connected().await?;
    b.connected().await?;

    // Who is there.
    let mine = |name: &'static str| r("GET", name, &[]);
    c.four(mine("/api/v2/me"), &alice, None, None, None, 200).await;
    c.four(mine("/api/v2/organizations"), &alice, None, None, None, 200)
        .await;
    c.four(
        mine("/api/v2/accounts/lookup"),
        &alice,
        None,
        Some(("/api/v2/accounts/lookup".into(), None, &[422])),
        None,
        422,
    )
    .await;
    c.call(
        "as it is meant",
        mine("/api/v2/accounts/lookup"),
        "/api/v2/accounts/lookup?id=si:chef",
        &alice,
        None,
        &[200],
    )
    .await;
    c.four(
        mine("/api/v2/people"),
        &alice,
        None,
        Some(("/api/v2/people?limit=0".into(), None, &[422])),
        None,
        200,
    )
    .await;
    c.call(
        "without a sign-in",
        mine("/api/v2/people/resolve"),
        "/api/v2/people/resolve?id=c:bob",
        "",
        None,
        &[401],
    )
    .await;
    c.call(
        "with wrong input",
        mine("/api/v2/people/resolve"),
        "/api/v2/people/resolve?id=c:nobody-at-all",
        &alice,
        None,
        &[404, 422],
    )
    .await;
    c.call(
        "as it is meant",
        mine("/api/v2/people/resolve"),
        "/api/v2/people/resolve?id=c:bob",
        &alice,
        None,
        &[200],
    )
    .await;

    // Contacts: nothing before the person connected them.
    let contacts = r("GET", "/api/v2/contacts", &[]);
    c.call("not connected", contacts, "/api/v2/contacts", &alice, None, &[403])
        .await;
    c.four(
        r("PUT", "/api/v2/contacts/connection", &[]),
        &alice,
        None,
        Some((
            "/api/v2/contacts/connection".into(),
            data("connection", json!({"enabled": "maybe"})),
            &[422],
        )),
        data("connection", json!({"enabled": true})),
        200,
    )
    .await;
    c.four(mine("/api/v2/contacts/connection"), &alice, None, None, None, 200)
        .await;
    c.four(
        contacts,
        &alice,
        Some((&bob, &[403])),
        Some(("/api/v2/contacts?limit=500".into(), None, &[422])),
        None,
        200,
    )
    .await;
    c.four(
        r("POST", "/api/v2/contacts", &[]),
        &alice,
        Some((&bob, &[403])),
        Some((
            "/api/v2/contacts".into(),
            data("contact", json!({"id": "c:bob", "name": "", "trust": 1})),
            &[422],
        )),
        data("contact", json!({"id": "c:bob", "name": "Bob", "trust": 5})),
        200,
    )
    .await;
    c.four(
        r("GET", "/api/v2/contacts/photos/{id}", &[&gone]),
        &alice,
        Some((&bob, &[403])),
        Some(("/api/v2/contacts/photos/none".into(), None, &[400])),
        None,
        200,
    )
    .await;

    // A device and its settings.
    let no_device = "/api/v2/devices/d_none";
    let dev = [mac.as_str()];
    c.four(
        mine("/api/v2/devices"),
        &alice,
        None,
        Some(("/api/v2/devices?limit=1000".into(), None, &[422])),
        None,
        200,
    )
    .await;
    let theirs = c
        .call(
            "with somebody else's sign-in",
            mine("/api/v2/devices"),
            "/api/v2/devices",
            &bob,
            None,
            &[200],
        )
        .await;
    if theirs.to_string().contains(&mac) {
        c.wrong.push("somebody else's device is in the list".into());
    }
    c.four(
        r("GET", "/api/v2/devices/{device_id}", &dev),
        &alice,
        Some((&bob, &[403, 404])),
        Some((no_device.into(), None, &[404, 422])),
        None,
        200,
    )
    .await;
    c.four(
        r("PATCH", "/api/v2/devices/{device_id}", &dev),
        &alice,
        Some((&bob, &[403, 404])),
        Some((
            format!("/api/v2/devices/{mac}"),
            data("device", json!({"pair_ttl_days": -5})),
            &[422],
        )),
        data("device", json!({"name": "Alice's Mac"})),
        200,
    )
    .await;
    c.four(
        r("GET", "/api/v2/devices/{device_id}/setup", &dev),
        &alice,
        Some((&bob, &[403, 404])),
        Some((format!("{no_device}/setup"), None, &[404, 422])),
        None,
        200,
    )
    .await;
    let retry = [broken.as_str()];
    c.four(
        r("POST", "/api/v2/devices/{device_id}/setup/retry", &retry),
        &alice,
        Some((&bob, &[403, 404])),
        Some((
            format!("/api/v2/devices/{broken}/setup/retry"),
            Some(json!({"step": "nothing"})),
            &[400],
        )),
        Some(json!({"step": "engine"})),
        202,
    )
    .await;
    let attach = r("POST", "/api/v2/devices/{device_id}/attachments", &dev);
    let tv = c
        .four(
            attach,
            &alice,
            Some((&bob, &[403, 404])),
            Some((
                format!("/api/v2/devices/{mac}/attachments"),
                data("attachment", json!({"os": "tvos", "name": ""})),
                &[422],
            )),
            data("attachment", json!({"os": "tvos", "name": "Apple TV"})),
            201,
        )
        .await;
    let tv = text(&tv["data"]["device_id"]);
    c.four(
        r("POST", "/api/v2/devices/{device_id}/setup/code", &[&tv]),
        &alice,
        Some((&bob, &[403, 404])),
        Some((
            format!("/api/v2/devices/{tv}/setup/code"),
            data("setup_code", json!({"code": "12"})),
            &[422],
        )),
        data("setup_code", json!({"code": "1234"})),
        200,
    )
    .await;
    c.four(
        r("GET", "/api/v2/devices/{device_id}/access", &dev),
        &alice,
        Some((&bob, &[403, 404])),
        Some((format!("{no_device}/access"), None, &[404, 422])),
        None,
        200,
    )
    .await;
    c.four(
        r(
            "PUT",
            "/api/v2/devices/{device_id}/access/{silicon}",
            &[&mac, "si:sous"],
        ),
        &alice,
        Some((&bob, &[403, 404])),
        Some((format!("/api/v2/devices/{mac}/access/c:bob"), None, &[404, 422])),
        None,
        200,
    )
    .await;
    c.four(
        r(
            "DELETE",
            "/api/v2/devices/{device_id}/access/{silicon}",
            &[&mac, "si:sous"],
        ),
        &alice,
        Some((&bob, &[403, 404])),
        Some((
            format!("/api/v2/devices/{mac}/access/si:nobody-at-all"),
            None,
            &[404, 422],
        )),
        None,
        204,
    )
    .await;
    c.call(
        "again",
        r("PUT", "/api/v2/devices/{device_id}/access/{silicon}", &[]),
        &format!("/api/v2/devices/{mac}/access/si:sous"),
        &alice,
        None,
        &[200],
    )
    .await;
    c.four(
        r("PUT", "/api/v2/devices/{device_id}/teams", &[&shared]),
        &alice,
        Some((&bob, &[403, 404])),
        Some((
            format!("/api/v2/devices/{shared}/teams"),
            data("team_access", json!({"team_ids": ["nobody"]})),
            &[422],
        )),
        data("team_access", json!({"team_ids": ["design"]})),
        200,
    )
    .await;

    // The Silicons somebody looks after.
    c.four(mine("/api/v2/silicons"), &alice, Some((&chef, &[403])), None, None, 200)
        .await;
    let chef_only = ["si:chef"];
    c.four(
        r("GET", "/api/v2/silicons/{silicon}", &chef_only),
        &alice,
        Some((&bob, &[403])),
        Some(("/api/v2/silicons/nonsense".into(), None, &[404, 422])),
        None,
        200,
    )
    .await;
    c.four(
        r("GET", "/api/v2/silicons/{silicon}/grants", &chef_only),
        &alice,
        Some((&bob, &[403])),
        Some(("/api/v2/silicons/nonsense/grants".into(), None, &[404, 422])),
        None,
        200,
    )
    .await;

    // A session, its commands and files.
    let sessions = r("POST", "/api/v2/sessions", &[]);
    let start = data("session", json!({"device_id": mac}));
    let s = c
        .four(
            sessions,
            &chef,
            Some((&stray, &[403, 404])),
            Some((
                "/api/v2/sessions".into(),
                data("session", json!({"device_id": 7})),
                &[422],
            )),
            start.clone(),
            201,
        )
        .await;
    c.call(
        "as a Carbon",
        sessions,
        "/api/v2/sessions",
        &alice,
        start.clone(),
        &[403],
    )
    .await;
    let sid = text(&s["data"]["session_id"]);
    let one = [sid.as_str()];
    c.four(
        mine("/api/v2/sessions"),
        &chef,
        None,
        Some(("/api/v2/sessions?limit=0".into(), None, &[422])),
        None,
        200,
    )
    .await;
    c.four(
        r("GET", "/api/v2/sessions/{session_id}", &one),
        &chef,
        Some((&stray, &[403, 404])),
        Some(("/api/v2/sessions/s_none".into(), None, &[404, 422])),
        None,
        200,
    )
    .await;
    let shot = c
        .four(
            r("POST", "/api/v2/sessions/{session_id}/commands", &one),
            &chef,
            Some((&stray, &[403, 404])),
            Some((
                format!("/api/v2/sessions/{sid}/commands"),
                data("command", json!({"command": "dance-naked", "args": []})),
                &[404, 422],
            )),
            Some(command("screenshot", &["1".into(), "70000".into()])),
            200,
        )
        .await;
    let file = text(&shot["data"]["files"][0]["file_id"]);
    let kept = [file.as_str()];
    c.four(
        mine("/api/v2/files"),
        &chef,
        None,
        Some(("/api/v2/files?limit=0".into(), None, &[422])),
        None,
        200,
    )
    .await;
    c.four(
        r("GET", "/api/v2/files/{file_id}", &kept),
        &chef,
        Some((&stray, &[403, 404])),
        Some((format!("/api/v2/files/{gone}"), None, &[404])),
        None,
        200,
    )
    .await;
    c.four(
        r("GET", "/api/v2/files/{file_id}/content", &kept),
        &chef,
        Some((&stray, &[403, 404])),
        Some((format!("/api/v2/files/{gone}/content"), None, &[404])),
        None,
        200,
    )
    .await;
    c.four(
        r("POST", "/api/v2/files/{file_id}/keep", &kept),
        &chef,
        Some((&stray, &[403, 404])),
        Some((format!("/api/v2/files/{gone}/keep"), None, &[404])),
        None,
        200,
    )
    .await;
    c.four(
        r("POST", "/api/v2/sessions/{session_id}/takeover", &one),
        &chef,
        Some((&stray, &[403, 404])),
        Some((
            format!("/api/v2/sessions/{sid}/takeover"),
            data("takeover", json!({"reason": ""})),
            &[422],
        )),
        data("takeover", json!({"reason": "A password is needed."})),
        201,
    )
    .await;
    c.four(
        r("GET", "/api/v2/sessions/{session_id}/takeover", &one),
        &chef,
        Some((&stray, &[403, 404])),
        Some(("/api/v2/sessions/s_none/takeover".into(), None, &[404, 422])),
        None,
        200,
    )
    .await;
    c.four(
        r("DELETE", "/api/v2/sessions/{session_id}/takeover", &one),
        &chef,
        Some((&stray, &[403, 404])),
        Some(("/api/v2/sessions/s_none/takeover".into(), None, &[404, 422])),
        None,
        204,
    )
    .await;
    let ask = r("POST", "/api/v2/devices/{device_id}/requests", &dev);
    c.four(
        ask,
        &sous,
        Some((&stray, &[403, 404])),
        Some((
            format!("/api/v2/devices/{mac}/requests"),
            data("request", json!({"reason": ""})),
            &[422],
        )),
        data("request", json!({"reason": "Five minutes, please."})),
        201,
    )
    .await;
    c.four(
        r("GET", "/api/v2/devices/{device_id}/requests", &dev),
        &alice,
        Some((&bob, &[403, 404])),
        Some((format!("{no_device}/requests"), None, &[404, 422])),
        None,
        200,
    )
    .await;
    c.four(
        mine("/api/v2/requests"),
        &sous,
        None,
        Some(("/api/v2/requests?direction=up".into(), None, &[422])),
        None,
        200,
    )
    .await;
    c.four(
        r("GET", "/api/v2/devices/{device_id}/activity", &dev),
        &alice,
        Some((&bob, &[403, 404])),
        Some((format!("/api/v2/devices/{mac}/activity?limit=0"), None, &[422])),
        None,
        200,
    )
    .await;
    c.four(
        r("POST", "/api/v2/sessions/{session_id}/end", &one),
        &chef,
        Some((&stray, &[403, 404])),
        Some(("/api/v2/sessions/s_none/end".into(), None, &[404, 422])),
        None,
        200,
    )
    .await;
    c.call("a session", sessions, "/api/v2/sessions", &chef, start.clone(), &[201])
        .await;
    c.four(
        r("POST", "/api/v2/devices/{device_id}/stop", &dev),
        &alice,
        Some((&bob, &[403, 404])),
        Some((format!("{no_device}/stop"), None, &[404, 422])),
        None,
        200,
    )
    .await;

    // The app on the device.
    let app = format!("Extend-Device {key}");
    let other_app = "Extend-Device nonsense";
    c.four(
        r("GET", "/api/v1/device", &[]),
        &app,
        Some((other_app, &[401])),
        None,
        None,
        200,
    )
    .await;
    let banner = Some(json!({"in_use_indicator": "hidden"}));
    let wrong_banner = Some(json!({"in_use_indicator": 7}));
    c.four(
        r("PATCH", "/api/v1/device", &[]),
        &app,
        Some((other_app, &[401])),
        Some(("/api/v1/device".into(), wrong_banner.clone(), &[400, 422])),
        banner.clone(),
        200,
    )
    .await;
    let on_tv = [tv.as_str()];
    c.four(
        r("PATCH", "/api/v1/device/attachments/{device_id}", &on_tv),
        &app,
        Some((other_app, &[401])),
        Some((format!("/api/v1/device/attachments/{broken}"), banner.clone(), &[404])),
        banner,
        200,
    )
    .await;
    c.four(
        r("POST", "/api/v1/device/stop", &[]),
        &app,
        Some((other_app, &[401])),
        None,
        None,
        204,
    )
    .await;
    c.four(
        r("POST", "/api/v1/device/enrollments", &[]),
        &app,
        Some((other_app, &[401])),
        None,
        None,
        201,
    )
    .await;
    c.seen.insert("GET /api/v1/device/connect".into()); // its two sockets are open; refused ones:
    for auth in ["", other_app] {
        let got = socket(&format!("{}/api/v1/device/connect", t.copies[0]), auth)
            .await
            .err();
        if got != Some(401) {
            c.wrong
                .push(format!("the device socket with {auth:?} gave {got:?} instead of 401"));
        }
    }
    c.seen.insert("PUT /api/v1/device/artifacts/{upload_id}".into()); // the screenshot above used it
    for (auth, sha, want) in [
        ("", "00", 401u16),
        (other_app, "00", 401),
        (app.as_str(), "", 422),
        (app.as_str(), "00", 404),
    ] {
        let mut q = t
            .http
            .put(format!("{}/api/v1/device/artifacts/{gone}", t.copies[1]))
            .header("x-file-name", "a.png")
            .body("abc");
        if !auth.is_empty() {
            q = q.header("authorization", auth);
        }
        if !sha.is_empty() {
            q = q.header("x-content-sha256", sha);
        }
        let got = q.send().await?.status().as_u16();
        if got != want {
            c.wrong.push(format!(
                "an upload with {auth:.14?} and {sha:?} gave {got} instead of {want}"
            ));
        }
    }

    // Waking a device that isn't there.
    d.away.store(true, Ordering::SeqCst);
    d.reconnect.store(true, Ordering::SeqCst);
    eventually("the device is away", Duration::from_secs(20), async || {
        d.on.lock().unwrap().is_none()
    })
    .await?;
    let wake = r("POST", "/api/v2/devices/{device_id}/wake-requests", &dev);
    let reason = data("wake_request", json!({"reason": "The report is due."}));
    let w = c
        .four(
            wake,
            &chef,
            Some((&stray, &[403, 404])),
            Some((
                format!("/api/v2/devices/{mac}/wake-requests"),
                data("wake_request", json!({"reason": ""})),
                &[422],
            )),
            reason.clone(),
            201,
        )
        .await;
    c.four(
        r("GET", "/api/v2/devices/{device_id}/wake-requests", &dev),
        &alice,
        Some((&bob, &[403, 404])),
        Some((format!("/api/v2/devices/{mac}/wake-requests?limit=0"), None, &[422])),
        None,
        200,
    )
    .await;
    let wid = text(&w["data"]["wake_id"]);
    c.four(
        r(
            "DELETE",
            "/api/v2/devices/{device_id}/wake-requests/{wake_id}",
            &[&mac, &wid],
        ),
        &chef,
        Some((&stray, &[403, 404])),
        Some((format!("/api/v2/devices/{mac}/wake-requests/{gone}"), None, &[404])),
        None,
        204,
    )
    .await;
    c.call("again", wake, &wake.path(), &chef, reason, &[429]).await;
    c.call(
        "another Silicon asks while the first request's limit is active",
        wake,
        &wake.path(),
        &sous,
        data("wake_request", json!({"reason": "A second owner needs it."})),
        &[201],
    )
    .await;
    c.call(
        "the owner answers an open wake request",
        r("POST", "/api/v2/devices/{device_id}/wake-requests/answer", &dev),
        &format!("/api/v2/devices/{mac}/wake-requests/answer"),
        &alice,
        data("wake_answer", json!({"answer": "woken"})),
        &[200],
    )
    .await;
    c.four(
        r("POST", "/api/v2/devices/{device_id}/wake-requests/answer", &dev),
        &alice,
        Some((&bob, &[403, 404])),
        Some((
            format!("/api/v2/devices/{mac}/wake-requests/answer"),
            data("wake_answer", json!({"answer": "perhaps"})),
            &[409, 422],
        )),
        data("wake_answer", json!({"answer": "declined"})),
        409,
    )
    .await;
    c.four(
        r("PUT", "/api/v2/devices/{device_id}/wake-settings", &dev),
        &alice,
        Some((&bob, &[403, 404])),
        Some((
            format!("/api/v2/devices/{mac}/wake-settings"),
            data("wake_settings", json!({"muted": "a bit"})),
            &[422],
        )),
        data("wake_settings", json!({"muted": true})),
        200,
    )
    .await;
    c.four(mine("/api/v2/ting-registration"), &alice, None, None, None, 200)
        .await;
    // Tings are off, as on the live server.
    c.four(
        r("PUT", "/api/v2/ting-registration", &[]),
        &alice,
        None,
        None,
        None,
        503,
    )
    .await;
    let report = r("POST", "/api/v2/reports", &[]);
    c.call(
        "without a sign-in",
        report,
        "/api/v2/reports",
        "",
        data("report", json!({"message": "x", "client_version": "4.2.0"})),
        &[401],
    )
    .await;
    c.call(
        "with wrong input",
        report,
        "/api/v2/reports",
        &alice,
        data("report", json!({"message": "", "client_version": "4.2.0"})),
        &[422],
    )
    .await;
    // The script keeps mail from going out: the report is saved, and mailed later.
    c.call(
        "as it is meant",
        report,
        "/api/v2/reports",
        &alice,
        data("report", json!({"message": "A test.", "client_version": "4.2.0"})),
        &[202],
    )
    .await;

    // Silicon Accounts' events, and where Silicon IAM's went.
    let hook = r("POST", "/webhooks/accounts", &[]);
    c.call(
        "without a signature",
        hook,
        "/webhooks/accounts",
        "",
        Some(json!({"type": "membership.access_removed"})),
        &[400, 401],
    )
    .await;
    let dave = bearer("c:dave")?;
    let me = r("GET", "/api/v2/me", &[]);
    c.call("before the event", me, "/api/v2/me", &dave, None, &[200]).await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    for (secret, want, then) in [
        ("whsec_somebody_else_123456", 401u16, 200u16),
        (WEBHOOK_SECRET, 204, 401),
    ] {
        let got = t.webhook(1, secret, "c:dave").await?;
        if got != want {
            c.wrong.push(format!(
                "an event signed with {secret:.12} gave {got} instead of {want}"
            ));
        }
        c.call("after the event", me, "/api/v2/me", &dave, None, &[then]).await;
    }
    for path in ["/webhook", "/webhook/"] {
        c.call("retired", r("POST", path, &[]), path, "", Some(json!({})), &[410])
            .await;
    }
    // The stand-ins for development don't exist in production.
    for route in routes().iter().filter(|r| r.contains(" /dev/")) {
        let (method, path) = route.split_once(' ').unwrap_or_default();
        let at = path.replace("{file_id}", &gone);
        c.call(
            "in production",
            r(method, path, &[]),
            &at,
            &alice,
            None,
            &[403, 404, 400, 415, 422],
        )
        .await;
    }

    // Giving things up.
    c.four(
        r(
            "DELETE",
            "/api/v2/silicons/{silicon}/grants/{device_id}",
            &["si:sous", &mac],
        ),
        &alice,
        Some((&bob, &[403, 404])),
        Some(("/api/v2/silicons/si:sous/grants/d_none".into(), None, &[404, 422])),
        None,
        204,
    )
    .await;
    c.four(
        r("DELETE", "/api/v2/devices/{device_id}", &retry),
        &alice,
        Some((&bob, &[403, 404])),
        Some((no_device.into(), None, &[404, 422])),
        None,
        204,
    )
    .await;
    c.four(
        r("DELETE", "/api/v1/device", &[]),
        &app,
        Some((other_app, &[401])),
        None,
        None,
        204,
    )
    .await;
    c.four(r("POST", "/api/v2/auth/logout", &[]), &bob, None, None, None, 204)
        .await;

    let all = routes();
    anyhow::ensure!(all.len() > 70, "only {} routes were found in the router", all.len());
    for missing in all.difference(&c.seen) {
        c.wrong.push(format!("{missing} was never called"));
    }
    println!("     {} calls to {} routes", c.made, all.len());
    for wrong in &c.wrong {
        println!("FAIL {wrong}");
    }
    ensure!(c.wrong.is_empty(), "{} calls went wrong", c.wrong.len());
    passed("every call of the API answers as it should: as meant, signed out, as somebody else, and with wrong input");
    Ok(())
}

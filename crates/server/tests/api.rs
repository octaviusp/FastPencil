//! Each request of PROTOCOL.md's table: what it answers and what it refuses.

mod common;

use std::io::{Read as _, Write as _};
use std::time::{Duration, Instant};

use common::{ADMIN, Client, Test, hash};
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn health_and_what_every_answer_carries() {
    let test = Test::new().await;
    let health = test.anyone().get("/health").expect(200);
    assert_eq!(health.json(), json!({"ok": true, "version": env!("CARGO_PKG_VERSION")}));
    let unknown = test.anyone().get("/api/nothing").expect(404);
    let method = test.anyone().delete("/health").expect(405);
    assert!(method.header("allow").unwrap().contains("GET"));
    let path = test.admin().get("/api/designs/%ff").expect(400);
    for reply in [health, unknown, method, path] {
        assert_eq!(reply.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(reply.header("referrer-policy"), Some("no-referrer"));
        assert_eq!(reply.header("x-robots-tag"), Some("noindex"));
        assert!(reply.header("content-security-policy").is_some());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn login_me_and_logout() {
    let test = Test::new().await;
    let (key, _) = test.key("Ana", "edit");
    let reply = test.anyone().post("/api/login", &json!({ "key": key })).expect(204);
    let cookie = reply.header("set-cookie").unwrap();
    for part in ["fp_session=", "Max-Age=2592000", "HttpOnly", "SameSite=Lax", "Path=/"] {
        assert!(cookie.contains(part), "{cookie}");
    }
    assert!(!cookie.contains("Secure"), "an http origin takes no Secure cookie: {cookie}");
    let session = cookie.split(';').next().unwrap();
    let browser = test.browser(session);
    assert_eq!(browser.get("/api/me").expect(200).json(), json!({"name": "Ana", "role": "edit"}));
    assert_eq!(test.bearer(&key).get("/api/me").expect(200).json(), json!({"name": "Ana", "role": "edit"}));
    assert_eq!(test.admin().get("/api/me").expect(200).json(), json!({"name": "admin", "role": "admin"}));
    // Another scheme is a proxy's own: the cookie still counts.
    assert_eq!(browser.clone().with("Authorization", "Basic abc").get("/api/me").expect(200).json()["name"], "Ana");

    test.anyone().post("/api/login", &json!({"key": "fp_wrong"})).expect(401);
    test.anyone().post("/api/login", &json!({})).expect(400);
    test.anyone().post("/api/login", &json!({"key": "k".repeat(5000)})).expect(413);
    test.anyone().with("Origin", "http://evil.test").post("/api/login", &json!({ "key": key })).expect(403);
    test.anyone().get("/api/me").expect(401);
    test.anyone().post("/api/logout", &json!({})).expect(401);
    test.bearer(&key).post("/api/logout", &json!({})).expect(400);

    let out = browser.send("POST", "/api/logout", b"").expect(204);
    assert!(out.header("set-cookie").unwrap().contains("Max-Age=0"));
    browser.get("/api/me").expect(401);

    // A session lasts 30 days.
    let session = test.login(ADMIN);
    test.advance(29 * 86_400);
    test.browser(&session).get("/api/me").expect(200);
    test.advance(2 * 86_400);
    test.browser(&session).get("/api/me").expect(401);
}

#[tokio::test(flavor = "multi_thread")]
async fn secure_cookies_on_https_and_origins_as_browsers_write_them() {
    let test = Test::with(|config| config.url = "HTTPS://Design.Test:443/".into()).await;
    let reply = test.anyone().with("Origin", "https://design.test").post("/api/login", &json!({ "key": ADMIN })).expect(204);
    assert!(reply.header("set-cookie").unwrap().ends_with("; Secure"));
    let design = test.design("a");
    let made = test.admin().post(&format!("/api/designs/{design}/shares"), &json!({})).expect(201).json();
    assert!(made["url"].as_str().unwrap().starts_with("https://design.test/s/"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_of_the_environment_key_ends_when_the_key_changes() {
    let mut test = Test::new().await;
    let session = test.login(ADMIN);
    test.restart().await;
    test.browser(&session).get("/api/me").expect(200);
    test.config.admin_key = Some("another-admin-key-0123456789-abcdefgh".into());
    test.restart().await;
    test.browser(&session).get("/api/me").expect(401);
    test.admin().get("/api/me").expect(401);
}

#[tokio::test(flavor = "multi_thread")]
async fn keys_are_for_admins_shown_once_and_kept_as_hashes() {
    let mut test = Test::new().await;
    let (view, _) = test.key("v", "view");
    let (edit, edit_id) = test.key("e", "edit");
    let (admin, _) = test.key("a", "admin");
    assert!(edit.starts_with("fp_") && edit.len() == 46, "{edit}");
    for key in [&view, &edit] {
        test.bearer(key).get("/api/keys").expect(403);
        test.bearer(key).post("/api/keys", &json!({"name": "x", "role": "view"})).expect(403);
        test.bearer(key).delete(&format!("/api/keys/{edit_id}")).expect(403);
    }
    test.anyone().get("/api/keys").expect(401);
    test.admin().post("/api/keys", &json!({"name": "x", "role": "root"})).expect(400);
    test.admin().post("/api/keys", &json!({"name": "", "role": "view"})).expect(400);
    test.admin().post("/api/keys", &json!({"name": "a\nb", "role": "view"})).expect(400);

    let listed = test.bearer(&admin).get("/api/keys").expect(200);
    assert_eq!(listed.json()["keys"].as_array().unwrap().len(), 3);
    assert!(!listed.text().contains("fp_"), "{}", listed.text());
    let session = test.login(&edit);

    test.bearer(&admin).delete(&format!("/api/keys/{edit_id}")).expect(204);
    test.bearer(&edit).get("/api/me").expect(401);
    test.browser(&session).get("/api/me").expect(401);
    test.admin().delete(&format!("/api/keys/{edit_id}")).expect(404);

    // With an admin key kept, the environment's is not needed; nothing kept holds a secret.
    test.stop().await;
    let mut kept = std::fs::read(test.config.data.join("fastpencil.db")).unwrap();
    kept.extend(std::fs::read(test.config.data.join("fastpencil.db-wal")).unwrap_or_default());
    let has = |needle: &str| kept.windows(needle.len()).any(|window| window == needle.as_bytes());
    assert!(!has(&admin) && !has(&view) && !has(ADMIN) && !has(session.split('=').nth(1).unwrap()));
    test.config.admin_key = None;
    test.restart().await;
    test.bearer(&admin).get("/api/me").expect(200);
    test.admin().get("/api/me").expect(401);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_known_by_a_cookie_needs_our_origin() {
    let test = Test::new().await;
    let design = test.design("a");
    let session = test.browser(&test.login(ADMIN));
    let body = json!({"name": "renamed"});
    let path = format!("/api/designs/{design}");
    session.clone().without("Origin").patch(&path, &body).expect(403);
    session.clone().with("Origin", "http://evil.test").patch(&path, &body).expect(403);
    session.clone().with("Origin", "null").delete(&path).expect(403);
    session.clone().without("Origin").send("POST", "/api/logout", b"").expect(403);
    session.clone().without("Origin").post("/api/missing", &json!({"hashes": []})).expect(403);
    session.clone().without("Origin").send("PUT", &format!("/api/blobs/{}", hash(b"x")), b"x").expect(403);
    session.clone().without("Origin").get(&path).expect(200);
    session.patch(&path, &body).expect(200);
    // A key is not sent by the browser on its own, so it needs none.
    test.admin().patch(&path, &body).expect(200);
    let (_, _, guest) = test.share(&design);
    test.browser(&guest).without("Origin").post(&format!("{path}/here"), &json!({"id": "tab-00001"})).expect(403);
}

#[tokio::test(flavor = "multi_thread")]
async fn ten_wrong_keys_a_minute_for_an_address() {
    let test = Test::new().await;
    for n in 0..10 {
        // A login and an unknown key count alike; X-Forwarded-For is not believed here.
        let from = test.anyone().with("X-Forwarded-For", &format!("10.0.0.{n}"));
        if n % 2 == 0 {
            from.post("/api/login", &json!({"key": "nope"})).expect(401);
        } else {
            from.with("Authorization", "Bearer nope").get("/api/me").expect(401);
        }
    }
    let limited = test.anyone().post("/api/login", &json!({"key": "nope"})).expect(429);
    let wait: u64 = limited.header("retry-after").unwrap().parse().unwrap();
    assert!((1..=60).contains(&wait));
    // Not even a right key is judged now, or the limit would tell which keys are right.
    // Whoever has a right key behind the same address goes on.
    test.anyone().post("/api/login", &json!({ "key": ADMIN })).expect(204);
    test.admin().get("/api/me").expect(200);
    test.advance(61);
    test.admin().get("/api/me").expect(200);
}

#[tokio::test(flavor = "multi_thread")]
async fn behind_a_proxy_the_address_is_the_last_forwarded() {
    let test = Test::with(|config| config.proxy = true).await;
    let from = |list: &str| test.anyone().with("X-Forwarded-For", list);
    for n in 0..10 {
        from(&format!("9.9.9.{n}, 10.0.0.1")).post("/api/login", &json!({"key": "nope"})).expect(401);
    }
    from("10.0.0.1").post("/api/login", &json!({ "key": "nope" })).expect(429);
    from("10.0.0.1, 10.0.0.2").post("/api/login", &json!({ "key": ADMIN })).expect(204);
}

#[tokio::test(flavor = "multi_thread")]
async fn many_wrong_keys_at_once_learn_no_more_than_ten() {
    let test = Test::new().await;
    let tries: Vec<_> = (0..40)
        .map(|_| {
            let client = test.anyone();
            std::thread::spawn(move || client.post("/api/login", &json!({"key": "nope"})).status)
        })
        .collect();
    let told: Vec<u16> = tries.into_iter().map(|one| one.join().unwrap()).collect();
    assert_eq!(told.iter().filter(|&&status| status == 401).count(), 10, "{told:?}");
    assert_eq!(told.iter().filter(|&&status| status == 429).count(), 30);
}

#[tokio::test(flavor = "multi_thread")]
async fn designs_are_made_listed_shown_changed_removed_and_restored() {
    let test = Test::new().await;
    let (view, _) = test.key("v", "view");
    let (edit, _) = test.key("Eva", "edit");
    let (view, edit) = (test.bearer(&view), test.bearer(&edit));
    let manifest = test.manifest("one");
    let new = json!({"name": "Site", "folder": "work", "manifest": manifest, "who": "claude"});
    view.post("/api/designs", &new).expect(403);
    test.anyone().post("/api/designs", &new).expect(401);
    let made = edit.post("/api/designs", &new).expect(201).json();
    let id = made["id"].as_str().unwrap();
    assert!(id.len() == 16 && id.bytes().all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b)), "{id}");
    assert_eq!((&made["name"], &made["folder"], &made["version"], &made["by"]), (&json!("Site"), &json!("work"), &json!(1), &json!("Eva")));
    assert!(made["updated"].as_i64().unwrap() > 1_700_000_000_000);
    let twice = edit.post("/api/designs", &new).expect(409).json();
    assert_eq!(twice["id"], made["id"]);

    test.advance(1);
    let other = test.design("Other");
    let names = |query: &str| {
        let all = view.get(&format!("/api/designs{query}")).expect(200).json();
        all["designs"].as_array().unwrap().iter().map(|d| d["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(names(""), ["Other", "Site"], "newest first");
    assert_eq!(names("?name=Site"), ["Site"]);
    assert_eq!(names("?folder=work&name=Other"), ["Other"]);
    assert_eq!(names("?folder=none"), Vec::<String>::new());
    assert_eq!(names("?folder="), Vec::<String>::new());

    let path = format!("/api/designs/{id}");
    let shown = view.get(&path).expect(200).json();
    assert_eq!(shown["manifest"], manifest);
    assert_eq!(shown["version"], 1);
    view.get("/api/designs/aaaaaaaaaaaaaaaa").expect(404);
    view.get(&format!("{path}?version=2")).expect(404);
    view.get(&format!("{path}?version=x")).expect(400);

    view.patch(&path, &json!({"name": "No"})).expect(403);
    let taken = edit.patch(&path, &json!({"name": "Other"})).expect(409).json();
    assert_eq!(taken["id"], other.as_str());
    edit.patch(&path, &json!({"name": ""})).expect(400);
    edit.patch("/api/designs/aaaaaaaaaaaaaaaa", &json!({"name": "x"})).expect(404);
    let moved = edit.patch(&path, &json!({"folder": "home"})).expect(200).json();
    assert_eq!((&moved["name"], &moved["folder"]), (&json!("Site"), &json!("home")));

    edit.delete(&path).expect(403);
    edit.send("POST", &format!("{path}/restore"), b"").expect(403);
    test.admin().delete(&path).expect(204);
    test.admin().delete(&path).expect(404);
    view.get(&path).expect(404);
    view.get(&format!("{path}/versions")).expect(404);
    assert_eq!(names(""), ["Other"]);
    let back = test.admin().send("POST", &format!("{path}/restore"), b"").expect(200).json();
    assert_eq!(back["name"], "Site");
    view.get(&path).expect(200);

    // Its name may be taken while it is away.
    test.admin().delete(&path).expect(204);
    edit.post("/api/designs", &json!({"name": "Site", "folder": "home", "manifest": manifest})).expect(201);
    test.admin().send("POST", &format!("{path}/restore"), b"").expect(409);
    test.advance(31 * 86_400);
    test.admin().send("POST", &format!("{path}/restore"), b"").expect(404);
    test.collect().await;
    test.admin().send("POST", &format!("{path}/restore"), b"").expect(404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_manifest_is_checked() {
    let test = Test::new().await;
    let good = test.manifest("m");
    let send = |manifest: &Value| test.admin().post("/api/designs", &json!({"name": "n", "folder": "", "manifest": manifest}));
    let broken = |at: &str, value: Value| {
        let mut manifest = good.clone();
        *manifest.pointer_mut(at).unwrap() = value;
        let reply = send(&manifest);
        assert_eq!(reply.status, 400, "{at}: {}", reply.text());
    };
    let upper = good["fig"]["hash"].as_str().unwrap().to_uppercase();
    broken("/fig/hash", json!(upper));
    broken("/fig/hash", json!("abc"));
    broken("/fig/hash", json!(hash(b"never sent")));
    broken("/fig/size", json!(999));
    broken("/fig/size", json!(-1));
    broken("/media/0/type", json!("image/svg+xml"));
    broken("/media/0/type", json!("text/html"));
    broken("/media/0/name", json!("x".repeat(201)));
    broken("/pages/0/name", json!("a\u{0}b"));
    broken("/pages/0/layers", json!("many"));
    broken("/pages", json!(vec![good["pages"][0].clone(); 1001]));
    broken("/media", json!(vec![good["media"][0].clone(); 10_001]));
    broken("/fig", json!({"hash": good["fig"]["hash"], "size": good["fig"]["size"], "extra": 1}));
    send(&json!({"fig": good["fig"]})).expect(400);
    test.admin().send("POST", "/api/designs", b"not json").expect(400);
    test.admin().post("/api/designs", &json!({"name": "", "folder": "", "manifest": good})).expect(400);
    test.admin().post("/api/designs", &json!({"name": "n", "folder": "\t", "manifest": good})).expect(400);

    // The most the protocol allows fits in a body.
    let mut full = good.clone();
    let media: Vec<Value> = (0..10_000).map(|n| json!({"name": format!("images/{n:040}"), "hash": good["media"][0]["hash"], "size": good["media"][0]["size"], "type": "image/png"})).collect();
    full["media"] = json!(media);
    full["pages"] = json!(vec![good["pages"][0].clone(); 1000]);
    send(&full).expect(201);
}

#[tokio::test(flavor = "multi_thread")]
async fn versions_are_compare_and_set() {
    let test = Test::new().await;
    let design = test.design("v");
    let (view, _) = test.key("v", "view");
    let path = format!("/api/designs/{design}/versions");
    assert_eq!(test.publish(&design, 1, "two").expect(201).json(), json!({"version": 2}));
    let stale = test.publish(&design, 1, "three").expect(409).json();
    // The right number, of another history.
    let astray = json!({"base": 2, "fig": hash(b"another"), "manifest": test.manifest("three")});
    test.admin().post(&format!("/api/designs/{design}/versions"), &astray).expect(409);
    assert_eq!(stale["version"], 2);
    // The same as the latest makes no version; the base is judged first.
    assert_eq!(test.publish(&design, 2, "two").expect(200).json(), json!({"version": 2}));
    test.publish(&design, 1, "two").expect(409);
    test.publish("aaaaaaaaaaaaaaaa", 1, "x").expect(404);
    test.bearer(&view).post(&path, &json!({"base": 2, "manifest": test.manifest("x")})).expect(403);
    test.admin().post(&path, &json!({"manifest": test.manifest("x")})).expect(400);
    test.admin().post(&path, &json!({"base": 2, "manifest": test.manifest("x"), "layers": ["x".repeat(65)]})).expect(400);

    let listed = test.bearer(&view).get(&path).expect(200).json();
    let versions = listed["versions"].as_array().unwrap();
    assert_eq!(versions.iter().map(|v| v["version"].as_i64().unwrap()).collect::<Vec<_>>(), [2, 1]);
    assert!(versions[0]["at"].as_i64().unwrap() > 0 && versions[0]["by"] == "admin" && versions[0]["who"] == "");
    assert_eq!(test.bearer(&view).get(&format!("{path}?before=2")).json()["versions"].as_array().unwrap().len(), 1);
    let old = test.bearer(&view).get(&format!("/api/designs/{design}?version=1")).expect(200).json();
    assert_eq!(old["version"], 1);
    assert_eq!(old["manifest"]["fig"]["size"], "fig v".len());

    let manifest = test.manifest("again");
    for base in 2..=205 {
        let mut next = manifest.clone();
        next["pages"][0]["layers"] = json!(base);
        test.admin().post(&path, &json!({"base": base, "manifest": next, "who": "bot"})).expect(201);
    }
    let many = test.admin().get(&path).json()["versions"].as_array().unwrap().clone();
    assert_eq!((many.len(), many[0]["version"].as_i64(), many[0]["who"].as_str()), (200, Some(206), Some("bot")));
}

#[tokio::test(flavor = "multi_thread")]
async fn blobs_are_asked_after_sent_and_fetched() {
    let test = Test::with(|config| config.max_blob = 100_000).await;
    let (view, _) = test.key("v", "view");
    let view = test.bearer(&view);
    let bytes: Vec<u8> = (0..90_000u32).map(|n| (n % 251) as u8).collect();
    let name = hash(&bytes);
    let ask = json!({"hashes": [name]});
    view.post("/api/missing", &ask).expect(403);
    assert_eq!(test.admin().post("/api/missing", &ask).expect(200).json()["missing"], json!([name]));
    test.admin().post("/api/missing", &json!({"hashes": ["../etc"]})).expect(400);
    test.admin().post("/api/missing", &json!({"hashes": vec![name.clone(); 10_001]})).expect(400);

    let put = format!("/api/blobs/{name}");
    view.send("PUT", &put, &bytes).expect(403);
    test.anyone().send("PUT", &put, &bytes).expect(401);
    test.admin().send("PUT", &format!("/api/blobs/{}", hash(b"other")), &bytes).expect(400);
    test.admin().send("PUT", "/api/blobs/..%2F..%2Fx", b"x").expect(400);
    test.admin().send("PUT", &put, &bytes).expect(201);
    test.admin().send("PUT", &put, &bytes).expect(200);
    assert_eq!(test.admin().post("/api/missing", &ask).json()["missing"], json!([]));

    // Too large, announced or not.
    let large = vec![1u8; 100_001];
    test.admin().send("PUT", &format!("/api/blobs/{}", hash(&large)), &large).expect(413);
    let chunked = test.admin().with("Transfer-Encoding", "chunked");
    let mut stream = chunked.open("PUT", &format!("/api/blobs/{}", hash(&large)), None);
    let _ = stream.write_all(format!("{:x}\r\n", large.len()).as_bytes()).and_then(|()| stream.write_all(&large)).and_then(|()| stream.write_all(b"\r\n0\r\n\r\n"));
    Client::reply(stream).expect(413);
    let parts: Vec<_> = walk(&test.config.data).into_iter().filter(|path| path.ends_with(".part")).collect();
    assert_eq!(parts, Vec::<String>::new());

    // A blob is read only through a design that names it.
    let design = test.design("b");
    let at = |design: &str, name: &str| format!("/api/designs/{design}/blobs/{name}");
    view.get(&at(&design, &name)).expect(404);
    let mut manifest = test.manifest("b2");
    manifest["media"] = json!([{"name": "images/v", "hash": name, "size": bytes.len(), "type": "video/mp4"}]);
    test.admin().post(&format!("/api/designs/{design}/versions"), &json!({"base": 1, "manifest": manifest})).expect(201);
    let got = view.get(&at(&design, &name)).expect(200);
    assert_eq!(got.body, bytes);
    assert_eq!(got.header("content-type"), Some("video/mp4"));
    assert_eq!(got.header("content-length"), Some("90000"));
    assert_eq!(got.header("cache-control"), Some("private, max-age=31536000, immutable"));
    assert_eq!(got.header("accept-ranges"), Some("bytes"));
    assert_eq!(got.header("content-disposition"), None);
    assert!(got.header("content-security-policy").unwrap().contains("sandbox"));
    let tag = got.header("etag").unwrap().to_owned();
    assert_eq!(tag, format!("\"{name}\""));
    test.anyone().get(&at(&design, &name)).expect(401);
    view.get(&at("aaaaaaaaaaaaaaaa", &name)).expect(404);
    view.get(&at(&test.design("c"), &name)).expect(404);

    let unchanged = view.clone().with("If-None-Match", &tag).get(&at(&design, &name));
    assert_eq!((unchanged.status, unchanged.body.len()), (304, 0));
    let range = |range: &str| view.clone().with("Range", range).get(&at(&design, &name));
    for (asked, first, last) in [("bytes=0-0", 0, 0), ("bytes=10-19", 10, 19), ("bytes=89990-", 89_990, 89_999), ("bytes=-5", 89_995, 89_999), ("bytes=5-999999", 5, 89_999)] {
        let part = range(asked).expect(206);
        assert_eq!(part.body, bytes[first..=last], "{asked}");
        assert_eq!(part.header("content-range").unwrap(), format!("bytes {first}-{last}/90000"));
    }
    for asked in ["bytes=90000-", "bytes=-0"] {
        assert_eq!(range(asked).expect(416).header("content-range"), Some("bytes */90000"));
    }
    for ignored in ["bytes=0-1,3-4", "bytes=5-2", "items=0-1", "bytes=a-b", "bytes=-"] {
        assert_eq!(range(ignored).expect(200).body.len(), 90_000, "{ignored}");
    }
    assert_eq!(view.clone().with("If-Range", "\"old\"").with("Range", "bytes=0-1").get(&at(&design, &name)).status, 200);

    // A pack goes as the gzip it was sent as; the fig is an attachment.
    let pack = view.get(&at(&design, manifest["pages"][0]["pack"].as_str().unwrap())).expect(200);
    assert_eq!((pack.header("content-type"), pack.header("content-encoding")), (Some("application/octet-stream"), Some("gzip")));
    let fig = view.get(&at(&design, manifest["fig"]["hash"].as_str().unwrap())).expect(200);
    assert_eq!((fig.header("content-type"), fig.header("content-disposition")), (Some("application/octet-stream"), Some("attachment")));
}

fn walk(dir: &std::path::Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir).unwrap().flatten().map(|entry| entry.path());
    entries.flat_map(|path| if path.is_dir() { walk(&path) } else { vec![path.to_string_lossy().into_owned()] }).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_share_reads_one_design_and_nothing_else() {
    let test = Test::new().await;
    let (view, _) = test.key("v", "view");
    let (mine, other) = (test.design("mine"), test.design("other"));
    let (share, token, cookie) = test.share(&mine);
    let guest = test.browser(&cookie);
    assert!(cookie.starts_with(&format!("fp_share_{mine}=")), "{cookie}");
    let opened = test.anyone().get(&format!("/s/{token}")).expect(303);
    assert_eq!(opened.header("location").unwrap(), format!("/d/{mine}"));
    for part in ["HttpOnly", "SameSite=Lax", "Path=/"] {
        assert!(opened.header("set-cookie").unwrap().contains(part));
    }
    test.anyone().get("/s/nothing").expect(404);
    assert_eq!(guest.get("/api/me").expect(200).json(), json!({"name": "Guest", "role": "share"}));

    let shown = guest.get(&format!("/api/designs/{mine}")).expect(200).json();
    let fig = shown["manifest"]["fig"]["hash"].as_str().unwrap().to_owned();
    let pack = shown["manifest"]["pages"][0]["pack"].as_str().unwrap().to_owned();
    guest.get(&format!("/api/designs/{mine}/blobs/{pack}")).expect(200);
    // A link is to look, not to take the design.
    guest.get(&format!("/api/designs/{mine}/blobs/{fig}")).expect(404);
    let theirs = test.admin().get(&format!("/api/designs/{other}")).json()["manifest"]["fig"]["hash"].as_str().unwrap().to_owned();
    guest.get(&format!("/api/designs/{other}")).expect(404);
    guest.get(&format!("/api/designs/{other}/blobs/{theirs}")).expect(404);
    guest.get(&format!("/api/designs/{mine}/blobs/{theirs}")).expect(404);
    guest.get(&format!("/api/designs/{other}/live")).expect(404);
    guest.post(&format!("/api/designs/{other}/here"), &json!({"id": "tab-00001"})).expect(404);
    guest.get("/api/designs").expect(403);
    guest.get("/api/keys").expect(403);
    guest.get(&format!("/api/designs/{mine}/versions")).expect(403);
    guest.get(&format!("/api/designs/{mine}/shares")).expect(403);
    guest.post(&format!("/api/designs/{mine}/shares"), &json!({})).expect(403);
    guest.post(&format!("/api/designs/{mine}/versions"), &json!({})).expect(403);
    guest.patch(&format!("/api/designs/{mine}"), &json!({})).expect(403);
    guest.delete(&format!("/api/designs/{mine}")).expect(403);
    guest.send("POST", "/api/logout", b"").expect(403);
    guest.send("PUT", &format!("/api/blobs/{}", hash(b"x")), b"x").expect(403);
    // A cookie under another design's name opens nothing.
    let forged = cookie.replace(&mine, &other);
    test.browser(&forged).get(&format!("/api/designs/{other}")).expect(401);

    // What was the latest stays readable for a minute, then only the latest.
    test.publish(&mine, 1, "mine, again").expect(201);
    guest.get(&format!("/api/designs/{mine}/blobs/{pack}")).expect(200);
    guest.get(&format!("/api/designs/{mine}?version=1")).expect(200);
    test.advance(61);
    guest.get(&format!("/api/designs/{mine}/blobs/{pack}")).expect(404);
    guest.get(&format!("/api/designs/{mine}?version=1")).expect(404);
    guest.get(&format!("/api/designs/{mine}?version=2")).expect(200);
    test.admin().get(&format!("/api/designs/{mine}/blobs/{fig}")).expect(200);

    let (view, links) = (test.bearer(&view), format!("/api/designs/{mine}/shares"));
    view.get(&links).expect(403);
    view.post(&links, &json!({})).expect(403);
    view.delete(&format!("{links}/{share}")).expect(403);
    let listed = test.admin().get(&links).expect(200);
    let all = listed.json()["shares"].as_array().unwrap().clone();
    assert!(all.iter().any(|one| one["id"] == share.as_str() && one["by"] == "admin" && one["at"].is_i64()));
    assert!(!listed.text().contains(&token));
    test.admin().get("/api/designs/aaaaaaaaaaaaaaaa/shares").expect(404);
    test.admin().post("/api/designs/aaaaaaaaaaaaaaaa/shares", &json!({})).expect(404);
    test.admin().delete(&format!("/api/designs/{other}/shares/{share}")).expect(404);

    test.admin().delete(&format!("{links}/{share}")).expect(204);
    test.admin().delete(&format!("{links}/{share}")).expect(404);
    guest.get(&format!("/api/designs/{mine}")).expect(401);
    test.anyone().get(&format!("/s/{token}")).expect(404);

    // A deleted design's links open nothing until it is back.
    let (_, token, cookie) = test.share(&mine);
    test.admin().delete(&format!("/api/designs/{mine}")).expect(204);
    test.anyone().get(&format!("/s/{token}")).expect(404);
    test.browser(&cookie).get(&format!("/api/designs/{mine}")).expect(401);
    test.admin().send("POST", &format!("/api/designs/{mine}/restore"), b"").expect(200);
    test.browser(&cookie).get(&format!("/api/designs/{mine}")).expect(200);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_and_its_files() {
    let folder = common::Folder::new();
    let web = folder.0.join("web");
    std::fs::create_dir_all(web.join("assets/deep")).unwrap();
    std::fs::write(web.join("index.html"), "<!doctype html><title>t</title>".repeat(20)).unwrap();
    std::fs::write(web.join("assets/app.wasm"), [0u8; 4000]).unwrap();
    std::fs::write(web.join("assets/deep/a.js"), "export {}").unwrap();
    std::fs::write(web.join("assets/sw.js"), "bye()").unwrap();
    std::fs::write(folder.0.join("secret"), "not to be read").unwrap();
    let test = Test::with(|config| config.web = web.clone()).await;
    let anyone = test.anyone();
    for path in ["/", "/d/aaaaaaaaaaaaaaaa"] {
        let page = anyone.get(path).expect(200);
        assert!(page.text().starts_with("<!doctype html><title>t</title>"));
        assert_eq!(page.header("content-type"), Some("text/html; charset=utf-8"));
        let policy = page.header("content-security-policy").unwrap();
        assert_eq!(
            policy,
            "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; \
             media-src 'self' blob:; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"
        );
    }
    let wasm = anyone.get("/assets/app.wasm").expect(200);
    assert_eq!((wasm.header("content-type"), wasm.header("cache-control"), wasm.body.len()), (Some("application/wasm"), Some("no-cache"), 4000));
    let tag = wasm.header("etag").unwrap().to_owned();
    let again = anyone.clone().with("If-None-Match", &tag).get("/assets/app.wasm");
    assert_eq!((again.status, again.body.len()), (304, 0));
    let packed = anyone.clone().with("Accept-Encoding", "br, gzip").get("/assets/app.wasm").expect(200);
    assert_eq!(packed.header("content-encoding"), Some("gzip"));
    assert!(packed.body.len() < 100 && packed.body.starts_with(&[0x1f, 0x8b]));
    assert_ne!(packed.header("etag"), Some(tag.as_str()));
    assert_eq!(anyone.get("/assets/deep/a.js").expect(200).text(), "export {}");
    let worker = anyone.get("/sw.js").expect(200);
    assert_eq!((worker.text().as_str(), worker.header("content-type"), worker.header("cache-control")), ("bye()", Some("text/javascript; charset=utf-8"), Some("no-cache")));

    // Only the names read at start exist.
    std::fs::write(web.join("assets/late.js"), "x").unwrap();
    for path in ["/assets/late.js", "/assets/../index.html", "/assets/..%2F..%2Fsecret", "/assets/%2e%2e/%2e%2e/secret", "/assets//etc/passwd", "/secret", "/index.html", "/assets/"] {
        let reply = anyone.get(path);
        assert_eq!(reply.status, 404, "{path}: {}", reply.text());
    }

    let bare = Test::new().await;
    let page = bare.anyone().get("/").expect(200);
    assert!(page.text().contains("FASTPENCIL_WEB") && page.text().lines().count() == 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn bodies_that_are_large_slow_or_endless_are_given_up() {
    let test = Test::with(|config| config.patience = Duration::from_millis(400)).await;
    test.admin().send("POST", "/api/missing", &vec![b' '; (8 << 20) + 1]).expect(413);

    // Headers that never end, and a connection that says nothing.
    for begin in ["GET /health HTTP/1.1\r\nHost: x\r\n", ""] {
        let mut stream = std::net::TcpStream::connect(test.addr).unwrap();
        stream.set_read_timeout(Some(common::PATIENCE)).unwrap();
        stream.write_all(begin.as_bytes()).unwrap();
        let started = Instant::now();
        let mut rest = Vec::new();
        let _ = stream.read_to_end(&mut rest);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
    // A body that stops, sent by someone known and by someone who is not.
    let name = hash(b"0123456789");
    for (client, status) in [(test.admin(), 408), (test.anyone(), 401)] {
        let mut stream = client.open("PUT", &format!("/api/blobs/{name}"), Some(10));
        stream.write_all(b"012").unwrap();
        let started = Instant::now();
        Client::reply(stream).expect(status);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
    let mut stream = test.admin().open("POST", "/api/missing", Some(100));
    stream.write_all(b"{").unwrap();
    Client::reply(stream).expect(408);
    assert!(walk(&test.config.data).iter().all(|path| !path.ends_with(".part")));
}

#[tokio::test(flavor = "multi_thread")]
async fn one_line_of_log_a_request_and_no_secret_in_it() {
    let test = Test::new().await;
    let (key, _) = test.key("Loga", "edit");
    let design = test.design("l");
    let (_, token, cookie) = test.share(&design);
    let session = test.login(&key);
    let fig = test.admin().get(&format!("/api/designs/{design}")).json()["manifest"]["fig"]["hash"].as_str().unwrap().to_owned();
    test.logs.lock().unwrap().clear();

    test.anyone().get("/health").expect(200);
    test.admin().get(&format!("/api/designs/{design}/blobs/{fig}")).expect(200);
    assert_eq!(test.logs.lock().unwrap().len(), 0, "neither health nor a blob is logged");
    test.bearer(&key).get("/api/designs?name=hidden").expect(200);
    test.browser(&cookie).get(&format!("/api/designs/{design}")).expect(200);
    test.anyone().get(&format!("/s/{token}")).expect(303);
    test.anyone().get(&format!("/s/{token}/more")).expect(404);
    test.browser(&session).get("/api/me").expect(200);

    // A failure inside: its cause is logged and not told.
    std::fs::remove_file(test.config.data.join("blobs").join(&fig[..2]).join(&fig)).unwrap();
    let failed = test.admin().get(&format!("/api/designs/{design}/blobs/{fig}")).expect(500);
    assert!(!failed.text().contains("No such file"));
    // And `missing` sees that it is gone.
    assert_eq!(test.admin().post("/api/missing", &json!({"hashes": [fig]})).json()["missing"], json!([fig]));

    let lines = test.logs.lock().unwrap().clone();
    let all = lines.join("\n");
    for secret in [key.as_str(), ADMIN, &token, cookie.split('=').nth(1).unwrap(), session.split('=').nth(1).unwrap(), "hidden"] {
        assert!(!all.contains(secret), "{all}");
    }
    let parsed: Vec<Value> = lines.iter().map(|line| serde_json::from_str(line).unwrap()).collect();
    let told: Vec<(&str, &str, u64, &str)> =
        parsed.iter().map(|l| (l["method"].as_str().unwrap(), l["route"].as_str().unwrap(), l["status"].as_u64().unwrap(), l["key"].as_str().unwrap())).collect();
    assert_eq!(
        told[..6],
        [
            ("GET", "/api/designs", 200, "Loga"),
            ("GET", "/api/designs/{id}", 200, "guest"),
            ("GET", "/s/{token}", 303, "guest"),
            ("GET", "*", 404, "guest"),
            ("GET", "/api/me", 200, "Loga"),
            ("GET", "/api/designs/{id}/blobs/{hash}", 500, "admin"),
        ]
    );
    assert!(parsed.iter().all(|line| line["ms"].is_f64()));
    assert!(parsed[5]["cause"].as_str().unwrap().contains("No such file"), "{all}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_server_goes_by_the_name_given() {
    let mut test = Test::with(|config| (config.open, config.admin_key) = (true, None)).await;
    let host = common::ORIGIN.split("//").nth(1).unwrap();
    let named = |name: &str| test.anyone().with("Host", host).with("X-Fastpencil-Name", name);
    assert_eq!(test.anyone().with("Host", host).get("/api/me").expect(200).json(), json!({"name": "Guest", "role": "edit", "open": true}));
    let ana = named("Ana%20Mu%C3%B1oz");
    let fig = hash(b"fig");
    ana.send("PUT", &format!("/api/blobs/{fig}"), b"fig").expect(201);
    let manifest = json!({"fig": {"hash": fig, "size": 3}, "media": [], "pages": []});
    let made = ana.post("/api/designs", &json!({"name": "Site", "folder": "shop", "manifest": manifest})).expect(201).json();
    assert_eq!((&made["by"], &made["author"]), (&json!("Ana Mu\u{f1}oz"), &json!("Ana Mu\u{f1}oz")));
    let id = made["id"].as_str().unwrap();
    let other = hash(b"other");
    ana.send("PUT", &format!("/api/blobs/{other}"), b"other").expect(201);
    let next = json!({"base": 1, "manifest": {"fig": {"hash": other, "size": 5}, "media": [], "pages": []}});
    named("Leo").post(&format!("/api/designs/{id}/versions"), &next).expect(201);
    let listed = &test.anyone().with("Host", host).get("/api/designs").expect(200).json()["designs"][0];
    assert_eq!((&listed["by"], &listed["author"]), (&json!("Leo"), &json!("Ana Mu\u{f1}oz")));

    // What cannot be undone by anyone is for a key, and there is none.
    named("Ana").delete(&format!("/api/designs/{id}")).expect(403);
    named("Ana").get("/api/keys").expect(403);
    for wrong in ["%", "%zz", "%ff", "%0a", ""] {
        named(wrong).get("/api/me").expect(400);
    }
    // A page elsewhere that a person visits: it writes with its own origin, or has a name of its
    // own lead here.
    named("Ana").with("Origin", "http://evil.test").post("/api/missing", &json!({"hashes": []})).expect(403);
    named("Ana").with("Origin", common::ORIGIN).post("/api/missing", &json!({"hashes": []})).expect(200);
    test.anyone().with("Host", "evil.test").get("/api/designs").expect(421);

    // Closed again, the name opens nothing.
    test.config.open = false;
    test.config.admin_key = Some(ADMIN.into());
    test.restart().await;
    test.anyone().with("Host", host).with("X-Fastpencil-Name", "Ana").get("/api/designs").expect(401);
    assert_eq!(test.admin().with("X-Fastpencil-Name", "Ana").get("/api/me").expect(200).json()["name"], "admin");
}

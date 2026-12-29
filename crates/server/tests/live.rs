//! The live stream and who is here.

mod common;

use std::io::Read as _;
use std::time::{Duration, Instant};

use common::Test;
use serde_json::{Value, json};

/// The next `here` that satisfies `wanted`.
fn until(live: &mut common::Live, mut wanted: impl FnMut(&[Value]) -> bool) -> Vec<Value> {
    loop {
        let people = live.next("here")["people"].as_array().unwrap().clone();
        if wanted(&people) {
            return people;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_latest_version_at_once_then_each_new_one() {
    let test = Test::with(|config| config.beat = Duration::from_millis(50)).await;
    let design = test.design("live");
    let (view, _) = test.key("v", "view");
    test.publish(&design, 1, "two").expect(201);
    let mut live = test.live(&test.bearer(&view), &design);
    assert_eq!(live.headers.header("content-type"), Some("text/event-stream"));
    assert_eq!(live.headers.header("x-accel-buffering"), Some("no"));
    assert_eq!(live.headers.header("cache-control"), Some("no-store"));
    assert_eq!(live.any().unwrap(), ("retry".into(), json!(1000)));
    assert_eq!(live.any().unwrap(), ("version".into(), json!({"version": 2, "by": "admin", "who": "", "layers": []})));
    assert_eq!(live.any().unwrap(), ("here".into(), json!({"people": []})));
    assert_eq!(live.any().unwrap().0, "beat");

    let sent = json!({"base": 2, "manifest": test.manifest("three"), "who": "claude", "layers": ["1:2", "3:4"]});
    test.admin().post(&format!("/api/designs/{design}/versions"), &sent).expect(201);
    assert_eq!(live.next("version"), json!({"version": 3, "by": "admin", "who": "claude", "layers": ["1:2", "3:4"]}));
    // What makes no version is not told.
    test.publish(&design, 3, "three").expect(200);
    test.publish(&design, 3, "four").expect(201);
    assert_eq!(live.next("version")["version"], 4);

    test.anyone().get(&format!("/api/designs/{design}/live")).expect(401);
    test.admin().get("/api/designs/aaaaaaaaaaaaaaaa/live").expect(404);
}

#[tokio::test(flavor = "multi_thread")]
async fn who_is_here_by_name_and_until_they_go() {
    let test = Test::with(|config| config.presence = Duration::from_millis(600)).await;
    let design = test.design("here");
    let (key, _) = test.key("Ana", "view");
    let (_, _, cookie) = test.share(&design);
    let (ana, guest) = (test.bearer(&key), test.browser(&cookie));
    let path = format!("/api/designs/{design}/here");
    ana.post(&path, &json!({"id": "tab-of-ana", "name": "Impostor", "page": "0:1", "x": 1.5, "y": -2})).expect(204);
    // All who watch are told at first.
    let mut live = test.live(&guest, &design);
    assert_eq!(until(&mut live, |_| true), vec![json!({"id": "tab-of-ana", "name": "Ana", "role": "view", "page": "0:1", "x": 1.5, "y": -2.0})]);

    guest.post(&path, &json!({"id": "tab-guest", "name": "Bo"})).expect(204);
    let people = until(&mut live, |people| people.len() == 2);
    assert_eq!(people[1], json!({"id": "tab-of-ana", "name": "Ana", "role": "view", "page": "0:1", "x": 1.5, "y": -2.0}));
    assert_eq!(people[0], json!({"id": "tab-guest", "name": "Bo", "role": "share", "page": null, "x": null, "y": null}));
    guest.post(&path, &json!({"id": "tab-anon1"})).expect(204);
    until(&mut live, |people| people.iter().any(|one| one["name"] == "Guest"));

    guest.post(&path, &json!({"id": "short"})).expect(400);
    guest.post(&path, &json!({"id": "x".repeat(33)})).expect(400);
    guest.post(&path, &json!({"id": "tab-guest", "name": "n".repeat(41)})).expect(400);
    guest.post(&path, &json!({"id": "tab-guest", "name": "a\u{7}"})).expect(400);
    guest.post(&path, &json!({"id": "tab-guest", "x": "1"})).expect(400);
    guest.post(&path, &json!({})).expect(400);
    test.anyone().post(&path, &json!({"id": "tab-guest"})).expect(401);
    test.admin().post("/api/designs/aaaaaaaaaaaaaaaa/here", &json!({"id": "tab-guest"})).expect(404);
    // An id is seen by all: nobody else may move it or say it left.
    guest.post(&path, &json!({"id": "tab-of-ana", "gone": true})).expect(409);

    ana.post(&path, &json!({"id": "tab-of-ana", "gone": true})).expect(204);
    until(&mut live, |people| people.iter().all(|one| one["name"] != "Ana"));
    // Those not heard of are gone by themselves.
    let started = Instant::now();
    until(&mut live, <[Value]>::is_empty);
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[tokio::test(flavor = "multi_thread")]
async fn here_is_told_at_most_once_a_gap() {
    let test = Test::with(|config| config.gap = Duration::from_millis(50)).await;
    let design = test.design("fast");
    let mut live = test.live(&test.admin(), &design);
    live.next("here");
    let (admin, path) = (test.admin(), format!("/api/designs/{design}/here"));
    let started = Instant::now();
    let moves = std::thread::spawn(move || {
        for x in 1..=300 {
            admin.post(&path, &json!({"id": "tab-mouse", "x": x, "y": 0})).expect(204);
        }
        started.elapsed()
    });
    let mut told = 0u128;
    until(&mut live, |people| {
        told += 1;
        people.first().is_some_and(|one| one["x"] == 300.0)
    });
    let took = started.elapsed();
    moves.join().unwrap();
    assert!(told <= took.as_millis() / 50 + 2, "{told} events in {took:?}");
    assert!(told < 300);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_so_many_watch_or_are_on_a_design() {
    let test = Test::with(|config| config.watchers = 3).await;
    let design = test.design("full");
    let path = format!("/api/designs/{design}/live");
    let mut open: Vec<_> = (0..3).map(|_| test.live(&test.admin(), &design)).collect();
    test.admin().live(&path).err().unwrap().expect(429);
    // One who leaves makes room.
    drop(open.pop());
    let started = Instant::now();
    while test.admin().live(&path).is_err() {
        assert!(started.elapsed() < Duration::from_secs(3), "the place was not given up");
        std::thread::sleep(Duration::from_millis(10));
    }
    let here = format!("/api/designs/{design}/here");
    for n in 0..3 {
        test.admin().post(&here, &json!({"id": format!("tab-0000{n}")})).expect(204);
    }
    test.admin().post(&here, &json!({"id": "tab-00003"})).expect(429);
    test.admin().post(&here, &json!({"id": "tab-00000"})).expect(204);
    test.admin().post(&here, &json!({"id": "tab-00000", "page": "x".repeat(5000)})).expect(413);
}

#[tokio::test(flavor = "multi_thread")]
async fn guests_leave_room_for_those_with_a_key() {
    let test = Test::with(|config| config.watchers = 4).await;
    let design = test.design("shared");
    let (_, _, cookie) = test.share(&design);
    let (guest, path) = (test.browser(&cookie), format!("/api/designs/{design}"));
    let open: Vec<_> = (0..2).map(|_| test.live(&guest, &design)).collect();
    guest.live(&format!("{path}/live")).err().unwrap().expect(429);
    let _mine = test.live(&test.admin(), &design);
    for (n, status) in [204, 204, 429].into_iter().enumerate() {
        guest.post(&format!("{path}/here"), &json!({"id": format!("guest-0{n}")})).expect(status);
    }
    test.admin().post(&format!("{path}/here"), &json!({"id": "tab-00001"})).expect(204);
    drop(open);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_takes_a_right_away_ends_its_streams_at_once() {
    let mut test = Test::new().await;
    let (design, other) = (test.design("cut"), test.design("kept"));
    let (key, key_id) = test.key("gone", "view");
    let session = test.login(&key);
    let (share, _, cookie) = test.share(&design);
    let (kept_key, _) = test.key("stays", "view");
    let mut kept = test.live(&test.bearer(&kept_key), &other);
    let ends = |mut live: common::Live| {
        let started = Instant::now();
        live.ends();
        assert!(started.elapsed() < Duration::from_secs(3));
    };

    let by_key = test.live(&test.bearer(&key), &design);
    let by_session = test.live(&test.browser(&session), &design);
    let by_share = test.live(&test.browser(&cookie), &design);
    test.browser(&cookie).post(&format!("/api/designs/{design}/here"), &json!({"id": "tab-guest"})).expect(204);
    let mut watcher = test.live(&test.admin(), &design);
    until(&mut watcher, |people| people.len() == 1);

    test.admin().delete(&format!("/api/designs/{design}/shares/{share}")).expect(204);
    ends(by_share);
    until(&mut watcher, <[Value]>::is_empty);
    test.admin().delete(&format!("/api/keys/{key_id}")).expect(204);
    ends(by_key);
    ends(by_session);

    let admin_session = test.login(common::ADMIN);
    let by_logout = test.live(&test.browser(&admin_session), &design);
    test.browser(&admin_session).send("POST", "/api/logout", b"").expect(204);
    ends(by_logout);

    test.admin().delete(&format!("/api/designs/{design}")).expect(204);
    ends(watcher);

    // And the others go on.
    test.publish(&other, 1, "still here").expect(201);
    assert_eq!(kept.next("version")["version"], 1);
    assert_eq!(kept.next("version")["version"], 2);

    // A session that runs out ends what it opened.
    let session = test.login(&kept_key);
    test.advance(30 * 86_400 - 1);
    let expiring = test.live(&test.browser(&session), &other);
    ends(expiring);
    test.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_that_stalls_holds_nobody_up_and_is_cut() {
    let test = Test::with(|config| config.stall = Duration::from_millis(500)).await;
    let design = test.design("stall");
    let mut stalled = test.live(&test.admin(), &design);
    let mut reading = test.live(&test.admin(), &design);
    let healthy = std::thread::spawn(move || {
        let mut heard = 0;
        loop {
            let version = reading.next("version")["version"].as_i64().unwrap();
            heard += 1;
            if version == 81 {
                return heard;
            }
        }
    });
    // Events of 600 KB: far more than the sockets hold.
    let layers = vec!["x".repeat(60); 10_000];
    let manifest = test.manifest("big");
    let path = format!("/api/designs/{design}/versions");
    let started = Instant::now();
    for base in 1..=80 {
        let mut next = manifest.clone();
        next["pages"][0]["layers"] = json!(base);
        test.admin().post(&path, &json!({"base": base, "manifest": next, "layers": layers})).expect(201);
    }
    let published = started.elapsed();
    assert!(published < Duration::from_secs(20), "{published:?}");
    assert!(healthy.join().unwrap() > 1);
    std::thread::sleep(Duration::from_secs(2));
    // The server has closed it: what was on the way is read, and then the end comes.
    let mut taken = 0usize;
    let mut piece = [0; 64 << 10];
    stalled.socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    loop {
        match stalled.socket.read(&mut piece) {
            Ok(0) => break,
            Ok(read) => taken += read,
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => break,
            Err(error) => panic!("the stalled connection is still open after {taken} bytes: {error}"),
        }
    }
    assert!(taken < 20 << 20, "{taken} bytes were held for a reader that took nothing");
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_takes_under_five_seconds_with_streams_open() {
    let mut test = Test::new().await;
    let design = test.design("stop");
    let mut live = test.live(&test.admin(), &design);
    let _silent = test.live(&test.admin(), &design);
    let _half = std::net::TcpStream::connect(test.addr).unwrap();
    live.next("here");
    let started = Instant::now();
    test.stop().await;
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    live.ends();
}

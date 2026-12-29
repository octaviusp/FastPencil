//! What is kept: the race for a version, restarts, collection and backups.

mod common;

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use common::{Folder, Lines, Test, config, hash};
use fastpencil_server::{Server, backup};
use serde_json::json;

fn file(test: &Test, name: &str) -> PathBuf {
    test.config.data.join("blobs").join(&name[..2]).join(name)
}

fn parts(test: &Test) -> usize {
    let folders = std::fs::read_dir(test.config.data.join("blobs")).unwrap().flatten();
    let files = folders.filter(|folder| folder.path().is_dir()).flat_map(|folder| std::fs::read_dir(folder.path()).unwrap().flatten());
    files.filter(|file| file.file_name().to_string_lossy().ends_with(".part")).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn of_64_who_publish_from_one_base_one_does() {
    let test = Test::new().await;
    let design = test.design("race");
    let manifest = test.manifest("race, next");
    let mut live = test.live(&test.admin(), &design);
    for round in 1..=3 {
        let line = Arc::new(Barrier::new(64));
        let racers: Vec<_> = (0..64)
            .map(|n| {
                let (client, line, mut mine) = (test.admin(), Arc::clone(&line), manifest.clone());
                mine["pages"][0]["layers"] = json!(round * 100 + n);
                let path = format!("/api/designs/{design}/versions");
                std::thread::spawn(move || {
                    line.wait();
                    client.post(&path, &json!({"base": round, "manifest": mine}))
                })
            })
            .collect();
        let replies: Vec<_> = racers.into_iter().map(|one| one.join().unwrap()).collect();
        let made = replies.iter().filter(|reply| reply.status == 201).count();
        let refused = replies.iter().filter(|reply| reply.status == 409 && reply.json()["version"] == round + 1).count();
        assert_eq!((made, refused), (1, 63), "round {round}");
    }
    for version in 1..=4 {
        assert_eq!(live.next("version")["version"], version);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_kept_is_there_after_a_restart_and_what_was_cut_short_is_not() {
    let mut test = Test::new().await;
    let design = test.design("kept");
    test.publish(&design, 1, "kept, again").expect(201);
    let (key, _) = test.key("k", "edit");
    let session = test.login(&key);
    let (_, _, cookie) = test.share(&design);

    // An upload that its sender leaves half way.
    let name = hash(&[7u8; 1000]);
    let mut stream = test.admin().open("PUT", &format!("/api/blobs/{name}"), Some(1000));
    stream.write_all(&[7u8; 500]).unwrap();
    let started = Instant::now();
    while parts(&test) == 0 {
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(stream);
    while parts(&test) != 0 {
        assert!(started.elapsed() < Duration::from_secs(5), "the half upload stays");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!file(&test, &name).exists());

    // And what a crash would leave: a half upload, and a whole blob with no row.
    test.stop().await;
    let cut = file(&test, &name).with_file_name(format!("{name}.abc.part"));
    std::fs::write(&cut, [7u8; 500]).unwrap();
    let orphan = hash(b"renamed, never written down");
    std::fs::write(file(&test, &orphan), b"renamed, never written down").unwrap();
    std::fs::write(test.config.data.join("blobs/.DS_Store"), b"left by a file browser").unwrap();
    test.restart().await;
    assert!(!cut.exists() && parts(&test) == 0);
    assert_eq!(test.admin().post("/api/missing", &json!({"hashes": [name, orphan]})).json()["missing"], json!([name]));

    let shown = test.bearer(&key).get(&format!("/api/designs/{design}")).expect(200).json();
    assert_eq!(shown["version"], 2);
    let fig = shown["manifest"]["fig"]["hash"].as_str().unwrap();
    assert_eq!(test.browser(&session).get(&format!("/api/designs/{design}/blobs/{fig}")).expect(200).text(), "fig kept, again");
    test.browser(&cookie).get(&format!("/api/designs/{design}")).expect(200);

    // The orphan was given its day, and no more.
    test.advance(86_401);
    test.collect().await;
    assert!(!file(&test, &orphan).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blob_is_collected_a_day_after_it_was_last_sent_or_asked_after() {
    let test = Test::new().await;
    let [alone, sent, asked] = [b"alone".as_slice(), b"sent again", b"asked after"].map(|bytes| test.put(bytes));
    let design = test.design("named");
    let named = test.admin().get(&format!("/api/designs/{design}")).json()["manifest"]["fig"]["hash"].as_str().unwrap().to_owned();
    let here = |name: &str| file(&test, name).exists();

    test.advance(23 * 3600);
    test.collect().await;
    assert!(here(&alone) && here(&sent) && here(&asked));
    test.put(b"sent again");
    assert_eq!(test.admin().post("/api/missing", &json!({ "hashes": [asked] })).json()["missing"], json!([]));

    test.advance(2 * 3600);
    // A backup under way keeps every blob.
    let lock = std::fs::File::create(test.config.data.join("collect.lock")).unwrap();
    lock.lock_shared().unwrap();
    test.collect().await;
    assert!(here(&alone));
    drop(lock);
    test.collect().await;
    assert!(!here(&alone) && here(&sent) && here(&asked) && here(&named));
    assert_eq!(test.admin().post("/api/missing", &json!({ "hashes": [alone] })).json()["missing"], json!([alone]));
    // A version may name what was refreshed.
    let mut manifest = test.manifest("later");
    manifest["fig"] = json!({"hash": asked, "size": "asked after".len()});
    test.admin().post(&format!("/api/designs/{design}/versions"), &json!({"base": 1, "manifest": manifest})).expect(201);

    test.advance(86_400);
    test.collect().await;
    assert!(!here(&sent) && here(&asked) && here(&named), "what a version names stays, old versions too");

    // A deleted design keeps its blobs for 30 days.
    test.admin().delete(&format!("/api/designs/{design}")).expect(204);
    test.advance(29 * 86_400);
    test.collect().await;
    assert!(here(&asked) && here(&named));
    test.advance(2 * 86_400);
    test.collect().await;
    assert!(!here(&asked) && !here(&named));
}

#[tokio::test(flavor = "multi_thread")]
async fn many_who_send_one_blob_at_once_leave_it_whole() {
    let test = Test::new().await;
    let bytes = Arc::new(vec![3u8; 2 << 20]);
    let name = hash(&bytes);
    let senders: Vec<_> = (0..16)
        .map(|_| {
            let (client, bytes, path) = (test.admin(), Arc::clone(&bytes), format!("/api/blobs/{name}"));
            std::thread::spawn(move || client.send("PUT", &path, &bytes).status)
        })
        .collect();
    let told: Vec<u16> = senders.into_iter().map(|one| one.join().unwrap()).collect();
    assert_eq!(told.iter().filter(|&&status| status == 201).count(), 1, "{told:?}");
    assert_eq!(told.iter().filter(|&&status| status == 200).count(), 15);
    assert_eq!(hash(&std::fs::read(file(&test, &name)).unwrap()), name);
    assert_eq!(parts(&test), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_taken_while_it_runs_is_a_server() {
    let test = Test::new().await;
    let design = test.design("saved");
    test.publish(&design, 1, "saved, again").expect(201);
    let (key, _) = test.key("k", "view");
    let to = Folder::new();
    let copy = to.0.join("data");
    backup(&test.config.data, &copy).unwrap();
    // Again over the same folder, with what came since.
    test.publish(&design, 2, "saved, a third time").expect(201);
    std::fs::write(copy.join("fastpencil.db-wal"), b"left by a server that ran on the copy").unwrap();
    backup(&test.config.data, &copy).unwrap();
    test.publish(&design, 3, "after the backup").expect(201);

    let lines = Lines::default();
    let mut second = config(&to, &lines);
    second.data = copy.clone();
    let server = Server::start(second).await.unwrap();
    let mut client = test.bearer(&key);
    client.addr = server.addr;
    let shown = client.get(&format!("/api/designs/{design}")).expect(200).json();
    assert_eq!(shown["version"], 3);
    for version in 1..=3 {
        let manifest = client.get(&format!("/api/designs/{design}?version={version}")).expect(200).json()["manifest"].clone();
        for name in [&manifest["fig"]["hash"], &manifest["media"][0]["hash"], &manifest["pages"][0]["pack"]] {
            let name = name.as_str().unwrap();
            let got = client.get(&format!("/api/designs/{design}/blobs/{name}")).expect(200);
            assert_eq!(hash(&got.body), name);
        }
    }
    let refused = backup(&test.config.data, &copy).unwrap_err();
    assert!(refused.contains("a server is running"), "{refused}");
    server.stop().await;

    assert!(backup(&test.config.data, &test.config.data).unwrap_err().contains("another folder"));
    assert!(backup(&to.0.join("nothing"), &copy).unwrap_err().contains("no database"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_says_why_it_does_not_start() {
    let folder = Folder::new();
    let lines = Lines::default();
    let good = config(&folder, &lines);
    let refusal = async |config| match Server::start(config).await {
        Ok(_) => panic!("it started"),
        Err(why) => why,
    };
    let mut without = good.clone();
    without.admin_key = None;
    assert!(refusal(without).await.contains("no admin key"));
    let mut short = good.clone();
    short.admin_key = Some("x".repeat(31));
    assert!(refusal(short).await.contains("too short"));
    for url in ["design.test", "ftp://design.test", "https://design.test/path", "https://", "https://a@b"] {
        let mut wrong = good.clone();
        wrong.url = url.into();
        assert!(refusal(wrong).await.contains("FASTPENCIL_URL"), "{url}");
    }
    let server = Server::start(good.clone()).await.unwrap();
    assert!(refusal(fastpencil_server::Config { relief: Duration::ZERO, ..good.clone() }).await.contains("another server"));
    server.stop().await;
    let db = rusqlite::Connection::open(good.data.join("fastpencil.db")).unwrap();
    db.execute_batch("PRAGMA user_version = 9").unwrap();
    drop(db);
    assert!(refusal(good).await.contains("newer server"));
}

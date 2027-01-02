use super::*;
use std::{fs, path::PathBuf, time::Duration};
struct Lab(PathBuf);

impl Lab {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "l2-trace-{}-{}-{}",
            std::process::id(),
            timestamp(),
            NEXT.fetch_add(1, Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn current(&self) -> PathBuf {
        self.0.join("logs/decision-trace.jsonl")
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn disabled_recording_never_builds_a_payload_or_creates_a_queue() {
    let mut trace = Trace::default();
    trace.record(64, "death", || panic!("disabled"));
    assert!(!trace.detailed(64));
    assert_eq!(trace.stats(), json!({"enabled":false}));
    assert!(!Trace::start(Path::new(":memory:")).enabled());
}

#[test]
fn details_leave_capacity_for_decisions_and_every_drop_is_accounted_for() {
    let (tx, rx) = mpsc::sync_channel(256);
    let mut s = Session {
        tx: Some(tx),
        ..Default::default()
    };
    let mut push = |at, detail| {
        if s.admit(at, detail) {
            s.send(
                at,
                12,
                if detail { "detail" } else { "death" },
                json!({"level":10}),
            );
        }
    };
    for _ in 0..65 {
        push(1000, true);
    }
    for _ in 0..193 {
        push(1000, false);
    }
    push(2000, false); // rate window reopened but the writer is full
    assert_eq!((s.rate, s.queue, s.offered), (2, 1, 259));
    assert_eq!(rx.try_iter().count(), 256);
    drop(rx);
    assert!(s.admit(2000, false));
    s.send(2000, 12, "death", json!({"level":10}));
    assert_eq!(s.transport, 1);
    let mut large = serde_json::Map::new();
    for i in 0..20 {
        large.insert(i.to_string(), json!("x".repeat(70)));
    }
    s.send(2000, 12, "detail", Value::Object(large));
    assert_eq!(s.size, 1);
    s.totals.queued.store(1536, Relaxed);
    assert!(!s.admit(3000, true));
    assert!(s.admit(3000, false));
}

#[test]
fn shutdown_drains_the_writer_and_the_js_timeline_can_read_the_rows() {
    let lab = Lab::new();
    let mut t = Trace::start(&lab.0.join("world.sqlite"));
    assert!(t.enabled());
    assert_eq!(
        (1..=4096).filter(|&x| t.detailed(x)).collect::<Vec<_>>(),
        (64..=4096).step_by(64).collect::<Vec<i64>>()
    );
    t.record(1, "detail", || panic!("wrong sample"));
    t.record(
        64,
        "detail",
        || json!({"item":135,"phase":"funding","reason":"Игрок\n".repeat(24)}),
    );
    t.record(
        1,
        "death",
        || json!({"spot":"Orcs","killer":"npc:36","level":5}),
    );
    t.finish();
    let s = t.stats();
    assert_eq!(s["written"], 2);
    assert_eq!(s["dropped"], 0);
    assert_eq!(s["queued"], 0);
    assert_eq!(s["bytes"], 0);
    let f = fs::read_to_string(lab.current()).unwrap();
    let rows: Vec<Value> = f
        .lines()
        .map(|r| serde_json::from_str(r).unwrap())
        .collect();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["type"], "decision_trace_header");
    assert_eq!(rows[1]["bot"], 64);
    assert_eq!(rows[1]["reason"].as_str().unwrap().chars().count(), 64);
    assert_eq!(rows[2]["kind"], "death");
    assert_eq!(rows[2]["thread"], "main");
    assert_eq!(rows[2]["v"], 2);
    assert_eq!(rows[2]["killer"], "npc:36");
    assert!(rows[2]["at"].as_u64().unwrap() > 0);
}

#[test]
fn a_failed_writer_does_not_abort_the_world_or_report_a_false_success() {
    let lab = Lab::new();
    fs::write(lab.0.join("logs"), "not a directory").unwrap();
    let mut t = Trace::start(&lab.0.join("world.sqlite"));
    t.record(64, "death", || json!({"killer":"npc:36"}));
    t.finish();
    let s = t.stats();
    assert_eq!(s["written"], 0);
    assert_eq!(s["drops"]["writer"], 1);
    assert_eq!(s["queued"], 0);
    assert_eq!(
        fs::read_to_string(lab.0.join("logs")).unwrap(),
        "not a directory"
    );
}

#[test]
fn rotation_and_retention_preserve_whole_records_and_only_touch_known_names() {
    let lab = Lab::new();
    let other = lab.0.join("decision-trace.jsonl.old");
    fs::write(&other, "mine").unwrap();
    let mut writer = writer::Writer::new(lab.0.clone(), 2048);
    let rows: Vec<_> = (0..64)
        .map(|i| {
            format!(
                "{}\n",
                json!({"kind":"party","bot":i+1,"phase":"formed","data":"x".repeat(360)})
            )
            .into_bytes()
        })
        .collect();
    let totals = Totals::default();
    let mut done = 0;
    writer.append(&rows, &totals, &mut done).unwrap();
    assert_eq!(done, 64);
    assert!(totals.rotations.load(Relaxed) > 8);
    let paths: Vec<_> = fs::read_dir(&lab.0)
        .unwrap()
        .map(|x| x.unwrap().path())
        .filter(|p| p != &other)
        .collect();
    assert_eq!(paths.len(), 8);
    for path in &paths {
        let file = fs::read_to_string(path).unwrap();
        assert!(file.len() <= 2048 && file.ends_with('\n'));
        let records: Vec<Value> = file
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(records[0]["type"], "decision_trace_header");
        assert!(records.len() > 1 && records[1..].iter().all(|v| v["kind"] == "party"));
    }
    writer
        .cleanup(SystemTime::now() + Duration::from_secs(49 * 3600))
        .unwrap();
    assert!(paths.iter().all(|p| !p.exists()));
    assert_eq!(fs::read_to_string(&other).unwrap(), "mine");
}

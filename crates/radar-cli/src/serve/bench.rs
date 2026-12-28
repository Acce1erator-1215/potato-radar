//! Manual microbenchmarks. Run one case per process so peak working sets are independent.
//! cargo test --profile fastrel -p radar-cli --lib serve::bench::recent_5000 -- --ignored --exact --nocapture
use super::*;
use radar_core::cache::{PlayerCache, KEEP_SECS};
use serde_json::json;
use std::hint::black_box;
use std::time::Instant;
use windows_sys::Win32::System::{
    ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
    Threading::{GetCurrentProcess, GetCurrentThread},
    WindowsProgramming::QueryThreadCycleTime,
};

fn cycles() -> u64 {
    let mut value = 0;
    // SAFETY: current-thread pseudo handle and a writable counter.
    assert_ne!(unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut value) }, 0);
    value
}

fn measure<T>(n: u32, mut run: impl FnMut() -> T) {
    drop(black_box(run()));
    let wall = Instant::now();
    let start = cycles();
    for _ in 0..n {
        drop(black_box(run()));
    }
    let used = cycles() - start;
    let elapsed = wall.elapsed().as_secs_f64();
    let mut mem = PROCESS_MEMORY_COUNTERS::default();
    let size = std::mem::size_of_val(&mem) as u32;
    // SAFETY: the handle denotes this process and the output buffer has the supplied size.
    assert_ne!(unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut mem, size) }, 0);
    println!("n={n} us/op={:.2} cycles/op={} peak_ws_bytes={}", elapsed * 1e6 / f64::from(n), used / u64::from(n), mem.PeakWorkingSetSize);
}

struct Scratch(PathBuf);
impl Scratch {
    fn new(case: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("radar-bench-{case}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        std::fs::create_dir(dir.join("live-log")).unwrap();
        Self(dir)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn stamp(i: usize) -> String {
    history::format_battle_time(1_797_062_400 - (i as i64) * 3900).unwrap()
}

fn recent_case(n: usize, with_logs: bool) {
    use std::io::Write;
    let tmp = Scratch::new("recent");
    let dir = &tmp.0;
    let path = dir.join("recent.jsonl");
    let fixture: serde_json::Value = serde_json::from_str(include_str!("../../../radar-core/tests/fixtures/recent_rows.json")).unwrap();
    let sample = fixture["rows"].as_array().unwrap();
    std::fs::write(dir.join("expected.json"), fixture["expected"].to_string()).unwrap();
    let log = b"{\"battle\":{\"win\":{\"margin\":0.55}}}\n{\"clock\":300,\"live\":{\"sec\":300,\"p\":0.6}}\n";
    let packed = radar_core::log_pack::pack(log).unwrap();
    let mut file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
    for i in (0..n).rev() {
        let mut r: Row = serde_json::from_value(sample[i % sample.len()].clone()).unwrap();
        let id = stamp(i);
        r.id = id.clone();
        r.start = format!("{}-{}-{}T{}:{}:{}", &id[..4], &id[4..6], &id[6..8], &id[9..11], &id[11..13], &id[13..15]);
        r.mode = ["pvp", "ranked", "pvp", "pvp", "clan", "pvp", "pvp"][i % 7].into();
        let ru = i % 5 == 1;
        r.version = if ru { "26.12" } else { "15.11" }.into();
        r.account = Some(if ru { 10_345_678 } else { 2_000_001_000 });
        r.region = Some(if ru { game::Region::Ru } else { game::Region::Asia });
        r.name = Some(if ru { "SampleB" } else { "SampleA" }.into());
        r.room = Some(radar_core::recent::TierRoom { my: 9, min: 9, top: 10, higher: 3 });
        if with_logs {
            let (ext, bytes) = if i < 12 { ("jsonl", log.as_slice()) } else { ("pack", packed.as_slice()) };
            std::fs::write(dir.join("live-log").join(format!("{id}.{ext}")), bytes).unwrap();
        }
        serde_json::to_writer(&mut file, &r).unwrap();
        writeln!(file).unwrap();
    }
    file.flush().unwrap();
    drop(file);
    let store = Recent::open(Store::open(path));
    store.ready.store(true, Ordering::Release);
    let status = import::Status::default();
    let render = || recent_json(&store, &status, &[], dir, "2026-12-12T09:00:00", Some(ALL)).unwrap();
    measure(6, render);
    // Parse only after recording peak RSS. Hash the canonical response, not JSON field order.
    let parsed: serde_json::Value = serde_json::from_str(&render()).unwrap();
    assert_eq!(parsed["battles"].as_object().unwrap().len(), n);
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    parsed.to_string().hash(&mut hash);
    println!("canonical={:016x}", hash.finish());
}

#[test]
#[ignore = "manual performance measurement"]
fn recent_5000() {
    recent_case(5000, true);
}

#[test]
#[ignore = "manual performance measurement"]
fn recent_10000_rows_only() {
    recent_case(10000, false);
}

#[test]
#[ignore = "manual performance measurement"]
fn idle_archive() {
    let tmp = Scratch::new("idle");
    let logs = tmp.0.join("live-log");
    let ids: Vec<_> = (0..5000).map(stamp).collect();
    for id in &ids {
        std::fs::write(logs.join(format!("{id}.pack")), []).unwrap();
    }
    std::fs::write(tmp.0.join(upload::DONE_FILE), ids.join("\n")).unwrap();
    let queue = upload::Uploader::new(&tmp.0, &logs, vec!["pvp".into()]);
    println!("upload queue, all done");
    measure(20, || assert!(!queue.pending()));
    println!("settler poll + pack, all packed");
    measure(20, || {
        let mut settler = Settler::new(logs.clone(), tmp.0.join("replays"), None);
        assert!(settler.poll().is_none());
        assert!(settler.pack("").is_none());
    });
}

#[test]
#[ignore = "manual performance measurement"]
fn cached_roster() {
    let names: Vec<_> = (0..24).map(|i| format!("Test{i}")).collect();
    let opts = fetch::Options::default();
    let mut cache = PlayerCache::load(None);
    let empty = cache.plan(game::Region::Asia, &names, opts, 0);
    let players: Vec<_> = names.iter().enumerate().map(|(i, name)| {
        let mut p = fetch::RawPlayer::new(name);
        p.status = fetch::Status::Ready;
        p.account_id = Some((2_000_000_001 + i).to_string());
        p.ships = (0..400).map(|id| (format!("{}", 3_000_000_000u64 + id), fetch::Combat { battles: 5, wins: 3, ..Default::default() })).collect();
        p
    }).collect();
    cache.store(game::Region::Asia, &empty, &players, opts, true);
    let plan = || cache.plan(game::Region::Asia, &names, opts, KEEP_SECS);
    assert_eq!(plan().need_stats, [false; 24]);
    measure(400, plan);
}

#[test]
#[ignore = "manual performance measurement"]
fn live_frames() {
    let weights: Vec<_> = (0..24).map(|i| json!({"account":i+1,"ally":i<12,"ship":i+100,"hp":0.7,"seen":true,"dp":0.09,"per_bar":0.15})).collect();
    let players: Vec<_> = (0..24).map(|i| json!({"account":i+1,"damage":41000,"exact":false,"sunk":null,"spot":23000,"hp":45000})).collect();
    let line = json!({"live":{"sec":121,"stage":0,"p":0.53,"score":[408,399],"my_team":0,"ship_weights":weights,"players":players}});
    println!("extract frame");
    measure(20000, || one_battle::swing_frame(black_box(&line)).unwrap());
    let base = one_battle::swing_frame(&line).unwrap();
    let frames: Vec<_> = (0..2400).map(|i| live::swings::Frame { sec: Some(i / 2), ..base.clone() }).collect();
    let curve: Vec<_> = (0..1200).map(|i| (i, if i % 47 < 25 { 0.55 } else { 0.44 })).collect();
    println!("joint curve, 2400 frames");
    measure(20, || live::swings::swings_along(&frames, &curve, &[]));
}
